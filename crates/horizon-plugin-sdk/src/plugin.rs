//! Core `Plugin` trait and safe event/data types.

use std::ffi::c_void;

use horizon_plugin_abi::{AbiFlow, AbiPlayer, ReplyCallback};

use crate::host::Host;
use crate::text::Text;

/// Whether an event should continue to other plugins / vanilla or be cancelled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    Continue,
    Cancel,
}

impl From<Flow> for AbiFlow {
    fn from(f: Flow) -> Self {
        match f {
            Flow::Continue => AbiFlow::Continue,
            Flow::Cancel => AbiFlow::Cancel,
        }
    }
}

/// Owned snapshot of an online player.
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    pub uuid: u128,
    pub name: String,
    pub dimension: String,
    pub position: [f64; 3],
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

impl Player {
    pub fn is_op(&self) -> bool {
        self.permission >= 2
    }

    pub(crate) fn from_abi(raw: &AbiPlayer) -> Self {
        Self {
            uuid: raw.uuid.to_u128(),
            name: unsafe { raw.name.as_str() }.to_owned(),
            dimension: unsafe { raw.dimension.as_str() }.to_owned(),
            position: raw.position.to_array(),
            yaw: raw.yaw,
            pitch: raw.pitch,
            health: raw.health,
            game_mode: raw.game_mode,
            permission: raw.permission,
            entity_id: raw.entity_id,
            on_ground: raw.on_ground,
            sneaking: raw.sneaking,
            sprinting: raw.sprinting,
            flying: raw.flying,
            fake: raw.fake,
        }
    }
}

/// Slash command definition registered into the server's command tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    /// Brigadier-like usage string, e.g. `"hello [target:word]"`.
    pub usage: String,
    /// Minimum operator permission level (0 = everyone, 2 = op, 4 = owner).
    pub op_level: u8,
    /// Whether this command overrides a vanilla command of the same root name.
    pub replace_vanilla: bool,
}

impl Command {
    /// Creates a command usable by all players (`op_level = 0`).
    pub fn new(usage: impl Into<String>) -> Self {
        Self {
            usage: usage.into(),
            op_level: 0,
            replace_vanilla: false,
        }
    }

    /// Creates an operator-only command with the given level (typically `2`).
    pub fn op(usage: impl Into<String>, level: u8) -> Self {
        Self {
            usage: usage.into(),
            op_level: level,
            replace_vanilla: false,
        }
    }

    pub fn op_level(mut self, level: u8) -> Self {
        self.op_level = level;
        self
    }

    pub fn replace_vanilla(mut self, replace: bool) -> Self {
        self.replace_vanilla = replace;
        self
    }
}

/// Chat event context delivered to [`Plugin::on_chat`].
pub struct ChatContext<'a> {
    pub player_uuid: u128,
    pub player_name: &'a str,
    pub permission: u8,
    pub message: &'a str,
    reply_cb: ReplyCallback,
    reply_data: *mut c_void,
}

impl<'a> ChatContext<'a> {
    pub(crate) fn new(
        player_uuid: u128,
        player_name: &'a str,
        permission: u8,
        message: &'a str,
        reply_cb: ReplyCallback,
        reply_data: *mut c_void,
    ) -> Self {
        Self {
            player_uuid,
            player_name,
            permission,
            message,
            reply_cb,
            reply_data,
        }
    }

    /// Queues a reply message shown to the player who sent the chat message.
    pub fn reply(&mut self, msg: impl Into<Text>) {
        let text = msg.into();
        unsafe { (self.reply_cb)(self.reply_data, text.as_abi()) };
    }
}

/// The main trait every Horizon plugin implements.
///
/// Implement [`Default`] + [`Plugin`] on your plugin struct and export it with
/// [`crate::export_plugin!`]. All callbacks receive `&mut self` directly — no
/// boilerplate `Mutex` wrappers required.
pub trait Plugin: Default + Send + 'static {
    /// Called once after the plugin library is loaded and validated.
    fn on_enable(&mut self, _host: &mut Host<'_>) {}

    /// Called before the server shuts down or the plugin is unloaded/reloaded.
    fn on_disable(&mut self, _host: &mut Host<'_>) {}

    /// Declares slash commands to register in the server's command tree.
    fn commands(&self) -> Vec<Command> {
        Vec::new()
    }

    /// Called once per server tick (20 TPS). `tick` monotonically increments from 0.
    fn on_tick(&mut self, _host: &mut Host<'_>, _tick: u64) {}

    /// Called when a player joins the server.
    fn on_player_join(&mut self, _host: &mut Host<'_>, _player_uuid: u128, _name: &str) {}

    /// Called when a player disconnects from the server.
    fn on_player_quit(&mut self, _host: &mut Host<'_>, _player_uuid: u128, _name: &str) {}

    /// Called when a player dies.
    fn on_player_death(&mut self, _host: &mut Host<'_>, _player_uuid: u128, _cause: Option<&str>) {}

    /// Called when a player respawns.
    fn on_player_respawn(&mut self, _host: &mut Host<'_>, _player_uuid: u128, _name: &str) {}

    /// Called when a player sends a chat message. Return [`Flow::Cancel`] to suppress it.
    fn on_chat(&mut self, _ctx: &mut ChatContext<'_>) -> Flow {
        Flow::Continue
    }

    /// Called when a player executes a slash command (`command` has no leading `/`).
    /// Return [`Flow::Cancel`] when this plugin handled the command.
    fn on_command(&mut self, _host: &mut Host<'_>, _player: &Player, _command: &str) -> Flow {
        Flow::Continue
    }

    /// Called when a command is run from the server console (`command` has no leading `/`).
    /// Return [`Flow::Cancel`] when this plugin handled the command.
    fn on_console_command(&mut self, _host: &mut Host<'_>, _command: &str) -> Flow {
        Flow::Continue
    }

    /// Called when a player uses an item in hand.
    fn on_use_item(&mut self, _host: &mut Host<'_>, _item_id: &str, _count: u32) -> Flow {
        Flow::Continue
    }

    /// Called when a player right-clicks/interacts with an entity.
    fn on_interact_entity(
        &mut self,
        _host: &mut Host<'_>,
        _entity_id: i32,
        _kind: &str,
        _held_item: Option<&str>,
    ) -> Flow {
        Flow::Continue
    }

    /// Called when a player attacks an entity.
    fn on_attack_entity(
        &mut self,
        _host: &mut Host<'_>,
        _entity_id: i32,
        _kind: &str,
        _pos: [f64; 3],
    ) -> Flow {
        Flow::Continue
    }
}
