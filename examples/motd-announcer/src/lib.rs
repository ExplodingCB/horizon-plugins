//! Example plugin demonstrating live-reloading [`Config`], scheduled `on_tick`
//! broadcasts, join titles, and `/motd` / `/motd reload` commands.

use horizon_plugin_sdk::prelude::*;

const TICKS_PER_SECOND: u64 = 20;

#[derive(Default)]
struct MotdAnnouncer {
    config: Option<Config>,
    next_index: usize,
}

impl MotdAnnouncer {
    fn motd_title(&self) -> String {
        self.config
            .as_ref()
            .and_then(|c| c.get_str("join_title"))
            .unwrap_or("Welcome!")
            .to_owned()
    }

    fn motd_subtitle(&self) -> String {
        self.config
            .as_ref()
            .and_then(|c| c.get_str("join_subtitle"))
            .unwrap_or("Powered by horizon-plugins")
            .to_owned()
    }

    fn announcements(&self) -> Vec<String> {
        self.config
            .as_ref()
            .map(|c| c.get_list("announcements", '|'))
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| {
                vec![
                    "Use /plugins to see loaded dynamic plugins!".to_owned(),
                    "Edit plugins/motd-announcer/config.cfg to customize these tips.".to_owned(),
                ]
            })
    }

    fn interval_ticks(&self) -> u64 {
        let secs = self
            .config
            .as_ref()
            .map(|c| c.get_u64("interval_seconds", 300))
            .unwrap_or(300);
        secs.max(1) * TICKS_PER_SECOND
    }
}

impl Plugin for MotdAnnouncer {
    fn on_enable(&mut self, host: &mut Host<'_>) {
        if let Some(dir) = host.data_dir() {
            let mut cfg = Config::new(dir.join("config.cfg"))
                .default_entry(
                    "join_title",
                    "Welcome!",
                    Some("Title displayed to players on join"),
                )
                .default_entry(
                    "join_subtitle",
                    "Powered by horizon-plugins",
                    Some("Subtitle displayed under the join title"),
                )
                .default_entry(
                    "interval_seconds",
                    "300",
                    Some("How often to broadcast a rotating tip (in seconds)"),
                )
                .default_entry(
                    "announcements",
                    "Use /plugins to see loaded dynamic plugins! | Edit plugins/motd-announcer/config.cfg to customize these tips.",
                    Some("Pipe-separated (|) rotating announcements"),
                );
            if let Err(e) = cfg.load_or_create() {
                host.log_warn(&format!("failed to load config: {e}"));
            } else {
                host.log_info(&format!("loaded config from {}", cfg.path().display()));
            }
            self.config = Some(cfg);
        }
    }

    fn commands(&self) -> Vec<Command> {
        vec![Command::new("motd"), Command::op("motd reload", 2)]
    }

    fn on_player_join(&mut self, host: &mut Host<'_>, player_uuid: u128, _name: &str) {
        host.title(
            player_uuid,
            Text::colored(self.motd_title(), Color::GOLD).bold(),
            Text::colored(self.motd_subtitle(), Color::GRAY),
            10,
            60,
            20,
        );
    }

    fn on_tick(&mut self, host: &mut Host<'_>, tick: u64) {
        if tick > 0 && tick.is_multiple_of(100) {
            if let Some(cfg) = self.config.as_mut() {
                if cfg.reload_if_changed() {
                    host.log_info("reloaded config.cfg after disk change");
                }
            }
        }

        let interval = self.interval_ticks();
        if tick > 0 && tick.is_multiple_of(interval) && !host.players().is_empty() {
            let messages = self.announcements();
            let msg = &messages[self.next_index % messages.len()];
            self.next_index = self.next_index.wrapping_add(1);
            host.broadcast(Text::colored(format!("[Tip] {msg}"), Color::YELLOW));
        }
    }

    fn on_command(&mut self, host: &mut Host<'_>, player: &Player, command: &str) -> Flow {
        let mut parts = command.split_whitespace();
        if parts.next() != Some("motd") {
            return Flow::Continue;
        }
        match parts.next() {
            Some("reload") => {
                if !player.is_op() {
                    host.tell(
                        player.uuid,
                        Text::colored("Operator permission required.", Color::RED),
                    );
                    return Flow::Cancel;
                }
                if let Some(cfg) = self.config.as_mut() {
                    match cfg.reload() {
                        Ok(()) => {
                            host.tell(
                                player.uuid,
                                Text::colored("Reloaded motd-announcer config.", Color::GREEN),
                            );
                        }
                        Err(e) => {
                            host.tell(
                                player.uuid,
                                Text::colored(format!("Reload failed: {e}"), Color::RED),
                            );
                        }
                    }
                }
                Flow::Cancel
            }
            _ => {
                host.tell(
                    player.uuid,
                    Text::colored(
                        format!("{} — {}", self.motd_title(), self.motd_subtitle()),
                        Color::GOLD,
                    ),
                );
                Flow::Cancel
            }
        }
    }
}

export_plugin! {
    type: MotdAnnouncer,
    id: "motd-announcer",
    name: "MOTD & Announcer",
    version: env!("CARGO_PKG_VERSION"),
    authors: "Chase Culbertson",
    description: "Configurable join title MOTD and periodic server tips",
}
