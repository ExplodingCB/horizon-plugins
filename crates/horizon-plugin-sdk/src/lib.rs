//! Safe, ergonomic Rust SDK for writing dynamic Horizon Minecraft server plugins.
//!
//! # Quick Start
//! ```rust,ignore
//! use horizon_plugin_sdk::prelude::*;
//!
//! #[derive(Default)]
//! struct HelloPlugin;
//!
//! impl Plugin for HelloPlugin {
//!     fn commands(&self) -> Vec<Command> {
//!         vec![Command::new("hello")]
//!     }
//!
//!     fn on_command(&mut self, host: &mut Host<'_>, player: &Player, command: &str) -> Flow {
//!         if command == "hello" {
//!             host.tell(player.uuid, Text::colored(format!("Hello, {}!", player.name), Color::GREEN));
//!             return Flow::Cancel;
//!         }
//!         Flow::Continue
//!     }
//! }
//!
//! export_plugin! {
//!     type: HelloPlugin,
//!     id: "hello-plugin",
//!     name: "Hello Plugin",
//!     version: env!("CARGO_PKG_VERSION"),
//!     authors: "You",
//!     description: "A minimal Horizon dynamic plugin",
//! }
//! ```

pub mod config;
pub mod host;
pub mod plugin;
pub mod text;

pub use config::Config;
pub use host::Host;
pub use plugin::{ChatContext, Command, Flow, Player, Plugin};
pub use text::{Color, Text};

/// Convenience re-exports for plugin crates.
pub mod prelude {
    pub use crate::config::Config;
    pub use crate::export_plugin;
    pub use crate::host::Host;
    pub use crate::plugin::{ChatContext, Command, Flow, Player, Plugin};
    pub use crate::text::{Color, Text};
}

/// Internal FFI plumbing used by [`export_plugin!`]. Not part of the public API.
#[doc(hidden)]
pub mod __private {
    use std::any::Any;
    use std::ffi::c_void;
    use std::panic::{catch_unwind, AssertUnwindSafe};

    pub use horizon_plugin_abi::{
        AbiCommand, AbiFlow, AbiLogLevel, AbiPlayer, AbiVec3, CommandCallback, HostHandle,
        PluginDeclaration, PluginVTable, ReplyCallback, StrSlice, UuidBytes, ABI_MAGIC,
        ABI_VERSION,
    };

    use crate::host::Host;
    use crate::plugin::{ChatContext, Player, Plugin};

    fn panic_message(payload: Box<dyn Any + Send>) -> String {
        if let Some(s) = payload.downcast_ref::<&str>() {
            (*s).to_owned()
        } else if let Some(s) = payload.downcast_ref::<String>() {
            s.clone()
        } else {
            "unknown panic payload".to_owned()
        }
    }

    fn log_panic(host: *mut HostHandle, hook: &str, payload: Box<dyn Any + Send>) {
        let msg = format!("panic caught in {hook}: {}", panic_message(payload));
        if !host.is_null() {
            let h = unsafe { &*host };
            if !h.vtable.is_null() {
                let vt = unsafe { &*h.vtable };
                unsafe {
                    (vt.log)(
                        h.ctx,
                        AbiLogLevel::Error,
                        h.plugin_id,
                        StrSlice::from_str(&msg),
                    )
                };
                return;
            }
        }
        eprintln!("[horizon-plugin] {msg}");
    }

    /// Builds the `#[repr(C)]` [`PluginVTable`] for any type `P: Plugin`.
    pub const fn vtable<P: Plugin>() -> PluginVTable {
        unsafe extern "C" fn create<P: Plugin>() -> *mut c_void {
            match catch_unwind(AssertUnwindSafe(|| Box::new(P::default()))) {
                Ok(boxed) => Box::into_raw(boxed).cast::<c_void>(),
                Err(e) => {
                    eprintln!(
                        "[horizon-plugin] panic caught in create: {}",
                        panic_message(e)
                    );
                    std::ptr::null_mut()
                }
            }
        }

        unsafe extern "C" fn destroy<P: Plugin>(ptr: *mut c_void) {
            if ptr.is_null() {
                return;
            }
            let _ = catch_unwind(AssertUnwindSafe(|| {
                drop(unsafe { Box::from_raw(ptr.cast::<P>()) });
            }));
        }

        unsafe extern "C" fn on_enable<P: Plugin>(ptr: *mut c_void, host_raw: *mut HostHandle) {
            if ptr.is_null() || host_raw.is_null() {
                return;
            }
            if let Err(e) = catch_unwind(AssertUnwindSafe(|| {
                let plugin = unsafe { &mut *ptr.cast::<P>() };
                let mut host = unsafe { Host::from_raw(host_raw) };
                plugin.on_enable(&mut host);
            })) {
                log_panic(host_raw, "on_enable", e);
            }
        }

        unsafe extern "C" fn on_disable<P: Plugin>(ptr: *mut c_void, host_raw: *mut HostHandle) {
            if ptr.is_null() || host_raw.is_null() {
                return;
            }
            if let Err(e) = catch_unwind(AssertUnwindSafe(|| {
                let plugin = unsafe { &mut *ptr.cast::<P>() };
                let mut host = unsafe { Host::from_raw(host_raw) };
                plugin.on_disable(&mut host);
            })) {
                log_panic(host_raw, "on_disable", e);
            }
        }

        unsafe extern "C" fn register_commands<P: Plugin>(
            ptr: *mut c_void,
            cb: CommandCallback,
            user_data: *mut c_void,
        ) {
            if ptr.is_null() {
                return;
            }
            if let Err(e) = catch_unwind(AssertUnwindSafe(|| {
                let plugin = unsafe { &*ptr.cast::<P>() };
                for cmd in plugin.commands() {
                    let abi = AbiCommand {
                        usage: StrSlice::from_str(&cmd.usage),
                        op_level: cmd.op_level,
                        replace_vanilla: cmd.replace_vanilla,
                    };
                    unsafe { cb(user_data, &abi as *const AbiCommand) };
                }
            })) {
                eprintln!(
                    "[horizon-plugin] panic caught in commands(): {}",
                    panic_message(e)
                );
            }
        }

        unsafe extern "C" fn on_tick<P: Plugin>(
            ptr: *mut c_void,
            host_raw: *mut HostHandle,
            tick: u64,
        ) {
            if ptr.is_null() || host_raw.is_null() {
                return;
            }
            if let Err(e) = catch_unwind(AssertUnwindSafe(|| {
                let plugin = unsafe { &mut *ptr.cast::<P>() };
                let mut host = unsafe { Host::from_raw(host_raw) };
                plugin.on_tick(&mut host, tick);
            })) {
                log_panic(host_raw, "on_tick", e);
            }
        }

        unsafe extern "C" fn on_player_join<P: Plugin>(
            ptr: *mut c_void,
            host_raw: *mut HostHandle,
            uuid: UuidBytes,
            name: StrSlice,
        ) {
            if ptr.is_null() || host_raw.is_null() {
                return;
            }
            if let Err(e) = catch_unwind(AssertUnwindSafe(|| {
                let plugin = unsafe { &mut *ptr.cast::<P>() };
                let mut host = unsafe { Host::from_raw(host_raw) };
                let name = unsafe { name.as_str() };
                plugin.on_player_join(&mut host, uuid.to_u128(), name);
            })) {
                log_panic(host_raw, "on_player_join", e);
            }
        }

        unsafe extern "C" fn on_player_quit<P: Plugin>(
            ptr: *mut c_void,
            host_raw: *mut HostHandle,
            uuid: UuidBytes,
            name: StrSlice,
        ) {
            if ptr.is_null() || host_raw.is_null() {
                return;
            }
            if let Err(e) = catch_unwind(AssertUnwindSafe(|| {
                let plugin = unsafe { &mut *ptr.cast::<P>() };
                let mut host = unsafe { Host::from_raw(host_raw) };
                let name = unsafe { name.as_str() };
                plugin.on_player_quit(&mut host, uuid.to_u128(), name);
            })) {
                log_panic(host_raw, "on_player_quit", e);
            }
        }

        unsafe extern "C" fn on_player_death<P: Plugin>(
            ptr: *mut c_void,
            host_raw: *mut HostHandle,
            uuid: UuidBytes,
            has_cause: bool,
            cause: StrSlice,
        ) {
            if ptr.is_null() || host_raw.is_null() {
                return;
            }
            if let Err(e) = catch_unwind(AssertUnwindSafe(|| {
                let plugin = unsafe { &mut *ptr.cast::<P>() };
                let mut host = unsafe { Host::from_raw(host_raw) };
                let cause = if has_cause {
                    Some(unsafe { cause.as_str() })
                } else {
                    None
                };
                plugin.on_player_death(&mut host, uuid.to_u128(), cause);
            })) {
                log_panic(host_raw, "on_player_death", e);
            }
        }

        unsafe extern "C" fn on_player_respawn<P: Plugin>(
            ptr: *mut c_void,
            host_raw: *mut HostHandle,
            uuid: UuidBytes,
            name: StrSlice,
        ) {
            if ptr.is_null() || host_raw.is_null() {
                return;
            }
            if let Err(e) = catch_unwind(AssertUnwindSafe(|| {
                let plugin = unsafe { &mut *ptr.cast::<P>() };
                let mut host = unsafe { Host::from_raw(host_raw) };
                let name = unsafe { name.as_str() };
                plugin.on_player_respawn(&mut host, uuid.to_u128(), name);
            })) {
                log_panic(host_raw, "on_player_respawn", e);
            }
        }

        unsafe extern "C" fn on_chat<P: Plugin>(
            ptr: *mut c_void,
            uuid: UuidBytes,
            name: StrSlice,
            permission: u8,
            message: StrSlice,
            reply_cb: ReplyCallback,
            reply_data: *mut c_void,
        ) -> AbiFlow {
            if ptr.is_null() {
                return AbiFlow::Continue;
            }
            match catch_unwind(AssertUnwindSafe(|| {
                let plugin = unsafe { &mut *ptr.cast::<P>() };
                let name = unsafe { name.as_str() };
                let msg = unsafe { message.as_str() };
                let mut ctx =
                    ChatContext::new(uuid.to_u128(), name, permission, msg, reply_cb, reply_data);
                AbiFlow::from(plugin.on_chat(&mut ctx))
            })) {
                Ok(flow) => flow,
                Err(e) => {
                    eprintln!(
                        "[horizon-plugin] panic caught in on_chat: {}",
                        panic_message(e)
                    );
                    AbiFlow::Continue
                }
            }
        }

        unsafe extern "C" fn on_command<P: Plugin>(
            ptr: *mut c_void,
            host_raw: *mut HostHandle,
            player_raw: *const AbiPlayer,
            command: StrSlice,
        ) -> AbiFlow {
            if ptr.is_null() || host_raw.is_null() || player_raw.is_null() {
                return AbiFlow::Continue;
            }
            match catch_unwind(AssertUnwindSafe(|| {
                let plugin = unsafe { &mut *ptr.cast::<P>() };
                let mut host = unsafe { Host::from_raw(host_raw) };
                let player = Player::from_abi(unsafe { &*player_raw });
                let cmd = unsafe { command.as_str() };
                AbiFlow::from(plugin.on_command(&mut host, &player, cmd))
            })) {
                Ok(flow) => flow,
                Err(e) => {
                    log_panic(host_raw, "on_command", e);
                    AbiFlow::Continue
                }
            }
        }

        unsafe extern "C" fn on_console_command<P: Plugin>(
            ptr: *mut c_void,
            host_raw: *mut HostHandle,
            command: StrSlice,
        ) -> AbiFlow {
            if ptr.is_null() || host_raw.is_null() {
                return AbiFlow::Continue;
            }
            match catch_unwind(AssertUnwindSafe(|| {
                let plugin = unsafe { &mut *ptr.cast::<P>() };
                let mut host = unsafe { Host::from_raw(host_raw) };
                let cmd = unsafe { command.as_str() };
                AbiFlow::from(plugin.on_console_command(&mut host, cmd))
            })) {
                Ok(flow) => flow,
                Err(e) => {
                    log_panic(host_raw, "on_console_command", e);
                    AbiFlow::Continue
                }
            }
        }

        unsafe extern "C" fn on_use_item<P: Plugin>(
            ptr: *mut c_void,
            host_raw: *mut HostHandle,
            item_id: StrSlice,
            count: u32,
        ) -> AbiFlow {
            if ptr.is_null() || host_raw.is_null() {
                return AbiFlow::Continue;
            }
            match catch_unwind(AssertUnwindSafe(|| {
                let plugin = unsafe { &mut *ptr.cast::<P>() };
                let mut host = unsafe { Host::from_raw(host_raw) };
                let id = unsafe { item_id.as_str() };
                AbiFlow::from(plugin.on_use_item(&mut host, id, count))
            })) {
                Ok(flow) => flow,
                Err(e) => {
                    log_panic(host_raw, "on_use_item", e);
                    AbiFlow::Continue
                }
            }
        }

        unsafe extern "C" fn on_interact_entity<P: Plugin>(
            ptr: *mut c_void,
            host_raw: *mut HostHandle,
            entity_id: i32,
            kind: StrSlice,
            has_item: bool,
            item_id: StrSlice,
        ) -> AbiFlow {
            if ptr.is_null() || host_raw.is_null() {
                return AbiFlow::Continue;
            }
            match catch_unwind(AssertUnwindSafe(|| {
                let plugin = unsafe { &mut *ptr.cast::<P>() };
                let mut host = unsafe { Host::from_raw(host_raw) };
                let kind = unsafe { kind.as_str() };
                let item = if has_item {
                    Some(unsafe { item_id.as_str() })
                } else {
                    None
                };
                AbiFlow::from(plugin.on_interact_entity(&mut host, entity_id, kind, item))
            })) {
                Ok(flow) => flow,
                Err(e) => {
                    log_panic(host_raw, "on_interact_entity", e);
                    AbiFlow::Continue
                }
            }
        }

        unsafe extern "C" fn on_attack_entity<P: Plugin>(
            ptr: *mut c_void,
            host_raw: *mut HostHandle,
            entity_id: i32,
            kind: StrSlice,
            pos: AbiVec3,
        ) -> AbiFlow {
            if ptr.is_null() || host_raw.is_null() {
                return AbiFlow::Continue;
            }
            match catch_unwind(AssertUnwindSafe(|| {
                let plugin = unsafe { &mut *ptr.cast::<P>() };
                let mut host = unsafe { Host::from_raw(host_raw) };
                let kind = unsafe { kind.as_str() };
                AbiFlow::from(plugin.on_attack_entity(&mut host, entity_id, kind, pos.to_array()))
            })) {
                Ok(flow) => flow,
                Err(e) => {
                    log_panic(host_raw, "on_attack_entity", e);
                    AbiFlow::Continue
                }
            }
        }

        PluginVTable {
            struct_size: std::mem::size_of::<PluginVTable>(),
            create: create::<P>,
            destroy: destroy::<P>,
            on_enable: on_enable::<P>,
            on_disable: on_disable::<P>,
            register_commands: register_commands::<P>,
            on_tick: on_tick::<P>,
            on_player_join: on_player_join::<P>,
            on_player_quit: on_player_quit::<P>,
            on_player_death: on_player_death::<P>,
            on_player_respawn: on_player_respawn::<P>,
            on_chat: on_chat::<P>,
            on_command: on_command::<P>,
            on_console_command: on_console_command::<P>,
            on_use_item: on_use_item::<P>,
            on_interact_entity: on_interact_entity::<P>,
            on_attack_entity: on_attack_entity::<P>,
        }
    }
}

/// Exports a [`Plugin`] implementation from a `cdylib` crate.
///
/// Generates the `horizon_plugin_entry` symbol checked by `horizon-plugin-host`.
#[macro_export]
macro_rules! export_plugin {
    (
        type: $ty:ty,
        id: $id:expr,
        name: $name:expr,
        version: $version:expr,
        authors: $authors:expr,
        description: $description:expr $(,)?
    ) => {
        static __HORIZON_PLUGIN_DECLARATION: $crate::__private::PluginDeclaration =
            $crate::__private::PluginDeclaration {
                magic: $crate::__private::ABI_MAGIC,
                abi_version: $crate::__private::ABI_VERSION,
                id: $crate::__private::StrSlice::from_str($id),
                name: $crate::__private::StrSlice::from_str($name),
                version: $crate::__private::StrSlice::from_str($version),
                authors: $crate::__private::StrSlice::from_str($authors),
                description: $crate::__private::StrSlice::from_str($description),
                vtable: $crate::__private::vtable::<$ty>(),
            };

        #[no_mangle]
        pub extern "C" fn horizon_plugin_entry() -> *const $crate::__private::PluginDeclaration {
            &__HORIZON_PLUGIN_DECLARATION as *const $crate::__private::PluginDeclaration
        }
    };
}
