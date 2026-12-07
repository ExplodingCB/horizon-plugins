//! Stable C-ABI contract between a Horizon server host and dynamically loaded
//! `.so` / `.dylib` / `.dll` plugins.
//!
//! # Safety & ABI Rules
//! - Every type crossing the FFI boundary is `#[repr(C)]` with explicit field
//!   layouts (for example, UUIDs are split into `(hi, lo)` `u64` halves rather
//!   than `u128`).
//! - Borrowed slices (`StrSlice`) are valid **only** for the duration of the
//!   call that receives them. Neither side frees memory allocated by the other;
//!   variable-length results from the host use synchronous callback trampolines.
//! - Panics must never unwind across `extern "C"`. Both `horizon-plugin-sdk`
//!   and `horizon-plugin-host` wrap every FFI entry point in `catch_unwind`.

use std::ffi::c_void;
use std::slice;
use std::str;

/// Magic bytes identifying a valid Horizon plugin declaration (`"HZPL"`).
pub const ABI_MAGIC: [u8; 4] = *b"HZPL";

/// Current binary ABI version. Hosts reject plugins compiled against a
/// different ABI version rather than risking undefined behavior.
pub const ABI_VERSION: u32 = 1;

/// Symbol name exported by every dynamic Horizon plugin.
pub const ENTRY_SYMBOL: &[u8] = b"horizon_plugin_entry\0";

/// Sentinel value for [`AbiText::color`] meaning "no explicit RGB color".
pub const NO_COLOR: u32 = 0xFF00_0000;

/// Non-owning UTF-8 string slice valid only for the duration of an FFI call.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct StrSlice {
    pub ptr: *const u8,
    pub len: usize,
}

impl StrSlice {
    pub const EMPTY: Self = Self {
        ptr: std::ptr::null(),
        len: 0,
    };

    #[inline]
    pub const fn from_str(s: &str) -> Self {
        Self {
            ptr: s.as_ptr(),
            len: s.len(),
        }
    }

    /// Converts this slice back to `&str`.
    ///
    /// # Safety
    /// `self.ptr` must be valid for reads of `self.len` UTF-8 bytes for lifetime `'a`
    /// (unless `self.len == 0`).
    #[inline]
    pub unsafe fn as_str<'a>(self) -> &'a str {
        if self.len == 0 || self.ptr.is_null() {
            return "";
        }
        let bytes = unsafe { slice::from_raw_parts(self.ptr, self.len) };
        str::from_utf8(bytes).unwrap_or("")
    }
}

/// 128-bit UUID passed as two `u64` halves for consistent C-ABI layout across
/// compilers and platforms.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub struct UuidBytes {
    pub hi: u64,
    pub lo: u64,
}

impl UuidBytes {
    #[inline]
    pub const fn from_u128(v: u128) -> Self {
        Self {
            hi: (v >> 64) as u64,
            lo: v as u64,
        }
    }

    #[inline]
    pub const fn to_u128(self) -> u128 {
        ((self.hi as u128) << 64) | (self.lo as u128)
    }
}

/// Control flow returned by cancellable plugin hooks.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AbiFlow {
    Continue = 0,
    Cancel = 1,
}

/// Log severity passed to the host logger.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AbiLogLevel {
    Debug = 0,
    Info = 1,
    Warn = 2,
    Error = 3,
}

/// Formatted text message passed across the ABI.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AbiText {
    pub text: StrSlice,
    /// `0x00RRGGBB` RGB color, or [`NO_COLOR`] for default formatting.
    pub color: u32,
    pub bold: bool,
    pub italic: bool,
}

impl AbiText {
    #[inline]
    pub const fn plain(s: &str) -> Self {
        Self {
            text: StrSlice::from_str(s),
            color: NO_COLOR,
            bold: false,
            italic: false,
        }
    }
}

/// 3D double-precision vector passed by value across the C-ABI.
///
/// Using a `#[repr(C)]` struct instead of raw `[f64; 3]` avoids C array-to-pointer
/// decay mismatches across compilers.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct AbiVec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl AbiVec3 {
    #[inline]
    pub const fn from_array(v: [f64; 3]) -> Self {
        Self {
            x: v[0],
            y: v[1],
            z: v[2],
        }
    }

    #[inline]
    pub const fn to_array(self) -> [f64; 3] {
        [self.x, self.y, self.z]
    }
}

/// Snapshot of an online player passed across the ABI.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AbiPlayer {
    pub uuid: UuidBytes,
    pub name: StrSlice,
    pub dimension: StrSlice,
    pub position: AbiVec3,
    pub yaw: f32,
    pub pitch: f32,
    pub health: f32,
    /// 0 survival, 1 creative, 2 adventure, 3 spectator.
    pub game_mode: i32,
    /// Operator level 0..=4.
    pub permission: u8,
    pub entity_id: i32,
    pub on_ground: bool,
    pub sneaking: bool,
    pub sprinting: bool,
    pub flying: bool,
    pub fake: bool,
}

/// Slash command registration submitted by a plugin.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AbiCommand {
    /// Brigadier-like usage string, e.g. `"hello [name:word]"`.
    pub usage: StrSlice,
    /// Minimum operator level (0 = everyone, 2 = op, 4 = owner).
    pub op_level: u8,
    /// If true, replaces any vanilla command with the same root name.
    pub replace_vanilla: bool,
}

/// Synchronous callback invoked by the host for each online player.
pub type PlayersCallback = unsafe extern "C" fn(user_data: *mut c_void, player: *const AbiPlayer);

/// Synchronous callback invoked by the host with a borrowed string result.
pub type StringCallback = unsafe extern "C" fn(user_data: *mut c_void, value: StrSlice);

/// Synchronous callback invoked by a plugin to register each slash command.
pub type CommandCallback = unsafe extern "C" fn(user_data: *mut c_void, cmd: *const AbiCommand);

/// Synchronous callback invoked by a plugin during `on_chat` to send replies.
pub type ReplyCallback = unsafe extern "C" fn(user_data: *mut c_void, reply: AbiText);

/// Opaque handle handed to plugin callbacks so they can call back into the host.
#[repr(C)]
pub struct HostHandle {
    pub ctx: *mut c_void,
    pub vtable: *const HostVTable,
    pub plugin_id: StrSlice,
}

/// Function table implemented by `horizon-plugin-host` and passed to plugins.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct HostVTable {
    pub struct_size: usize,

    pub log: unsafe extern "C" fn(
        ctx: *mut c_void,
        level: AbiLogLevel,
        plugin_id: StrSlice,
        message: StrSlice,
    ),

    pub tell: unsafe extern "C" fn(ctx: *mut c_void, player: UuidBytes, text: AbiText) -> bool,
    pub broadcast: unsafe extern "C" fn(ctx: *mut c_void, text: AbiText),
    pub action_bar:
        unsafe extern "C" fn(ctx: *mut c_void, player: UuidBytes, text: AbiText) -> bool,
    pub title: unsafe extern "C" fn(
        ctx: *mut c_void,
        player: UuidBytes,
        title: AbiText,
        subtitle: AbiText,
        fade_in: i32,
        stay: i32,
        fade_out: i32,
    ) -> bool,
    pub kick: unsafe extern "C" fn(ctx: *mut c_void, player: UuidBytes, reason: AbiText) -> bool,

    pub for_each_player:
        unsafe extern "C" fn(ctx: *mut c_void, cb: PlayersCallback, user_data: *mut c_void),

    pub teleport_player: unsafe extern "C" fn(
        ctx: *mut c_void,
        player: UuidBytes,
        dimension: StrSlice,
        pos: AbiVec3,
        yaw: f32,
        pitch: f32,
    ) -> bool,
    pub launch_player:
        unsafe extern "C" fn(ctx: *mut c_void, player: UuidBytes, velocity: AbiVec3) -> bool,
    pub set_game_mode:
        unsafe extern "C" fn(ctx: *mut c_void, player: UuidBytes, game_mode: i32) -> bool,
    pub set_player_health:
        unsafe extern "C" fn(ctx: *mut c_void, player: UuidBytes, health: f32) -> bool,
    pub give_experience:
        unsafe extern "C" fn(ctx: *mut c_void, player: UuidBytes, points: u32) -> bool,

    pub play_sound: unsafe extern "C" fn(
        ctx: *mut c_void,
        player: UuidBytes,
        sound: StrSlice,
        category: StrSlice,
        has_pos: bool,
        pos: AbiVec3,
        volume: f32,
        pitch: f32,
    ) -> bool,
    pub send_particles: unsafe extern "C" fn(
        ctx: *mut c_void,
        player: UuidBytes,
        particle: StrSlice,
        pos: AbiVec3,
        spread: AbiVec3,
        speed: f64,
        count: i32,
        force: bool,
    ) -> bool,
    pub lightning_bolt: unsafe extern "C" fn(
        ctx: *mut c_void,
        dimension: StrSlice,
        pos: AbiVec3,
        visual_only: bool,
    ) -> bool,

    pub summon: unsafe extern "C" fn(
        ctx: *mut c_void,
        dimension: StrSlice,
        kind: StrSlice,
        pos: AbiVec3,
        out_entity_id: *mut u32,
    ) -> bool,
    pub remove_entity:
        unsafe extern "C" fn(ctx: *mut c_void, dimension: StrSlice, entity_id: u32) -> bool,
    pub hurt_entity: unsafe extern "C" fn(
        ctx: *mut c_void,
        dimension: StrSlice,
        entity_id: u32,
        amount: f32,
        damage_type: StrSlice,
    ) -> bool,

    pub run_command: unsafe extern "C" fn(ctx: *mut c_void, command: StrSlice) -> bool,
    pub world_dir:
        unsafe extern "C" fn(ctx: *mut c_void, cb: StringCallback, user_data: *mut c_void) -> bool,
    pub data_dir: unsafe extern "C" fn(
        ctx: *mut c_void,
        plugin_id: StrSlice,
        cb: StringCallback,
        user_data: *mut c_void,
    ) -> bool,
    pub world_seed: unsafe extern "C" fn(ctx: *mut c_void, out_seed: *mut i64) -> bool,
    pub day_time: unsafe extern "C" fn(ctx: *mut c_void) -> i64,
    pub refresh_commands: unsafe extern "C" fn(ctx: *mut c_void),
}

/// Function table exported by every plugin via [`PluginDeclaration`].
#[repr(C)]
#[derive(Clone, Copy)]
pub struct PluginVTable {
    pub struct_size: usize,

    pub create: unsafe extern "C" fn() -> *mut c_void,
    pub destroy: unsafe extern "C" fn(plugin: *mut c_void),

    pub on_enable: unsafe extern "C" fn(plugin: *mut c_void, host: *mut HostHandle),
    pub on_disable: unsafe extern "C" fn(plugin: *mut c_void, host: *mut HostHandle),

    pub register_commands:
        unsafe extern "C" fn(plugin: *mut c_void, cb: CommandCallback, user_data: *mut c_void),

    pub on_tick: unsafe extern "C" fn(plugin: *mut c_void, host: *mut HostHandle, tick: u64),
    pub on_player_join: unsafe extern "C" fn(
        plugin: *mut c_void,
        host: *mut HostHandle,
        uuid: UuidBytes,
        name: StrSlice,
    ),
    pub on_player_quit: unsafe extern "C" fn(
        plugin: *mut c_void,
        host: *mut HostHandle,
        uuid: UuidBytes,
        name: StrSlice,
    ),
    pub on_player_death: unsafe extern "C" fn(
        plugin: *mut c_void,
        host: *mut HostHandle,
        uuid: UuidBytes,
        has_cause: bool,
        cause: StrSlice,
    ),
    pub on_player_respawn: unsafe extern "C" fn(
        plugin: *mut c_void,
        host: *mut HostHandle,
        uuid: UuidBytes,
        name: StrSlice,
    ),
    pub on_chat: unsafe extern "C" fn(
        plugin: *mut c_void,
        uuid: UuidBytes,
        name: StrSlice,
        permission: u8,
        message: StrSlice,
        reply_cb: ReplyCallback,
        reply_data: *mut c_void,
    ) -> AbiFlow,
    pub on_command: unsafe extern "C" fn(
        plugin: *mut c_void,
        host: *mut HostHandle,
        player: *const AbiPlayer,
        command: StrSlice,
    ) -> AbiFlow,
    pub on_console_command: unsafe extern "C" fn(
        plugin: *mut c_void,
        host: *mut HostHandle,
        command: StrSlice,
    ) -> AbiFlow,
    pub on_use_item: unsafe extern "C" fn(
        plugin: *mut c_void,
        host: *mut HostHandle,
        item_id: StrSlice,
        count: u32,
    ) -> AbiFlow,
    pub on_interact_entity: unsafe extern "C" fn(
        plugin: *mut c_void,
        host: *mut HostHandle,
        entity_id: i32,
        kind: StrSlice,
        has_item: bool,
        item_id: StrSlice,
    ) -> AbiFlow,
    pub on_attack_entity: unsafe extern "C" fn(
        plugin: *mut c_void,
        host: *mut HostHandle,
        entity_id: i32,
        kind: StrSlice,
        pos: AbiVec3,
    ) -> AbiFlow,
}

/// Static declaration returned by `horizon_plugin_entry()`.
#[repr(C)]
pub struct PluginDeclaration {
    pub magic: [u8; 4],
    pub abi_version: u32,
    pub id: StrSlice,
    pub name: StrSlice,
    pub version: StrSlice,
    pub authors: StrSlice,
    pub description: StrSlice,
    pub vtable: PluginVTable,
}

// SAFETY: PluginDeclaration holds only static string pointers and function pointers.
unsafe impl Sync for PluginDeclaration {}

/// Signature of the `horizon_plugin_entry` symbol exported by every plugin.
pub type PluginEntryFn = unsafe extern "C" fn() -> *const PluginDeclaration;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_roundtrip() {
        let raw: u128 = 0x0123_4567_89ab_cdef_fedc_ba98_7654_3210;
        let abi = UuidBytes::from_u128(raw);
        assert_eq!(abi.hi, 0x0123_4567_89ab_cdef);
        assert_eq!(abi.lo, 0xfedc_ba98_7654_3210);
        assert_eq!(abi.to_u128(), raw);
    }

    #[test]
    fn str_slice_roundtrip() {
        let s = "hello horizon";
        let slice = StrSlice::from_str(s);
        let back = unsafe { slice.as_str() };
        assert_eq!(back, s);
        assert_eq!(unsafe { StrSlice::EMPTY.as_str() }, "");
    }
}
