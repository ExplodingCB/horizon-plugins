//! Safe wrapper around the host's C-ABI callback vtable.

use std::ffi::c_void;
use std::path::PathBuf;

use horizon_plugin_abi::{
    AbiLogLevel, AbiPlayer, AbiVec3, HostHandle, HostVTable, StrSlice, UuidBytes,
};

use crate::plugin::Player;
use crate::text::Text;

/// Safe handle for interacting with the running Horizon server.
pub struct Host<'a> {
    handle: &'a mut HostHandle,
}

impl<'a> Host<'a> {
    /// Wraps a raw [`HostHandle`] borrowed from the host for the duration of a hook call.
    ///
    /// # Safety
    /// `handle` must be a valid, non-null pointer with a valid `vtable` for lifetime `'a`.
    pub(crate) unsafe fn from_raw(handle: *mut HostHandle) -> Self {
        Self {
            handle: unsafe { &mut *handle },
        }
    }

    #[inline]
    fn vtable(&self) -> &HostVTable {
        unsafe { &*self.handle.vtable }
    }

    #[inline]
    fn ctx(&self) -> *mut c_void {
        self.handle.ctx
    }

    #[inline]
    fn plugin_id(&self) -> StrSlice {
        self.handle.plugin_id
    }

    /// Writes a log line at `INFO` level tagged with this plugin's ID.
    pub fn log_info(&self, msg: &str) {
        unsafe {
            (self.vtable().log)(
                self.ctx(),
                AbiLogLevel::Info,
                self.plugin_id(),
                StrSlice::from_str(msg),
            )
        };
    }

    /// Writes a log line at `WARN` level tagged with this plugin's ID.
    pub fn log_warn(&self, msg: &str) {
        unsafe {
            (self.vtable().log)(
                self.ctx(),
                AbiLogLevel::Warn,
                self.plugin_id(),
                StrSlice::from_str(msg),
            )
        };
    }

    /// Writes a log line at `ERROR` level tagged with this plugin's ID.
    pub fn log_error(&self, msg: &str) {
        unsafe {
            (self.vtable().log)(
                self.ctx(),
                AbiLogLevel::Error,
                self.plugin_id(),
                StrSlice::from_str(msg),
            )
        };
    }

    /// Writes a log line at `DEBUG` level tagged with this plugin's ID.
    pub fn log_debug(&self, msg: &str) {
        unsafe {
            (self.vtable().log)(
                self.ctx(),
                AbiLogLevel::Debug,
                self.plugin_id(),
                StrSlice::from_str(msg),
            )
        };
    }

    /// Sends a private system/chat message to a specific player.
    pub fn tell(&mut self, player_uuid: u128, message: impl Into<Text>) -> bool {
        let text = message.into();
        unsafe {
            (self.vtable().tell)(self.ctx(), UuidBytes::from_u128(player_uuid), text.as_abi())
        }
    }

    /// Broadcasts a message to all online players (and server log).
    pub fn broadcast(&mut self, message: impl Into<Text>) {
        let text = message.into();
        unsafe { (self.vtable().broadcast)(self.ctx(), text.as_abi()) };
    }

    /// Displays an action-bar message above a player's hotbar.
    pub fn action_bar(&mut self, player_uuid: u128, message: impl Into<Text>) -> bool {
        let text = message.into();
        unsafe {
            (self.vtable().action_bar)(self.ctx(), UuidBytes::from_u128(player_uuid), text.as_abi())
        }
    }

    /// Displays a screen title and subtitle to a player (durations in ticks).
    pub fn title(
        &mut self,
        player_uuid: u128,
        title: impl Into<Text>,
        subtitle: impl Into<Text>,
        fade_in: i32,
        stay: i32,
        fade_out: i32,
    ) -> bool {
        let t = title.into();
        let s = subtitle.into();
        unsafe {
            (self.vtable().title)(
                self.ctx(),
                UuidBytes::from_u128(player_uuid),
                t.as_abi(),
                s.as_abi(),
                fade_in,
                stay,
                fade_out,
            )
        }
    }

    /// Disconnects a player with a reason message.
    pub fn kick(&mut self, player_uuid: u128, reason: impl Into<Text>) -> bool {
        let text = reason.into();
        unsafe {
            (self.vtable().kick)(self.ctx(), UuidBytes::from_u128(player_uuid), text.as_abi())
        }
    }

    /// Returns a snapshot of all currently connected players.
    pub fn players(&self) -> Vec<Player> {
        let mut out: Vec<Player> = Vec::new();
        unsafe extern "C" fn collect(user_data: *mut c_void, raw: *const AbiPlayer) {
            if user_data.is_null() || raw.is_null() {
                return;
            }
            let list = unsafe { &mut *(user_data as *mut Vec<Player>) };
            let p = unsafe { &*raw };
            list.push(Player::from_abi(p));
        }
        unsafe {
            (self.vtable().for_each_player)(
                self.ctx(),
                collect,
                (&mut out as *mut Vec<Player>).cast::<c_void>(),
            );
        }
        out
    }

    /// Finds an online player by case-insensitive username.
    pub fn player_by_name(&self, name: &str) -> Option<Player> {
        self.players()
            .into_iter()
            .find(|p| p.name.eq_ignore_ascii_case(name))
    }

    /// Finds an online player by UUID.
    pub fn player_by_uuid(&self, uuid: u128) -> Option<Player> {
        self.players().into_iter().find(|p| p.uuid == uuid)
    }

    /// Teleports a player to a dimension, position, and look rotation.
    pub fn teleport(
        &mut self,
        player_uuid: u128,
        dimension: &str,
        pos: [f64; 3],
        yaw: f32,
        pitch: f32,
    ) -> bool {
        unsafe {
            (self.vtable().teleport_player)(
                self.ctx(),
                UuidBytes::from_u128(player_uuid),
                StrSlice::from_str(dimension),
                AbiVec3::from_array(pos),
                yaw,
                pitch,
            )
        }
    }

    /// Applies an instantaneous velocity impulse to a player.
    pub fn launch_player(&mut self, player_uuid: u128, velocity: [f64; 3]) -> bool {
        unsafe {
            (self.vtable().launch_player)(
                self.ctx(),
                UuidBytes::from_u128(player_uuid),
                AbiVec3::from_array(velocity),
            )
        }
    }

    /// Changes a player's game mode (`0` survival, `1` creative, `2` adventure, `3` spectator).
    pub fn set_game_mode(&mut self, player_uuid: u128, mode: i32) -> bool {
        unsafe {
            (self.vtable().set_game_mode)(self.ctx(), UuidBytes::from_u128(player_uuid), mode)
        }
    }

    /// Sets a player's health points (20.0 = full health).
    pub fn set_player_health(&mut self, player_uuid: u128, health: f32) -> bool {
        unsafe {
            (self.vtable().set_player_health)(self.ctx(), UuidBytes::from_u128(player_uuid), health)
        }
    }

    /// Grants experience points to a player.
    pub fn give_experience(&mut self, player_uuid: u128, points: u32) -> bool {
        unsafe {
            (self.vtable().give_experience)(self.ctx(), UuidBytes::from_u128(player_uuid), points)
        }
    }

    /// Plays a sound event to a player (e.g. `"minecraft:entity.experience_orb.pickup"`).
    pub fn play_sound(
        &mut self,
        player_uuid: u128,
        sound: &str,
        category: &str,
        at: Option<[f64; 3]>,
        volume: f32,
        pitch: f32,
    ) -> bool {
        let (has_pos, pos) = match at {
            Some(p) => (true, AbiVec3::from_array(p)),
            None => (false, AbiVec3::default()),
        };
        unsafe {
            (self.vtable().play_sound)(
                self.ctx(),
                UuidBytes::from_u128(player_uuid),
                StrSlice::from_str(sound),
                StrSlice::from_str(category),
                has_pos,
                pos,
                volume,
                pitch,
            )
        }
    }

    /// Spawns particles visible to a specific player (e.g. `"minecraft:flame"` or `"happy_villager"`).
    #[allow(clippy::too_many_arguments)]
    pub fn send_particles(
        &mut self,
        player_uuid: u128,
        particle: &str,
        pos: [f64; 3],
        spread: [f64; 3],
        speed: f64,
        count: i32,
        force: bool,
    ) -> bool {
        unsafe {
            (self.vtable().send_particles)(
                self.ctx(),
                UuidBytes::from_u128(player_uuid),
                StrSlice::from_str(particle),
                AbiVec3::from_array(pos),
                AbiVec3::from_array(spread),
                speed,
                count,
                force,
            )
        }
    }

    /// Strikes a lightning bolt at `pos` in `dimension`.
    pub fn lightning_bolt(&mut self, dimension: &str, pos: [f64; 3], visual_only: bool) -> bool {
        unsafe {
            (self.vtable().lightning_bolt)(
                self.ctx(),
                StrSlice::from_str(dimension),
                AbiVec3::from_array(pos),
                visual_only,
            )
        }
    }

    /// Summons an entity (e.g. `"minecraft:pig"`) at `pos` and returns its entity ID.
    pub fn summon(&mut self, dimension: &str, kind: &str, pos: [f64; 3]) -> Option<u32> {
        let mut id: u32 = 0;
        let ok = unsafe {
            (self.vtable().summon)(
                self.ctx(),
                StrSlice::from_str(dimension),
                StrSlice::from_str(kind),
                AbiVec3::from_array(pos),
                &mut id as *mut u32,
            )
        };
        ok.then_some(id)
    }

    /// Removes an entity by ID.
    pub fn remove_entity(&mut self, dimension: &str, entity_id: u32) -> bool {
        unsafe {
            (self.vtable().remove_entity)(self.ctx(), StrSlice::from_str(dimension), entity_id)
        }
    }

    /// Deals damage to an entity (e.g. damage_type `"minecraft:generic"`).
    pub fn hurt_entity(
        &mut self,
        dimension: &str,
        entity_id: u32,
        amount: f32,
        damage_type: &str,
    ) -> bool {
        unsafe {
            (self.vtable().hurt_entity)(
                self.ctx(),
                StrSlice::from_str(dimension),
                entity_id,
                amount,
                StrSlice::from_str(damage_type),
            )
        }
    }

    /// Executes a server command as console (without a leading `/`).
    pub fn run_command(&mut self, command: &str) -> bool {
        unsafe { (self.vtable().run_command)(self.ctx(), StrSlice::from_str(command)) }
    }

    /// Returns the active world directory, if loaded.
    pub fn world_dir(&self) -> Option<PathBuf> {
        let mut out: Option<PathBuf> = None;
        unsafe extern "C" fn capture(user_data: *mut c_void, value: StrSlice) {
            if user_data.is_null() {
                return;
            }
            let slot = unsafe { &mut *(user_data as *mut Option<PathBuf>) };
            let s = unsafe { value.as_str() };
            if !s.is_empty() {
                *slot = Some(PathBuf::from(s));
            }
        }
        let ok = unsafe {
            (self.vtable().world_dir)(
                self.ctx(),
                capture,
                (&mut out as *mut Option<PathBuf>).cast::<c_void>(),
            )
        };
        if ok {
            out
        } else {
            None
        }
    }

    /// Returns this plugin's dedicated configuration/data directory
    /// (typically `<plugins_dir>/<plugin_id>/`).
    pub fn data_dir(&self) -> Option<PathBuf> {
        let mut out: Option<PathBuf> = None;
        unsafe extern "C" fn capture(user_data: *mut c_void, value: StrSlice) {
            if user_data.is_null() {
                return;
            }
            let slot = unsafe { &mut *(user_data as *mut Option<PathBuf>) };
            let s = unsafe { value.as_str() };
            if !s.is_empty() {
                *slot = Some(PathBuf::from(s));
            }
        }
        let ok = unsafe {
            (self.vtable().data_dir)(
                self.ctx(),
                self.plugin_id(),
                capture,
                (&mut out as *mut Option<PathBuf>).cast::<c_void>(),
            )
        };
        if ok {
            out
        } else {
            None
        }
    }

    /// Returns the world's seed, if available.
    pub fn world_seed(&self) -> Option<i64> {
        let mut seed = 0i64;
        let ok = unsafe { (self.vtable().world_seed)(self.ctx(), &mut seed as *mut i64) };
        ok.then_some(seed)
    }

    /// Returns the current world day time in ticks.
    pub fn day_time(&self) -> i64 {
        unsafe { (self.vtable().day_time)(self.ctx()) }
    }

    /// Asks the server to rebuild and re-send the command tree to online players.
    pub fn refresh_commands(&mut self) {
        unsafe { (self.vtable().refresh_commands)(self.ctx()) };
    }
}
