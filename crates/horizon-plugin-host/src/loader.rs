//! Dynamic library loading, ABI validation, and lifecycle management for a single plugin.

use std::ffi::c_void;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use horizon_plugin_abi::{
    AbiCommand, AbiText, AbiVec3, PluginEntryFn, PluginVTable, StrSlice, UuidBytes, ABI_MAGIC,
    ABI_VERSION, ENTRY_SYMBOL,
};
use libloading::Library;

use crate::engine::{
    with_host_handle, CommandRegistration, EngineHost, Flow, PlayerSnapshot, TextMessage,
};

/// Platform-specific dynamic library file extension (`"so"`, `"dylib"`, or `"dll"`).
#[cfg(target_os = "macos")]
pub const PLUGIN_EXTENSION: &str = "dylib";
#[cfg(target_os = "windows")]
pub const PLUGIN_EXTENSION: &str = "dll";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub const PLUGIN_EXTENSION: &str = "so";

/// Static metadata extracted from a loaded plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    pub version: String,
    pub authors: String,
    pub description: String,
    pub path: PathBuf,
    pub commands: Vec<CommandRegistration>,
}

/// Errors that can occur when loading a dynamic plugin file.
#[derive(Debug)]
pub enum LoadError {
    Io(std::io::Error),
    LibraryLoad(String),
    MissingEntrySymbol(String),
    NullDeclaration,
    InvalidMagic([u8; 4]),
    AbiMismatch { expected: u32, found: u32 },
    VTableSizeMismatch { expected: usize, found: usize },
    EmptyPluginId,
    CreateFailed,
    DuplicateId(String),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::LibraryLoad(e) => write!(f, "failed to load shared library: {e}"),
            Self::MissingEntrySymbol(e) => {
                write!(f, "missing `horizon_plugin_entry` symbol: {e}")
            }
            Self::NullDeclaration => write!(f, "plugin entry returned null declaration"),
            Self::InvalidMagic(m) => {
                write!(f, "invalid plugin magic {m:?} (expected {ABI_MAGIC:?})")
            }
            Self::AbiMismatch { expected, found } => write!(
                f,
                "plugin ABI mismatch: host expects v{expected}, plugin built for v{found}"
            ),
            Self::VTableSizeMismatch { expected, found } => write!(
                f,
                "plugin vtable size mismatch: host expects {expected} bytes, found {found}"
            ),
            Self::EmptyPluginId => write!(f, "plugin declared an empty id"),
            Self::CreateFailed => write!(f, "plugin constructor returned null (or panicked)"),
            Self::DuplicateId(id) => write!(f, "plugin id `{id}` is already loaded"),
        }
    }
}

impl std::error::Error for LoadError {}

struct PluginInstance {
    ptr: *mut c_void,
    enabled: bool,
}

// SAFETY: Access to `ptr` is serialized behind `LoadedPlugin.instance: Mutex<PluginInstance>`,
// and `horizon_plugin_sdk::Plugin` requires `Send + 'static`.
unsafe impl Send for PluginInstance {}

/// A loaded dynamic plugin library and its live instance.
///
/// Field order is significant: `instance` is destroyed in `Drop` BEFORE `_library` is
/// unloaded via `dlclose` / `FreeLibrary`.
pub struct LoadedPlugin {
    pub info: PluginInfo,
    vtable: PluginVTable,
    instance: Mutex<PluginInstance>,
    _library: Library,
}

impl LoadedPlugin {
    /// Loads and validates a dynamic plugin from `path`, creates its instance,
    /// and collects its declared commands (without calling `on_enable` yet).
    pub(crate) fn load(path: &Path) -> Result<Self, LoadError> {
        let library =
            unsafe { Library::new(path) }.map_err(|e| LoadError::LibraryLoad(e.to_string()))?;

        let decl_ptr = unsafe {
            let entry: libloading::Symbol<'_, PluginEntryFn> = library
                .get(ENTRY_SYMBOL)
                .map_err(|e| LoadError::MissingEntrySymbol(e.to_string()))?;
            entry()
        };

        if decl_ptr.is_null() {
            return Err(LoadError::NullDeclaration);
        }

        let decl = unsafe { &*decl_ptr };
        if decl.magic != ABI_MAGIC {
            return Err(LoadError::InvalidMagic(decl.magic));
        }
        if decl.abi_version != ABI_VERSION {
            return Err(LoadError::AbiMismatch {
                expected: ABI_VERSION,
                found: decl.abi_version,
            });
        }
        let expected_vt = std::mem::size_of::<PluginVTable>();
        if decl.vtable.struct_size != expected_vt {
            return Err(LoadError::VTableSizeMismatch {
                expected: expected_vt,
                found: decl.vtable.struct_size,
            });
        }

        let id = unsafe { decl.id.as_str() }.trim().to_owned();
        if id.is_empty() {
            return Err(LoadError::EmptyPluginId);
        }
        let name = unsafe { decl.name.as_str() }.to_owned();
        let version = unsafe { decl.version.as_str() }.to_owned();
        let authors = unsafe { decl.authors.as_str() }.to_owned();
        let description = unsafe { decl.description.as_str() }.to_owned();
        let vtable = decl.vtable;

        let ptr = unsafe { (vtable.create)() };
        if ptr.is_null() {
            return Err(LoadError::CreateFailed);
        }

        let mut commands = Vec::new();
        unsafe extern "C" fn collect_cmd(user_data: *mut c_void, cmd: *const AbiCommand) {
            if user_data.is_null() || cmd.is_null() {
                return;
            }
            let list = unsafe { &mut *(user_data as *mut Vec<CommandRegistration>) };
            let raw = unsafe { &*cmd };
            list.push(CommandRegistration {
                usage: unsafe { raw.usage.as_str() }.to_owned(),
                op_level: raw.op_level,
                replace_vanilla: raw.replace_vanilla,
            });
        }
        unsafe {
            (vtable.register_commands)(
                ptr,
                collect_cmd,
                (&mut commands as *mut Vec<CommandRegistration>).cast::<c_void>(),
            );
        }

        Ok(Self {
            info: PluginInfo {
                id,
                name,
                version,
                authors,
                description,
                path: path.to_path_buf(),
                commands,
            },
            vtable,
            instance: Mutex::new(PluginInstance {
                ptr,
                enabled: false,
            }),
            _library: library,
        })
    }

    pub(crate) fn enable(&self, engine: &mut dyn EngineHost, plugins_dir: Option<&Path>) {
        let Ok(mut guard) = self.instance.try_lock() else {
            return;
        };
        if guard.enabled || guard.ptr.is_null() {
            return;
        }
        guard.enabled = true;
        with_host_handle(engine, plugins_dir, &self.info.id, |host| unsafe {
            (self.vtable.on_enable)(guard.ptr, host);
        });
    }

    pub(crate) fn disable(&self, engine: &mut dyn EngineHost, plugins_dir: Option<&Path>) {
        let Ok(mut guard) = self.instance.lock() else {
            return;
        };
        if !guard.enabled || guard.ptr.is_null() {
            return;
        }
        guard.enabled = false;
        with_host_handle(engine, plugins_dir, &self.info.id, |host| unsafe {
            (self.vtable.on_disable)(guard.ptr, host);
        });
    }

    pub(crate) fn on_tick(
        &self,
        engine: &mut dyn EngineHost,
        plugins_dir: Option<&Path>,
        tick: u64,
    ) {
        let Ok(guard) = self.instance.try_lock() else {
            return;
        };
        if !guard.enabled || guard.ptr.is_null() {
            return;
        }
        with_host_handle(engine, plugins_dir, &self.info.id, |host| unsafe {
            (self.vtable.on_tick)(guard.ptr, host, tick);
        });
    }

    pub(crate) fn on_player_join(
        &self,
        engine: &mut dyn EngineHost,
        plugins_dir: Option<&Path>,
        uuid: u128,
        name: &str,
    ) {
        let Ok(guard) = self.instance.try_lock() else {
            return;
        };
        if !guard.enabled || guard.ptr.is_null() {
            return;
        }
        with_host_handle(engine, plugins_dir, &self.info.id, |host| unsafe {
            (self.vtable.on_player_join)(
                guard.ptr,
                host,
                UuidBytes::from_u128(uuid),
                StrSlice::from_str(name),
            );
        });
    }

    pub(crate) fn on_player_quit(
        &self,
        engine: &mut dyn EngineHost,
        plugins_dir: Option<&Path>,
        uuid: u128,
        name: &str,
    ) {
        let Ok(guard) = self.instance.try_lock() else {
            return;
        };
        if !guard.enabled || guard.ptr.is_null() {
            return;
        }
        with_host_handle(engine, plugins_dir, &self.info.id, |host| unsafe {
            (self.vtable.on_player_quit)(
                guard.ptr,
                host,
                UuidBytes::from_u128(uuid),
                StrSlice::from_str(name),
            );
        });
    }

    pub(crate) fn on_player_death(
        &self,
        engine: &mut dyn EngineHost,
        plugins_dir: Option<&Path>,
        uuid: u128,
        cause: Option<&str>,
    ) {
        let Ok(guard) = self.instance.try_lock() else {
            return;
        };
        if !guard.enabled || guard.ptr.is_null() {
            return;
        }
        let (has_cause, cause_slice) = match cause {
            Some(c) => (true, StrSlice::from_str(c)),
            None => (false, StrSlice::EMPTY),
        };
        with_host_handle(engine, plugins_dir, &self.info.id, |host| unsafe {
            (self.vtable.on_player_death)(
                guard.ptr,
                host,
                UuidBytes::from_u128(uuid),
                has_cause,
                cause_slice,
            );
        });
    }

    pub(crate) fn on_player_respawn(
        &self,
        engine: &mut dyn EngineHost,
        plugins_dir: Option<&Path>,
        uuid: u128,
        name: &str,
    ) {
        let Ok(guard) = self.instance.try_lock() else {
            return;
        };
        if !guard.enabled || guard.ptr.is_null() {
            return;
        }
        with_host_handle(engine, plugins_dir, &self.info.id, |host| unsafe {
            (self.vtable.on_player_respawn)(
                guard.ptr,
                host,
                UuidBytes::from_u128(uuid),
                StrSlice::from_str(name),
            );
        });
    }

    pub(crate) fn on_chat(
        &self,
        uuid: u128,
        name: &str,
        permission: u8,
        message: &str,
        replies: &mut Vec<TextMessage>,
    ) -> Flow {
        let Ok(guard) = self.instance.try_lock() else {
            return Flow::Continue;
        };
        if !guard.enabled || guard.ptr.is_null() {
            return Flow::Continue;
        }
        unsafe extern "C" fn collect_reply(user_data: *mut c_void, reply: AbiText) {
            if user_data.is_null() {
                return;
            }
            let list = unsafe { &mut *(user_data as *mut Vec<TextMessage>) };
            list.push(TextMessage::from_abi(reply));
        }
        let flow = unsafe {
            (self.vtable.on_chat)(
                guard.ptr,
                UuidBytes::from_u128(uuid),
                StrSlice::from_str(name),
                permission,
                StrSlice::from_str(message),
                collect_reply,
                (replies as *mut Vec<TextMessage>).cast::<c_void>(),
            )
        };
        Flow::from(flow)
    }

    pub(crate) fn on_command(
        &self,
        engine: &mut dyn EngineHost,
        plugins_dir: Option<&Path>,
        player: &PlayerSnapshot,
        command: &str,
    ) -> Flow {
        let Ok(guard) = self.instance.try_lock() else {
            return Flow::Continue;
        };
        if !guard.enabled || guard.ptr.is_null() {
            return Flow::Continue;
        }
        let abi_player = player.as_abi();
        let flow = with_host_handle(engine, plugins_dir, &self.info.id, |host| unsafe {
            (self.vtable.on_command)(
                guard.ptr,
                host,
                &abi_player as *const _,
                StrSlice::from_str(command),
            )
        });
        Flow::from(flow)
    }

    pub(crate) fn on_console_command(
        &self,
        engine: &mut dyn EngineHost,
        plugins_dir: Option<&Path>,
        command: &str,
    ) -> Flow {
        let Ok(guard) = self.instance.try_lock() else {
            return Flow::Continue;
        };
        if !guard.enabled || guard.ptr.is_null() {
            return Flow::Continue;
        }
        let flow = with_host_handle(engine, plugins_dir, &self.info.id, |host| unsafe {
            (self.vtable.on_console_command)(guard.ptr, host, StrSlice::from_str(command))
        });
        Flow::from(flow)
    }

    pub(crate) fn on_use_item(
        &self,
        engine: &mut dyn EngineHost,
        plugins_dir: Option<&Path>,
        item_id: &str,
        count: u32,
    ) -> Flow {
        let Ok(guard) = self.instance.try_lock() else {
            return Flow::Continue;
        };
        if !guard.enabled || guard.ptr.is_null() {
            return Flow::Continue;
        }
        let flow = with_host_handle(engine, plugins_dir, &self.info.id, |host| unsafe {
            (self.vtable.on_use_item)(guard.ptr, host, StrSlice::from_str(item_id), count)
        });
        Flow::from(flow)
    }

    pub(crate) fn on_interact_entity(
        &self,
        engine: &mut dyn EngineHost,
        plugins_dir: Option<&Path>,
        entity_id: i32,
        kind: &str,
        held_item: Option<&str>,
    ) -> Flow {
        let Ok(guard) = self.instance.try_lock() else {
            return Flow::Continue;
        };
        if !guard.enabled || guard.ptr.is_null() {
            return Flow::Continue;
        }
        let (has_item, item_slice) = match held_item {
            Some(i) => (true, StrSlice::from_str(i)),
            None => (false, StrSlice::EMPTY),
        };
        let flow = with_host_handle(engine, plugins_dir, &self.info.id, |host| unsafe {
            (self.vtable.on_interact_entity)(
                guard.ptr,
                host,
                entity_id,
                StrSlice::from_str(kind),
                has_item,
                item_slice,
            )
        });
        Flow::from(flow)
    }

    pub(crate) fn on_attack_entity(
        &self,
        engine: &mut dyn EngineHost,
        plugins_dir: Option<&Path>,
        entity_id: i32,
        kind: &str,
        pos: [f64; 3],
    ) -> Flow {
        let Ok(guard) = self.instance.try_lock() else {
            return Flow::Continue;
        };
        if !guard.enabled || guard.ptr.is_null() {
            return Flow::Continue;
        }
        let flow = with_host_handle(engine, plugins_dir, &self.info.id, |host| unsafe {
            (self.vtable.on_attack_entity)(
                guard.ptr,
                host,
                entity_id,
                StrSlice::from_str(kind),
                AbiVec3::from_array(pos),
            )
        });
        Flow::from(flow)
    }
}

impl Drop for LoadedPlugin {
    fn drop(&mut self) {
        if let Ok(guard) = self.instance.get_mut() {
            if !guard.ptr.is_null() {
                let ptr = guard.ptr;
                guard.ptr = std::ptr::null_mut();
                unsafe { (self.vtable.destroy)(ptr) };
            }
        }
    }
}
