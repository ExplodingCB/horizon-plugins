//! Engine abstraction trait implemented by Horizon (or [`crate::MockEngineHost`] in tests)
//! and C-ABI vtable bridge.

use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

use horizon_plugin_abi::{
    AbiFlow, AbiLogLevel, AbiPlayer, AbiText, AbiVec3, HostHandle, HostVTable, PlayersCallback,
    StrSlice, StringCallback, UuidBytes, NO_COLOR,
};

/// Log severity emitted by plugins or the loader.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogLevel {
    Debug,
    Info,
    Warn,
    Error,
}

impl From<AbiLogLevel> for LogLevel {
    fn from(level: AbiLogLevel) -> Self {
        match level {
            AbiLogLevel::Debug => Self::Debug,
            AbiLogLevel::Info => Self::Info,
            AbiLogLevel::Warn => Self::Warn,
            AbiLogLevel::Error => Self::Error,
        }
    }
}

/// Control flow returned by cancellable hooks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Continue,
    Cancel,
}

impl From<AbiFlow> for Flow {
    fn from(f: AbiFlow) -> Self {
        match f {
            AbiFlow::Continue => Self::Continue,
            AbiFlow::Cancel => Self::Cancel,
        }
    }
}

/// Formatted text message passed from a plugin to the server engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextMessage {
    pub content: String,
    pub color: Option<u32>,
    pub bold: bool,
    pub italic: bool,
}

impl TextMessage {
    pub fn plain(s: impl Into<String>) -> Self {
        Self {
            content: s.into(),
            color: None,
            bold: false,
            italic: false,
        }
    }

    pub fn colored(s: impl Into<String>, rgb: u32) -> Self {
        Self {
            content: s.into(),
            color: Some(rgb & 0x00FF_FFFF),
            bold: false,
            italic: false,
        }
    }

    pub(crate) fn from_abi(raw: AbiText) -> Self {
        Self {
            content: unsafe { raw.text.as_str() }.to_owned(),
            color: if raw.color == NO_COLOR {
                None
            } else {
                Some(raw.color & 0x00FF_FFFF)
            },
            bold: raw.bold,
            italic: raw.italic,
        }
    }
}

/// Snapshot of an online player provided by the server engine.
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerSnapshot {
    pub uuid: u128,
    pub name: String,
    pub dimension: String,
    pub position: [f64; 3],
    pub yaw: f32,
    pub pitch: f32,
    pub health: f32,
    pub game_mode: i32,
    pub permission: u8,
    pub entity_id: i32,
    pub on_ground: bool,
    pub sneaking: bool,
    pub sprinting: bool,
    pub flying: bool,
    pub fake: bool,
}

impl PlayerSnapshot {
    pub(crate) fn as_abi(&self) -> AbiPlayer {
        AbiPlayer {
            uuid: UuidBytes::from_u128(self.uuid),
            name: StrSlice::from_str(&self.name),
            dimension: StrSlice::from_str(&self.dimension),
            position: AbiVec3::from_array(self.position),
            yaw: self.yaw,
            pitch: self.pitch,
            health: self.health,
            game_mode: self.game_mode,
            permission: self.permission,
            entity_id: self.entity_id,
            on_ground: self.on_ground,
            sneaking: self.sneaking,
            sprinting: self.sprinting,
            flying: self.flying,
            fake: self.fake,
        }
    }
}

/// Command submitted by a plugin (or the built-in `/plugins` manager) for registration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandRegistration {
    pub usage: String,
    pub op_level: u8,
    pub replace_vanilla: bool,
}

/// Server-engine backend trait implemented by the Horizon adapter (or [`crate::MockEngineHost`]).
pub trait EngineHost {
    fn log(&mut self, level: LogLevel, plugin_id: &str, message: &str) {
        let tag = match level {
            LogLevel::Debug => "DEBUG",
            LogLevel::Info => "INFO",
            LogLevel::Warn => "WARN",
            LogLevel::Error => "ERROR",
        };
        eprintln!("[{tag}] [plugin:{plugin_id}] {message}");
    }

    fn tell(&mut self, player_uuid: u128, message: TextMessage) -> bool;
    fn broadcast(&mut self, message: TextMessage);
    fn action_bar(&mut self, player_uuid: u128, message: TextMessage) -> bool;
    fn title(
        &mut self,
        player_uuid: u128,
        title: TextMessage,
        subtitle: TextMessage,
        fade_in: i32,
        stay: i32,
        fade_out: i32,
    ) -> bool;
    fn kick(&mut self, player_uuid: u128, reason: TextMessage) -> bool;

    fn players(&self) -> Vec<PlayerSnapshot>;

    fn teleport_player(
        &mut self,
        player_uuid: u128,
        dimension: &str,
        pos: [f64; 3],
        yaw: f32,
        pitch: f32,
    ) -> bool;
    fn launch_player(&mut self, player_uuid: u128, velocity: [f64; 3]) -> bool;
    fn set_game_mode(&mut self, player_uuid: u128, game_mode: i32) -> bool;
    fn set_player_health(&mut self, player_uuid: u128, health: f32) -> bool;
    fn give_experience(&mut self, player_uuid: u128, points: u32) -> bool;

    fn play_sound(
        &mut self,
        player_uuid: u128,
        sound: &str,
        category: &str,
        at: Option<[f64; 3]>,
        volume: f32,
        pitch: f32,
    ) -> bool;
    #[allow(clippy::too_many_arguments)]
    fn send_particles(
        &mut self,
        player_uuid: u128,
        particle: &str,
        pos: [f64; 3],
        spread: [f64; 3],
        speed: f64,
        count: i32,
        force: bool,
    ) -> bool;
    fn lightning_bolt(&mut self, dimension: &str, pos: [f64; 3], visual_only: bool) -> bool;

    fn summon(&mut self, dimension: &str, kind: &str, pos: [f64; 3]) -> Option<u32>;
    fn remove_entity(&mut self, dimension: &str, entity_id: u32) -> bool;
    fn hurt_entity(
        &mut self,
        dimension: &str,
        entity_id: u32,
        amount: f32,
        damage_type: &str,
    ) -> bool;

    fn run_command(&mut self, command: &str) -> bool;
    fn world_dir(&self) -> Option<PathBuf>;
    fn world_seed(&self) -> Option<i64>;
    fn day_time(&self) -> i64;
    fn refresh_commands(&mut self);
}

/// Thin concrete struct passed as `HostHandle.ctx` so we never cast fat pointers through FFI.
pub(crate) struct HostBridge<'a> {
    pub engine: &'a mut dyn EngineHost,
    pub plugins_dir: Option<&'a Path>,
}

pub(crate) fn with_host_handle<R>(
    engine: &mut dyn EngineHost,
    plugins_dir: Option<&Path>,
    plugin_id: &str,
    f: impl FnOnce(*mut HostHandle) -> R,
) -> R {
    let mut bridge = HostBridge {
        engine,
        plugins_dir,
    };
    let mut handle = HostHandle {
        ctx: (&mut bridge as *mut HostBridge<'_>).cast::<c_void>(),
        vtable: &HOST_VTABLE as *const HostVTable,
        plugin_id: StrSlice::from_str(plugin_id),
    };
    f(&mut handle as *mut HostHandle)
}

#[inline]
unsafe fn bridge<'a>(ctx: *mut c_void) -> Option<&'a mut HostBridge<'a>> {
    if ctx.is_null() {
        None
    } else {
        Some(unsafe { &mut *(ctx.cast::<HostBridge<'a>>()) })
    }
}

unsafe extern "C" fn host_log(
    ctx: *mut c_void,
    level: AbiLogLevel,
    plugin_id: StrSlice,
    message: StrSlice,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if let Some(b) = unsafe { bridge(ctx) } {
            let id = unsafe { plugin_id.as_str() };
            let msg = unsafe { message.as_str() };
            b.engine.log(LogLevel::from(level), id, msg);
        }
    }));
}

unsafe extern "C" fn host_tell(ctx: *mut c_void, player: UuidBytes, text: AbiText) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(b) = (unsafe { bridge(ctx) }) else {
            return false;
        };
        b.engine.tell(player.to_u128(), TextMessage::from_abi(text))
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_broadcast(ctx: *mut c_void, text: AbiText) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if let Some(b) = unsafe { bridge(ctx) } {
            b.engine.broadcast(TextMessage::from_abi(text));
        }
    }));
}

unsafe extern "C" fn host_action_bar(ctx: *mut c_void, player: UuidBytes, text: AbiText) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(b) = (unsafe { bridge(ctx) }) else {
            return false;
        };
        b.engine
            .action_bar(player.to_u128(), TextMessage::from_abi(text))
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_title(
    ctx: *mut c_void,
    player: UuidBytes,
    title: AbiText,
    subtitle: AbiText,
    fade_in: i32,
    stay: i32,
    fade_out: i32,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(b) = (unsafe { bridge(ctx) }) else {
            return false;
        };
        b.engine.title(
            player.to_u128(),
            TextMessage::from_abi(title),
            TextMessage::from_abi(subtitle),
            fade_in,
            stay,
            fade_out,
        )
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_kick(ctx: *mut c_void, player: UuidBytes, reason: AbiText) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(b) = (unsafe { bridge(ctx) }) else {
            return false;
        };
        b.engine
            .kick(player.to_u128(), TextMessage::from_abi(reason))
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_for_each_player(
    ctx: *mut c_void,
    cb: PlayersCallback,
    user_data: *mut c_void,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let Some(b) = (unsafe { bridge(ctx) }) else {
            return;
        };
        let players = b.engine.players();
        for p in &players {
            let abi = p.as_abi();
            unsafe { cb(user_data, &abi as *const AbiPlayer) };
        }
    }));
}

unsafe extern "C" fn host_teleport_player(
    ctx: *mut c_void,
    player: UuidBytes,
    dimension: StrSlice,
    pos: AbiVec3,
    yaw: f32,
    pitch: f32,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(b) = (unsafe { bridge(ctx) }) else {
            return false;
        };
        let dim = unsafe { dimension.as_str() };
        b.engine
            .teleport_player(player.to_u128(), dim, pos.to_array(), yaw, pitch)
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_launch_player(
    ctx: *mut c_void,
    player: UuidBytes,
    velocity: AbiVec3,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(b) = (unsafe { bridge(ctx) }) else {
            return false;
        };
        b.engine
            .launch_player(player.to_u128(), velocity.to_array())
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_set_game_mode(
    ctx: *mut c_void,
    player: UuidBytes,
    game_mode: i32,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(b) = (unsafe { bridge(ctx) }) else {
            return false;
        };
        b.engine.set_game_mode(player.to_u128(), game_mode)
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_set_player_health(
    ctx: *mut c_void,
    player: UuidBytes,
    health: f32,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(b) = (unsafe { bridge(ctx) }) else {
            return false;
        };
        b.engine.set_player_health(player.to_u128(), health)
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_give_experience(
    ctx: *mut c_void,
    player: UuidBytes,
    points: u32,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(b) = (unsafe { bridge(ctx) }) else {
            return false;
        };
        b.engine.give_experience(player.to_u128(), points)
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_play_sound(
    ctx: *mut c_void,
    player: UuidBytes,
    sound: StrSlice,
    category: StrSlice,
    has_pos: bool,
    pos: AbiVec3,
    volume: f32,
    pitch: f32,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(b) = (unsafe { bridge(ctx) }) else {
            return false;
        };
        let sound = unsafe { sound.as_str() };
        let category = unsafe { category.as_str() };
        b.engine.play_sound(
            player.to_u128(),
            sound,
            category,
            has_pos.then_some(pos.to_array()),
            volume,
            pitch,
        )
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_send_particles(
    ctx: *mut c_void,
    player: UuidBytes,
    particle: StrSlice,
    pos: AbiVec3,
    spread: AbiVec3,
    speed: f64,
    count: i32,
    force: bool,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(b) = (unsafe { bridge(ctx) }) else {
            return false;
        };
        let particle = unsafe { particle.as_str() };
        b.engine.send_particles(
            player.to_u128(),
            particle,
            pos.to_array(),
            spread.to_array(),
            speed,
            count,
            force,
        )
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_lightning_bolt(
    ctx: *mut c_void,
    dimension: StrSlice,
    pos: AbiVec3,
    visual_only: bool,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(b) = (unsafe { bridge(ctx) }) else {
            return false;
        };
        let dim = unsafe { dimension.as_str() };
        b.engine.lightning_bolt(dim, pos.to_array(), visual_only)
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_summon(
    ctx: *mut c_void,
    dimension: StrSlice,
    kind: StrSlice,
    pos: AbiVec3,
    out_entity_id: *mut u32,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(b) = (unsafe { bridge(ctx) }) else {
            return false;
        };
        let dim = unsafe { dimension.as_str() };
        let kind = unsafe { kind.as_str() };
        if let Some(id) = b.engine.summon(dim, kind, pos.to_array()) {
            if !out_entity_id.is_null() {
                unsafe { *out_entity_id = id };
            }
            true
        } else {
            false
        }
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_remove_entity(
    ctx: *mut c_void,
    dimension: StrSlice,
    entity_id: u32,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(b) = (unsafe { bridge(ctx) }) else {
            return false;
        };
        let dim = unsafe { dimension.as_str() };
        b.engine.remove_entity(dim, entity_id)
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_hurt_entity(
    ctx: *mut c_void,
    dimension: StrSlice,
    entity_id: u32,
    amount: f32,
    damage_type: StrSlice,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(b) = (unsafe { bridge(ctx) }) else {
            return false;
        };
        let dim = unsafe { dimension.as_str() };
        let dmg = unsafe { damage_type.as_str() };
        b.engine.hurt_entity(dim, entity_id, amount, dmg)
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_run_command(ctx: *mut c_void, command: StrSlice) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(b) = (unsafe { bridge(ctx) }) else {
            return false;
        };
        let cmd = unsafe { command.as_str() };
        b.engine.run_command(cmd)
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_world_dir(
    ctx: *mut c_void,
    cb: StringCallback,
    user_data: *mut c_void,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(b) = (unsafe { bridge(ctx) }) else {
            return false;
        };
        let Some(dir) = b.engine.world_dir() else {
            return false;
        };
        let s = dir.to_string_lossy();
        unsafe { cb(user_data, StrSlice::from_str(&s)) };
        true
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_data_dir(
    ctx: *mut c_void,
    plugin_id: StrSlice,
    cb: StringCallback,
    user_data: *mut c_void,
) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(b) = (unsafe { bridge(ctx) }) else {
            return false;
        };
        let id = unsafe { plugin_id.as_str() };
        let base = b
            .plugins_dir
            .map(Path::to_path_buf)
            .or_else(|| b.engine.world_dir().map(|w| w.join("plugins")));
        let Some(base) = base else {
            return false;
        };
        let dir = base.join(id);
        let s = dir.to_string_lossy();
        unsafe { cb(user_data, StrSlice::from_str(&s)) };
        true
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_world_seed(ctx: *mut c_void, out_seed: *mut i64) -> bool {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(b) = (unsafe { bridge(ctx) }) else {
            return false;
        };
        let Some(seed) = b.engine.world_seed() else {
            return false;
        };
        if !out_seed.is_null() {
            unsafe { *out_seed = seed };
        }
        true
    }))
    .unwrap_or(false)
}

unsafe extern "C" fn host_day_time(ctx: *mut c_void) -> i64 {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(b) = (unsafe { bridge(ctx) }) else {
            return 0;
        };
        b.engine.day_time()
    }))
    .unwrap_or(0)
}

unsafe extern "C" fn host_refresh_commands(ctx: *mut c_void) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if let Some(b) = unsafe { bridge(ctx) } {
            b.engine.refresh_commands();
        }
    }));
}

static HOST_VTABLE: HostVTable = HostVTable {
    struct_size: std::mem::size_of::<HostVTable>(),
    log: host_log,
    tell: host_tell,
    broadcast: host_broadcast,
    action_bar: host_action_bar,
    title: host_title,
    kick: host_kick,
    for_each_player: host_for_each_player,
    teleport_player: host_teleport_player,
    launch_player: host_launch_player,
    set_game_mode: host_set_game_mode,
    set_player_health: host_set_player_health,
    give_experience: host_give_experience,
    play_sound: host_play_sound,
    send_particles: host_send_particles,
    lightning_bolt: host_lightning_bolt,
    summon: host_summon,
    remove_entity: host_remove_entity,
    hurt_entity: host_hurt_entity,
    run_command: host_run_command,
    world_dir: host_world_dir,
    data_dir: host_data_dir,
    world_seed: host_world_seed,
    day_time: host_day_time,
    refresh_commands: host_refresh_commands,
};
