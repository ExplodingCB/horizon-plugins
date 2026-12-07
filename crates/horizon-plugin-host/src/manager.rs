//! Plugin manager: discovery, loading, hot-reload, hook dispatch, and `/plugins` command.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock};

use crate::engine::{CommandRegistration, EngineHost, Flow, LogLevel, PlayerSnapshot, TextMessage};
use crate::loader::{LoadError, LoadedPlugin, PluginInfo, PLUGIN_EXTENSION};

const COLOR_GREEN: u32 = 0x55FF55;
const COLOR_AQUA: u32 = 0x55FFFF;
const COLOR_GRAY: u32 = 0xAAAAAA;
const COLOR_RED: u32 = 0xFF5555;
const COLOR_GOLD: u32 = 0xFFAA00;

/// Summary returned by [`PluginManager::load_dir`] and [`PluginManager::reload`].
#[derive(Debug, Default)]
pub struct LoadReport {
    pub loaded: Vec<PluginInfo>,
    pub errors: Vec<(PathBuf, LoadError)>,
}

/// Manages all dynamically loaded plugins for a Horizon server.
#[derive(Default)]
pub struct PluginManager {
    plugins_dir: RwLock<Option<PathBuf>>,
    plugins: RwLock<Vec<Arc<LoadedPlugin>>>,
    plugin_count: AtomicUsize,
    tick_counter: AtomicU64,
}

impl PluginManager {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` when at least one dynamic plugin is currently loaded.
    #[inline]
    pub fn has_plugins(&self) -> bool {
        self.plugin_count.load(Ordering::Relaxed) > 0
    }

    /// Returns the configured plugins directory, if set.
    pub fn plugins_dir(&self) -> Option<PathBuf> {
        self.plugins_dir.read().ok().and_then(|g| g.clone())
    }

    /// Returns metadata snapshots for all currently loaded plugins.
    pub fn list(&self) -> Vec<PluginInfo> {
        self.plugins
            .read()
            .map(|list| list.iter().map(|p| p.info.clone()).collect())
            .unwrap_or_default()
    }

    /// Returns metadata for a single plugin by ID.
    pub fn info(&self, id: &str) -> Option<PluginInfo> {
        self.plugins
            .read()
            .ok()?
            .iter()
            .find(|p| p.info.id.eq_ignore_ascii_case(id))
            .map(|p| p.info.clone())
    }

    /// Creates `dir` if missing, scans it for `*.so` / `*.dylib` / `*.dll` files
    /// in sorted order, loads each valid plugin, and calls `on_enable`.
    pub fn load_dir(&self, dir: &Path, engine: &mut dyn EngineHost) -> LoadReport {
        if let Ok(mut slot) = self.plugins_dir.write() {
            *slot = Some(dir.to_path_buf());
        }
        let mut report = LoadReport::default();

        if !dir.exists() {
            if let Err(e) = fs::create_dir_all(dir) {
                engine.log(
                    LogLevel::Warn,
                    "loader",
                    &format!("could not create plugins dir {}: {e}", dir.display()),
                );
                report.errors.push((dir.to_path_buf(), LoadError::Io(e)));
                return report;
            }
        }

        let entries = match fs::read_dir(dir) {
            Ok(e) => e,
            Err(e) => {
                engine.log(
                    LogLevel::Error,
                    "loader",
                    &format!("could not read plugins dir {}: {e}", dir.display()),
                );
                report.errors.push((dir.to_path_buf(), LoadError::Io(e)));
                return report;
            }
        };

        let mut files: Vec<PathBuf> = entries
            .filter_map(|entry| entry.ok().map(|e| e.path()))
            .filter(|p| {
                p.is_file()
                    && p.extension()
                        .and_then(|ext| ext.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case(PLUGIN_EXTENSION))
            })
            .collect();
        files.sort();

        for path in files {
            match self.load_file(&path, engine) {
                Ok(info) => report.loaded.push(info),
                Err(err) => {
                    engine.log(
                        LogLevel::Error,
                        "loader",
                        &format!("failed to load {}: {err}", path.display()),
                    );
                    report.errors.push((path, err));
                }
            }
        }

        engine.log(
            LogLevel::Info,
            "loader",
            &format!(
                "loaded {} plugin(s) from {} ({} error(s))",
                report.loaded.len(),
                dir.display(),
                report.errors.len()
            ),
        );

        report
    }

    /// Loads a single plugin file, validates its ABI, registers it, and calls `on_enable`.
    pub fn load_file(
        &self,
        path: &Path,
        engine: &mut dyn EngineHost,
    ) -> Result<PluginInfo, LoadError> {
        let plugin = Arc::new(LoadedPlugin::load(path)?);
        let info = plugin.info.clone();

        {
            let mut list = self.plugins.write().unwrap();
            if list
                .iter()
                .any(|existing| existing.info.id.eq_ignore_ascii_case(&info.id))
            {
                return Err(LoadError::DuplicateId(info.id));
            }
            list.push(Arc::clone(&plugin));
            self.plugin_count.store(list.len(), Ordering::Release);
        }

        let dir = self.plugins_dir();
        plugin.enable(engine, dir.as_deref());
        engine.log(
            LogLevel::Info,
            "loader",
            &format!("enabled {} v{} ({})", info.name, info.version, info.id),
        );
        Ok(info)
    }

    /// Calls `on_disable` on every loaded plugin (in reverse load order) and unloads all libraries.
    pub fn shutdown(&self, engine: &mut dyn EngineHost) {
        let dir = self.plugins_dir();
        let drained: Vec<Arc<LoadedPlugin>> = {
            let mut list = self.plugins.write().unwrap();
            self.plugin_count.store(0, Ordering::Release);
            std::mem::take(&mut *list)
        };
        for plugin in drained.into_iter().rev() {
            plugin.disable(engine, dir.as_deref());
            engine.log(
                LogLevel::Info,
                "loader",
                &format!("disabled {} ({})", plugin.info.name, plugin.info.id),
            );
            drop(plugin);
        }
    }

    /// Unloads all plugins, re-scans the configured plugins directory, and refreshes commands.
    pub fn reload(&self, engine: &mut dyn EngineHost) -> LoadReport {
        self.shutdown(engine);
        let Some(dir) = self.plugins_dir() else {
            return LoadReport::default();
        };
        let report = self.load_dir(&dir, engine);
        engine.refresh_commands();
        report
    }

    fn snapshot(&self) -> Vec<Arc<LoadedPlugin>> {
        self.plugins.read().map(|l| l.clone()).unwrap_or_default()
    }

    /// Returns all slash commands to register: the built-in `/plugins` commands plus
    /// every command declared by loaded plugins.
    pub fn collect_commands(&self) -> Vec<CommandRegistration> {
        let mut out = vec![
            CommandRegistration {
                usage: "plugins".to_owned(),
                op_level: 0,
                replace_vanilla: false,
            },
            CommandRegistration {
                usage: "plugins list".to_owned(),
                op_level: 0,
                replace_vanilla: false,
            },
            CommandRegistration {
                usage: "plugins info <id:word>".to_owned(),
                op_level: 0,
                replace_vanilla: false,
            },
            CommandRegistration {
                usage: "plugins reload".to_owned(),
                op_level: 2,
                replace_vanilla: false,
            },
        ];
        for plugin in self.snapshot() {
            out.extend(plugin.info.commands.iter().cloned());
        }
        out
    }

    pub fn dispatch_tick(&self, engine: &mut dyn EngineHost) {
        if !self.has_plugins() {
            return;
        }
        let tick = self.tick_counter.fetch_add(1, Ordering::Relaxed);
        let dir = self.plugins_dir();
        for plugin in self.snapshot() {
            plugin.on_tick(engine, dir.as_deref(), tick);
        }
    }

    pub fn dispatch_player_join(&self, engine: &mut dyn EngineHost, uuid: u128, name: &str) {
        if !self.has_plugins() {
            return;
        }
        let dir = self.plugins_dir();
        for plugin in self.snapshot() {
            plugin.on_player_join(engine, dir.as_deref(), uuid, name);
        }
    }

    pub fn dispatch_player_quit(&self, engine: &mut dyn EngineHost, uuid: u128, name: &str) {
        if !self.has_plugins() {
            return;
        }
        let dir = self.plugins_dir();
        for plugin in self.snapshot() {
            plugin.on_player_quit(engine, dir.as_deref(), uuid, name);
        }
    }

    pub fn dispatch_player_death(
        &self,
        engine: &mut dyn EngineHost,
        uuid: u128,
        cause: Option<&str>,
    ) {
        if !self.has_plugins() {
            return;
        }
        let dir = self.plugins_dir();
        for plugin in self.snapshot() {
            plugin.on_player_death(engine, dir.as_deref(), uuid, cause);
        }
    }

    pub fn dispatch_player_respawn(&self, engine: &mut dyn EngineHost, uuid: u128, name: &str) {
        if !self.has_plugins() {
            return;
        }
        let dir = self.plugins_dir();
        for plugin in self.snapshot() {
            plugin.on_player_respawn(engine, dir.as_deref(), uuid, name);
        }
    }

    pub fn dispatch_chat(
        &self,
        uuid: u128,
        name: &str,
        permission: u8,
        message: &str,
        replies: &mut Vec<TextMessage>,
    ) -> Flow {
        if !self.has_plugins() {
            return Flow::Continue;
        }
        for plugin in self.snapshot() {
            if plugin.on_chat(uuid, name, permission, message, replies) == Flow::Cancel {
                return Flow::Cancel;
            }
        }
        Flow::Continue
    }

    pub fn dispatch_command(
        &self,
        engine: &mut dyn EngineHost,
        player: &PlayerSnapshot,
        command: &str,
    ) -> Flow {
        let trimmed = command.trim().trim_start_matches('/');
        if let Some(handled) = self.handle_builtin_command(engine, Some(player), trimmed) {
            return handled;
        }
        if !self.has_plugins() {
            return Flow::Continue;
        }
        let dir = self.plugins_dir();
        for plugin in self.snapshot() {
            if plugin.on_command(engine, dir.as_deref(), player, trimmed) == Flow::Cancel {
                return Flow::Cancel;
            }
        }
        Flow::Continue
    }

    pub fn dispatch_console_command(&self, engine: &mut dyn EngineHost, command: &str) -> Flow {
        let trimmed = command.trim().trim_start_matches('/');
        if let Some(handled) = self.handle_builtin_command(engine, None, trimmed) {
            return handled;
        }
        if !self.has_plugins() {
            return Flow::Continue;
        }
        let dir = self.plugins_dir();
        for plugin in self.snapshot() {
            if plugin.on_console_command(engine, dir.as_deref(), trimmed) == Flow::Cancel {
                return Flow::Cancel;
            }
        }
        Flow::Continue
    }

    pub fn dispatch_use_item(
        &self,
        engine: &mut dyn EngineHost,
        item_id: &str,
        count: u32,
    ) -> Flow {
        if !self.has_plugins() {
            return Flow::Continue;
        }
        let dir = self.plugins_dir();
        for plugin in self.snapshot() {
            if plugin.on_use_item(engine, dir.as_deref(), item_id, count) == Flow::Cancel {
                return Flow::Cancel;
            }
        }
        Flow::Continue
    }

    pub fn dispatch_interact_entity(
        &self,
        engine: &mut dyn EngineHost,
        entity_id: i32,
        kind: &str,
        held_item: Option<&str>,
    ) -> Flow {
        if !self.has_plugins() {
            return Flow::Continue;
        }
        let dir = self.plugins_dir();
        for plugin in self.snapshot() {
            if plugin.on_interact_entity(engine, dir.as_deref(), entity_id, kind, held_item)
                == Flow::Cancel
            {
                return Flow::Cancel;
            }
        }
        Flow::Continue
    }

    pub fn dispatch_attack_entity(
        &self,
        engine: &mut dyn EngineHost,
        entity_id: i32,
        kind: &str,
        pos: [f64; 3],
    ) -> Flow {
        if !self.has_plugins() {
            return Flow::Continue;
        }
        let dir = self.plugins_dir();
        for plugin in self.snapshot() {
            if plugin.on_attack_entity(engine, dir.as_deref(), entity_id, kind, pos) == Flow::Cancel
            {
                return Flow::Cancel;
            }
        }
        Flow::Continue
    }

    fn handle_builtin_command(
        &self,
        engine: &mut dyn EngineHost,
        player: Option<&PlayerSnapshot>,
        command: &str,
    ) -> Option<Flow> {
        let mut parts = command.split_whitespace();
        let root = parts.next()?;
        if !root.eq_ignore_ascii_case("plugins") {
            return None;
        }

        let send = |engine: &mut dyn EngineHost, msg: TextMessage| {
            if let Some(p) = player {
                engine.tell(p.uuid, msg);
            } else {
                engine.log(LogLevel::Info, "plugins", &msg.content);
            }
        };

        match parts.next().map(|s| s.to_ascii_lowercase()).as_deref() {
            None | Some("list") => {
                let list = self.list();
                if list.is_empty() {
                    send(
                        engine,
                        TextMessage::colored("Plugins (0): none loaded.", COLOR_GRAY),
                    );
                } else {
                    let names: Vec<String> = list
                        .iter()
                        .map(|p| format!("{} v{}", p.id, p.version))
                        .collect();
                    send(
                        engine,
                        TextMessage::colored(
                            format!("Plugins ({}): {}", list.len(), names.join(", ")),
                            COLOR_GREEN,
                        ),
                    );
                }
                Some(Flow::Cancel)
            }
            Some("info") => {
                let Some(id) = parts.next() else {
                    send(
                        engine,
                        TextMessage::colored("Usage: /plugins info <id>", COLOR_RED),
                    );
                    return Some(Flow::Cancel);
                };
                match self.info(id) {
                    Some(info) => {
                        send(
                            engine,
                            TextMessage::colored(
                                format!("{} v{} [{}]", info.name, info.version, info.id),
                                COLOR_AQUA,
                            ),
                        );
                        if !info.description.is_empty() {
                            send(
                                engine,
                                TextMessage::colored(format!("  {}", info.description), COLOR_GRAY),
                            );
                        }
                        if !info.authors.is_empty() {
                            send(
                                engine,
                                TextMessage::colored(
                                    format!("  Authors: {}", info.authors),
                                    COLOR_GRAY,
                                ),
                            );
                        }
                        if !info.commands.is_empty() {
                            let cmds: Vec<&str> =
                                info.commands.iter().map(|c| c.usage.as_str()).collect();
                            send(
                                engine,
                                TextMessage::colored(
                                    format!("  Commands: /{}", cmds.join(", /")),
                                    COLOR_GRAY,
                                ),
                            );
                        }
                    }
                    None => {
                        send(
                            engine,
                            TextMessage::colored(format!("Unknown plugin `{id}`."), COLOR_RED),
                        );
                    }
                }
                Some(Flow::Cancel)
            }
            Some("reload") => {
                if let Some(p) = player {
                    if p.permission < 2 {
                        send(
                            engine,
                            TextMessage::colored(
                                "You need operator permissions (level 2) to reload plugins.",
                                COLOR_RED,
                            ),
                        );
                        return Some(Flow::Cancel);
                    }
                }
                let report = self.reload(engine);
                send(
                    engine,
                    TextMessage::colored(
                        format!(
                            "Reloaded plugins: {} loaded, {} error(s).",
                            report.loaded.len(),
                            report.errors.len()
                        ),
                        if report.errors.is_empty() {
                            COLOR_GOLD
                        } else {
                            COLOR_RED
                        },
                    ),
                );
                Some(Flow::Cancel)
            }
            _ => {
                send(
                    engine,
                    TextMessage::colored("Usage: /plugins [list | info <id> | reload]", COLOR_RED),
                );
                Some(Flow::Cancel)
            }
        }
    }
}
