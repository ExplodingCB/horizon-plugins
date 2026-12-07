use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command as ProcessCommand;

use horizon_plugin_host::{Flow, LoadError, MockEngineHost, PluginManager, PLUGIN_EXTENSION};

fn cdylib_filename(crate_name: &str) -> String {
    let lib = crate_name.replace('-', "_");
    #[cfg(target_os = "windows")]
    {
        format!("{lib}.{PLUGIN_EXTENSION}")
    }
    #[cfg(not(target_os = "windows"))]
    {
        format!("lib{lib}.{PLUGIN_EXTENSION}")
    }
}

fn ensure_example_plugins_built() -> PathBuf {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("workspace root");

    let status = ProcessCommand::new(env!("CARGO"))
        .args(["build", "-p", "hello-plugin", "-p", "motd-announcer"])
        .current_dir(workspace_root)
        .status()
        .expect("failed to invoke cargo build for example plugins");
    assert!(status.success(), "building example cdylib plugins failed");

    let target_dir = std::env::var_os("CARGO_TARGET_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| workspace_root.join("target"));
    target_dir.join("debug")
}

fn temp_plugins_dir(tag: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("horizon-plugins-test-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn loads_runs_reloads_and_unloads_real_cdylib_plugins() {
    let build_dir = ensure_example_plugins_built();
    let plugins_dir = temp_plugins_dir("e2e");

    for crate_name in ["hello-plugin", "motd-announcer"] {
        let fname = cdylib_filename(crate_name);
        let src = build_dir.join(&fname);
        assert!(
            src.exists(),
            "expected compiled plugin at {}",
            src.display()
        );
        fs::copy(&src, plugins_dir.join(&fname)).unwrap();
    }

    let mut host = MockEngineHost::new();
    host.world_seed = Some(42);
    let alice = host.add_player(1, "Alice", 0);
    let op = host.add_player(2, "Admin", 2);

    let manager = PluginManager::new();
    let report = manager.load_dir(&plugins_dir, &mut host);
    assert!(
        report.errors.is_empty(),
        "unexpected load errors: {:?}",
        report.errors
    );
    assert_eq!(report.loaded.len(), 2);

    // Duplicate load is rejected cleanly.
    let dup_path = plugins_dir.join(cdylib_filename("hello-plugin"));
    let dup_err = manager
        .load_file(&dup_path, &mut host)
        .expect_err("duplicate plugin id should fail");
    assert!(matches!(dup_err, LoadError::DuplicateId(ref id) if id == "hello-plugin"));

    // Commands from built-in manager + both dynamic plugins are collected.
    let cmds = manager.collect_commands();
    assert!(cmds.iter().any(|c| c.usage == "plugins"));
    assert!(cmds.iter().any(|c| c.usage == "hello [target:word]"));
    assert!(cmds.iter().any(|c| c.usage == "launch-me"));
    assert!(cmds.iter().any(|c| c.usage == "motd"));
    assert!(cmds
        .iter()
        .any(|c| c.usage == "motd reload" && c.op_level == 2));

    // Player join triggers action bar + sound (hello-plugin) and title (motd-announcer).
    manager.dispatch_player_join(&mut host, alice.uuid, &alice.name);
    assert_eq!(host.action_bars.len(), 1);
    assert!(host.action_bars[0]
        .1
        .content
        .contains("Welcome to Horizon, Alice!"));
    assert_eq!(host.sounds.len(), 1);
    assert_eq!(
        host.sounds[0].sound,
        "minecraft:entity.experience_orb.pickup"
    );
    assert_eq!(host.titles.len(), 1);
    assert_eq!(host.titles[0].1.content, "Welcome!");

    // Player commands.
    assert_eq!(
        manager.dispatch_command(&mut host, &alice, "hello Steve"),
        Flow::Cancel
    );
    assert!(host
        .tells
        .last()
        .unwrap()
        .1
        .content
        .contains("Hello, Steve!"));

    assert_eq!(
        manager.dispatch_command(&mut host, &alice, "/launch-me"),
        Flow::Cancel
    );
    assert_eq!(host.launches.len(), 1);
    assert_eq!(host.launches[0].1, [0.0, 1.2, 0.0]);
    assert_eq!(host.particles.len(), 1);
    assert_eq!(host.particles[0].particle, "minecraft:cloud");

    // Unhandled command continues to vanilla.
    assert_eq!(
        manager.dispatch_command(&mut host, &alice, "seed"),
        Flow::Continue
    );

    // Chat hook: !ping cancels and replies; regular chat passes through.
    let mut replies = Vec::new();
    assert_eq!(
        manager.dispatch_chat(alice.uuid, &alice.name, 0, "!ping", &mut replies),
        Flow::Cancel
    );
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].content, "Pong!");

    replies.clear();
    assert_eq!(
        manager.dispatch_chat(alice.uuid, &alice.name, 0, "hello everyone", &mut replies),
        Flow::Continue
    );
    assert!(replies.is_empty());

    // Console command.
    assert_eq!(
        manager.dispatch_console_command(&mut host, "hello"),
        Flow::Cancel
    );
    assert!(host
        .logs
        .iter()
        .any(|(_, id, msg)| id == "hello-plugin" && msg.contains("2 player(s) online")));

    // Config file was auto-created by motd-announcer; customize interval and reload.
    let cfg_path = plugins_dir.join("motd-announcer").join("config.cfg");
    assert!(
        cfg_path.exists(),
        "expected auto-created {}",
        cfg_path.display()
    );
    fs::write(
        &cfg_path,
        "join_title = Custom SMP\njoin_subtitle = Dynamic Rust\ninterval_seconds = 1\nannouncements = Tip One | Tip Two\n",
    )
    .unwrap();

    // Non-op cannot reload motd; op can.
    assert_eq!(
        manager.dispatch_command(&mut host, &alice, "motd reload"),
        Flow::Cancel
    );
    assert!(host
        .tells
        .last()
        .unwrap()
        .1
        .content
        .contains("Operator permission required"));

    assert_eq!(
        manager.dispatch_command(&mut host, &op, "motd reload"),
        Flow::Cancel
    );
    assert!(host
        .tells
        .last()
        .unwrap()
        .1
        .content
        .contains("Reloaded motd-announcer config"));

    // Tick 21 times (ticks 0..=20) so tick 20 triggers the 1-second announcement.
    for _ in 0..=20 {
        manager.dispatch_tick(&mut host);
    }
    assert_eq!(host.broadcasts.len(), 1);
    assert_eq!(host.broadcasts[0].content, "[Tip] Tip One");

    // Built-in /plugins commands.
    assert_eq!(
        manager.dispatch_command(&mut host, &alice, "plugins"),
        Flow::Cancel
    );
    let list_msg = &host.tells.last().unwrap().1.content;
    assert!(list_msg.contains("Plugins (2):"));
    assert!(list_msg.contains("hello-plugin"));
    assert!(list_msg.contains("motd-announcer"));

    assert_eq!(
        manager.dispatch_command(&mut host, &alice, "plugins info hello-plugin"),
        Flow::Cancel
    );
    assert!(host
        .tells
        .iter()
        .any(|(_, m)| m.content.contains("Hello Plugin")));

    // /plugins reload requires op level 2.
    assert_eq!(
        manager.dispatch_command(&mut host, &alice, "plugins reload"),
        Flow::Cancel
    );
    assert_eq!(host.refresh_commands_count, 0);

    assert_eq!(
        manager.dispatch_command(&mut host, &op, "plugins reload"),
        Flow::Cancel
    );
    assert_eq!(host.refresh_commands_count, 1);
    assert_eq!(manager.list().len(), 2);

    // Clean shutdown calls on_disable and drops both libraries.
    manager.shutdown(&mut host);
    assert!(manager.list().is_empty());
    assert!(host
        .logs
        .iter()
        .any(|(_, id, msg)| id == "hello-plugin" && msg.contains("shutting down")));

    let _ = fs::remove_dir_all(&plugins_dir);
}

#[test]
fn rejects_corrupt_library_without_panicking() {
    let plugins_dir = temp_plugins_dir("corrupt");
    let bogus = plugins_dir.join(format!("not_a_plugin.{PLUGIN_EXTENSION}"));
    fs::write(&bogus, b"definitely not an ELF binary").unwrap();

    let mut host = MockEngineHost::new();
    let manager = PluginManager::new();
    let report = manager.load_dir(&plugins_dir, &mut host);

    assert!(report.loaded.is_empty());
    assert_eq!(report.errors.len(), 1);
    assert!(matches!(report.errors[0].1, LoadError::LibraryLoad(_)));

    let _ = fs::remove_dir_all(&plugins_dir);
}
