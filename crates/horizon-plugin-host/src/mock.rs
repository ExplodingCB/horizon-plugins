//! In-memory mock [`EngineHost`] for testing dynamic plugins without running Minecraft.

use std::path::PathBuf;

use crate::engine::{EngineHost, LogLevel, PlayerSnapshot, TextMessage};

/// Recorded sound call in [`MockEngineHost`].
#[derive(Clone, Debug, PartialEq)]
pub struct RecordedSound {
    pub player_uuid: u128,
    pub sound: String,
    pub category: String,
    pub at: Option<[f64; 3]>,
    pub volume: f32,
    pub pitch: f32,
}

/// Recorded particle burst in [`MockEngineHost`].
#[derive(Clone, Debug, PartialEq)]
pub struct RecordedParticles {
    pub player_uuid: u128,
    pub particle: String,
    pub pos: [f64; 3],
    pub spread: [f64; 3],
    pub speed: f64,
    pub count: i32,
    pub force: bool,
}

/// In-memory [`EngineHost`] that records every host call made by plugins.
#[derive(Default, Debug)]
pub struct MockEngineHost {
    pub players: Vec<PlayerSnapshot>,
    pub world_dir: Option<PathBuf>,
    pub world_seed: Option<i64>,
    pub day_time: i64,

    pub logs: Vec<(LogLevel, String, String)>,
    pub tells: Vec<(u128, TextMessage)>,
    pub broadcasts: Vec<TextMessage>,
    pub action_bars: Vec<(u128, TextMessage)>,
    pub titles: Vec<(u128, TextMessage, TextMessage, i32, i32, i32)>,
    pub kicks: Vec<(u128, TextMessage)>,
    pub teleports: Vec<(u128, String, [f64; 3], f32, f32)>,
    pub launches: Vec<(u128, [f64; 3])>,
    pub game_modes: Vec<(u128, i32)>,
    pub health_sets: Vec<(u128, f32)>,
    pub xp_given: Vec<(u128, u32)>,
    pub sounds: Vec<RecordedSound>,
    pub particles: Vec<RecordedParticles>,
    pub lightning: Vec<(String, [f64; 3], bool)>,
    pub summons: Vec<(String, String, [f64; 3], u32)>,
    pub removed_entities: Vec<(String, u32)>,
    pub hurt_entities: Vec<(String, u32, f32, String)>,
    pub commands_run: Vec<String>,
    pub refresh_commands_count: usize,
    next_entity_id: u32,
}

impl MockEngineHost {
    pub fn new() -> Self {
        Self {
            next_entity_id: 100,
            ..Self::default()
        }
    }

    pub fn add_player(&mut self, uuid: u128, name: &str, permission: u8) -> PlayerSnapshot {
        let p = PlayerSnapshot {
            uuid,
            name: name.to_owned(),
            dimension: "minecraft:overworld".to_owned(),
            position: [0.0, 64.0, 0.0],
            yaw: 0.0,
            pitch: 0.0,
            health: 20.0,
            game_mode: 0,
            permission,
            entity_id: (self.players.len() as i32) + 1,
            on_ground: true,
            sneaking: false,
            sprinting: false,
            flying: false,
            fake: false,
        };
        self.players.push(p.clone());
        p
    }
}

impl EngineHost for MockEngineHost {
    fn log(&mut self, level: LogLevel, plugin_id: &str, message: &str) {
        self.logs
            .push((level, plugin_id.to_owned(), message.to_owned()));
    }

    fn tell(&mut self, player_uuid: u128, message: TextMessage) -> bool {
        self.tells.push((player_uuid, message));
        true
    }

    fn broadcast(&mut self, message: TextMessage) {
        self.broadcasts.push(message);
    }

    fn action_bar(&mut self, player_uuid: u128, message: TextMessage) -> bool {
        self.action_bars.push((player_uuid, message));
        true
    }

    fn title(
        &mut self,
        player_uuid: u128,
        title: TextMessage,
        subtitle: TextMessage,
        fade_in: i32,
        stay: i32,
        fade_out: i32,
    ) -> bool {
        self.titles
            .push((player_uuid, title, subtitle, fade_in, stay, fade_out));
        true
    }

    fn kick(&mut self, player_uuid: u128, reason: TextMessage) -> bool {
        self.kicks.push((player_uuid, reason));
        true
    }

    fn players(&self) -> Vec<PlayerSnapshot> {
        self.players.clone()
    }

    fn teleport_player(
        &mut self,
        player_uuid: u128,
        dimension: &str,
        pos: [f64; 3],
        yaw: f32,
        pitch: f32,
    ) -> bool {
        self.teleports
            .push((player_uuid, dimension.to_owned(), pos, yaw, pitch));
        if let Some(p) = self.players.iter_mut().find(|p| p.uuid == player_uuid) {
            p.dimension = dimension.to_owned();
            p.position = pos;
            p.yaw = yaw;
            p.pitch = pitch;
        }
        true
    }

    fn launch_player(&mut self, player_uuid: u128, velocity: [f64; 3]) -> bool {
        self.launches.push((player_uuid, velocity));
        true
    }

    fn set_game_mode(&mut self, player_uuid: u128, game_mode: i32) -> bool {
        self.game_modes.push((player_uuid, game_mode));
        if let Some(p) = self.players.iter_mut().find(|p| p.uuid == player_uuid) {
            p.game_mode = game_mode;
        }
        true
    }

    fn set_player_health(&mut self, player_uuid: u128, health: f32) -> bool {
        self.health_sets.push((player_uuid, health));
        if let Some(p) = self.players.iter_mut().find(|p| p.uuid == player_uuid) {
            p.health = health;
        }
        true
    }

    fn give_experience(&mut self, player_uuid: u128, points: u32) -> bool {
        self.xp_given.push((player_uuid, points));
        true
    }

    fn play_sound(
        &mut self,
        player_uuid: u128,
        sound: &str,
        category: &str,
        at: Option<[f64; 3]>,
        volume: f32,
        pitch: f32,
    ) -> bool {
        self.sounds.push(RecordedSound {
            player_uuid,
            sound: sound.to_owned(),
            category: category.to_owned(),
            at,
            volume,
            pitch,
        });
        true
    }

    fn send_particles(
        &mut self,
        player_uuid: u128,
        particle: &str,
        pos: [f64; 3],
        spread: [f64; 3],
        speed: f64,
        count: i32,
        force: bool,
    ) -> bool {
        self.particles.push(RecordedParticles {
            player_uuid,
            particle: particle.to_owned(),
            pos,
            spread,
            speed,
            count,
            force,
        });
        true
    }

    fn lightning_bolt(&mut self, dimension: &str, pos: [f64; 3], visual_only: bool) -> bool {
        self.lightning
            .push((dimension.to_owned(), pos, visual_only));
        true
    }

    fn summon(&mut self, dimension: &str, kind: &str, pos: [f64; 3]) -> Option<u32> {
        let id = self.next_entity_id;
        self.next_entity_id += 1;
        self.summons
            .push((dimension.to_owned(), kind.to_owned(), pos, id));
        Some(id)
    }

    fn remove_entity(&mut self, dimension: &str, entity_id: u32) -> bool {
        self.removed_entities
            .push((dimension.to_owned(), entity_id));
        true
    }

    fn hurt_entity(
        &mut self,
        dimension: &str,
        entity_id: u32,
        amount: f32,
        damage_type: &str,
    ) -> bool {
        self.hurt_entities.push((
            dimension.to_owned(),
            entity_id,
            amount,
            damage_type.to_owned(),
        ));
        true
    }

    fn run_command(&mut self, command: &str) -> bool {
        self.commands_run.push(command.to_owned());
        true
    }

    fn world_dir(&self) -> Option<PathBuf> {
        self.world_dir.clone()
    }

    fn world_seed(&self) -> Option<i64> {
        self.world_seed
    }

    fn day_time(&self) -> i64 {
        self.day_time
    }

    fn refresh_commands(&mut self) {
        self.refresh_commands_count += 1;
    }
}
