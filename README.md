# horizon-plugins

A dynamic Rust (`.so` / `.dylib` / `.dll`) plugin framework and safe SDK for **Horizon** Minecraft servers.

Drop compiled Rust plugin libraries straight into your server's `plugins/` folder — no recompiling the server engine required.

---

## Features

- **Stable C-ABI (`horizon-plugin-abi`)** — Versioned `#[repr(C)]` vtable contract (`ABI_MAGIC = "HZPL"`, `ABI_VERSION = 1`) with zero Rust-ABI fragility and zero cross-allocator frees.
- **Safe, ergonomic Rust SDK (`horizon-plugin-sdk`)** — Implement the `Plugin` trait with `&mut self` (no `Mutex` boilerplate) and export via `export_plugin!`.
- **Panic-safe FFI boundary** — Panics inside any plugin hook are caught and logged instead of crashing the server.
- **Built-in `/plugins` management** — `/plugins`, `/plugins list`, `/plugins info <id>`, and `/plugins reload` (OP level 2) work both in-game and from console.
- **Live-reloading `Config` helper** — Auto-generates commented `plugins/<id>/config.cfg` files with mtime-based hot reload.
- **Zero-server unit & integration testing** — `horizon-plugin-host` ships `MockEngineHost` so you can load and test real compiled `.so` plugins directly under `cargo test`.

---

## Workspace Layout

| Crate | Purpose |
| --- | --- |
| [`crates/horizon-plugin-abi`](crates/horizon-plugin-abi) | Zero-dependency `#[repr(C)]` ABI types, `HostVTable`, `PluginVTable`, `PluginDeclaration`. |
| [`crates/horizon-plugin-sdk`](crates/horizon-plugin-sdk) | Safe Rust SDK (`Plugin`, `Host`, `Text`, `Color`, `Command`, `Config`, `export_plugin!`). |
| [`crates/horizon-plugin-host`](crates/horizon-plugin-host) | Dynamic loader (`libloading`), `PluginManager`, `EngineHost` trait, and `MockEngineHost`. |
| [`examples/hello-plugin`](examples/hello-plugin) | Minimal `cdylib` plugin (`/hello`, `/launch-me`, join greeting + sound, `!ping` chat hook). |
| [`examples/motd-announcer`](examples/motd-announcer) | Join title MOTD + scheduled `on_tick` broadcasts with live-reloading `Config`. |

---

## Writing a Plugin

### 1. Create a `cdylib` crate

```toml
[package]
name = "my-horizon-plugin"
version = "0.1.0"
edition = "2021"

[lib]
crate-type = ["cdylib"]

[dependencies]
horizon-plugin-sdk = { git = "https://github.com/ExplodingCB/horizon-plugins" }
```

### 2. Implement `Plugin` and call `export_plugin!`

```rust
use horizon_plugin_sdk::prelude::*;

#[derive(Default)]
struct MyPlugin;

impl Plugin for MyPlugin {
    fn on_enable(&mut self, host: &mut Host<'_>) {
        host.log_info("MyPlugin is online!");
    }

    fn commands(&self) -> Vec<Command> {
        vec![Command::new("greet [name:word]")]
    }

    fn on_player_join(&mut self, host: &mut Host<'_>, player_uuid: u128, name: &str) {
        host.action_bar(
            player_uuid,
            Text::colored(format!("Welcome, {name}!"), Color::GREEN).bold(),
        );
    }

    fn on_command(&mut self, host: &mut Host<'_>, player: &Player, command: &str) -> Flow {
        let mut parts = command.split_whitespace();
        if parts.next() == Some("greet") {
            let who = parts.next().unwrap_or(&player.name);
            host.tell(player.uuid, Text::colored(format!("Hey {who}!"), Color::GOLD));
            return Flow::Cancel;
        }
        Flow::Continue
    }
}

export_plugin! {
    type: MyPlugin,
    id: "my-plugin",
    name: "My Plugin",
    version: env!("CARGO_PKG_VERSION"),
    authors: "Your Name",
    description: "Says hello to players",
}
```

### 3. Build and install

```bash
cargo build --release
cp target/release/libmy_horizon_plugin.so /path/to/server/plugins/
```

Start (or `/plugins reload`) your Horizon server and run `/plugins` or `/greet` in-game.

> **Linux glibc note:** Build your plugin targeting a glibc version `<=` your server's glibc (e.g., on the same distro/container or with `cargo-zigbuild` targeting `x86_64-unknown-linux-gnu.2.38`).

---

## Embedding `horizon-plugin-host` in a Horizon Server

To give any Horizon engine dynamic plugin support:

1. Depend on `horizon-plugin-host`.
2. Implement `horizon_plugin_host::EngineHost` over Horizon's `mod_api::Host`.
3. Create a `PluginManager`, call `load_dir(&plugins_dir, &mut adapter)` on server start, and forward `Hooks` (`register_commands`, `server_tick`, `player_logged_in`, `player_logged_out`, `player_died`, `player_respawned`, `player_chat_v2`, `perform_command`, `perform_console_command`, `use_item`, `interact_entity`, `attack_entity`, `server_stopping`) to `PluginManager::dispatch_*`.

---

## Available Hooks & Host API (ABI v1)

**Plugin Hooks:**
- Lifecycle: `on_enable`, `on_disable`, `commands`
- Server: `on_tick` (20 TPS)
- Players: `on_player_join`, `on_player_quit`, `on_player_death`, `on_player_respawn`
- Chat & Commands: `on_chat` (cancellable + reply), `on_command` (cancellable), `on_console_command` (cancellable)
- Gameplay: `on_use_item`, `on_interact_entity`, `on_attack_entity`

**Host API (`host.*`):**
- Messaging & UI: `tell`, `broadcast`, `action_bar`, `title`, `kick`, `log_{debug,info,warn,error}`
- Players: `players`, `player_by_name`, `player_by_uuid`, `teleport`, `launch_player`, `set_game_mode`, `set_player_health`, `give_experience`
- Effects & Entities: `play_sound`, `send_particles`, `lightning_bolt`, `summon`, `remove_entity`, `hurt_entity`
- World & Commands: `run_command`, `refresh_commands`, `world_dir`, `data_dir`, `world_seed`, `day_time`

---

## Building & Testing This Repo

```bash
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
```

The integration test in `crates/horizon-plugin-host/tests/dynamic_loading.rs` compiles `hello-plugin` and `motd-announcer` into real shared libraries and loads, exercises, reloads, and unloads them end-to-end.

---

## License

MIT — see [LICENSE](LICENSE).
