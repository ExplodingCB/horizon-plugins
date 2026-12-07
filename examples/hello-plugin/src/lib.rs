//! Minimal example Horizon dynamic plugin.
//!
//! Demonstrates:
//! - Registering player slash commands (`/hello [name:word]`, `/launch-me`)
//! - Handling console commands (`hello`)
//! - Greeting players on join with a sound + action bar
//! - Intercepting & cancelling chat messages (`!ping`)

use horizon_plugin_sdk::prelude::*;

#[derive(Default)]
struct HelloPlugin {
    greetings_sent: u64,
}

impl Plugin for HelloPlugin {
    fn on_enable(&mut self, host: &mut Host<'_>) {
        host.log_info("HelloPlugin enabled!");
    }

    fn on_disable(&mut self, host: &mut Host<'_>) {
        host.log_info(&format!(
            "HelloPlugin shutting down after {} greeting(s).",
            self.greetings_sent
        ));
    }

    fn commands(&self) -> Vec<Command> {
        vec![
            Command::new("hello [target:word]"),
            Command::new("launch-me"),
        ]
    }

    fn on_player_join(&mut self, host: &mut Host<'_>, player_uuid: u128, name: &str) {
        self.greetings_sent += 1;
        host.action_bar(
            player_uuid,
            Text::colored(format!("Welcome to Horizon, {name}!"), Color::GREEN).bold(),
        );
        host.play_sound(
            player_uuid,
            "minecraft:entity.experience_orb.pickup",
            "player",
            None,
            0.8,
            1.2,
        );
    }

    fn on_chat(&mut self, ctx: &mut ChatContext<'_>) -> Flow {
        if ctx.message.trim().eq_ignore_ascii_case("!ping") {
            ctx.reply(Text::colored("Pong!", Color::AQUA));
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn on_command(&mut self, host: &mut Host<'_>, player: &Player, command: &str) -> Flow {
        let mut parts = command.split_whitespace();
        match parts.next() {
            Some("hello") => {
                let target = parts.next().unwrap_or(&player.name);
                self.greetings_sent += 1;
                host.tell(
                    player.uuid,
                    Text::colored(
                        format!("Hello, {target}! (greeting #{})", self.greetings_sent),
                        Color::GOLD,
                    ),
                );
                Flow::Cancel
            }
            Some("launch-me") => {
                host.launch_player(player.uuid, [0.0, 1.2, 0.0]);
                host.send_particles(
                    player.uuid,
                    "minecraft:cloud",
                    player.position,
                    [0.4, 0.2, 0.4],
                    0.05,
                    12,
                    false,
                );
                host.tell(player.uuid, Text::colored("Whoosh!", Color::AQUA));
                Flow::Cancel
            }
            _ => Flow::Continue,
        }
    }

    fn on_console_command(&mut self, host: &mut Host<'_>, command: &str) -> Flow {
        if command.trim().eq_ignore_ascii_case("hello") {
            let count = host.players().len();
            host.log_info(&format!("Hello from console! {count} player(s) online."));
            return Flow::Cancel;
        }
        Flow::Continue
    }
}

export_plugin! {
    type: HelloPlugin,
    id: "hello-plugin",
    name: "Hello Plugin",
    version: env!("CARGO_PKG_VERSION"),
    authors: "Chase Culbertson",
    description: "Minimal example plugin with /hello, /launch-me, join greetings, and !ping",
}
