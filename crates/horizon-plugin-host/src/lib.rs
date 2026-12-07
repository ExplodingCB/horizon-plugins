//! Dynamic plugin loader and runtime host for Horizon Minecraft servers.
//!
//! Embed [`PluginManager`] into your Horizon engine binary (implementing [`EngineHost`]
//! on Horizon's `Host`), drop compiled `.so` / `.dylib` / `.dll` plugins into
//! `server/plugins/`, and forward server hooks to `PluginManager::dispatch_*`.

pub mod engine;
pub mod loader;
pub mod manager;
pub mod mock;

pub use engine::{CommandRegistration, EngineHost, Flow, LogLevel, PlayerSnapshot, TextMessage};
pub use loader::{LoadError, LoadedPlugin, PluginInfo, PLUGIN_EXTENSION};
pub use manager::{LoadReport, PluginManager};
pub use mock::{MockEngineHost, RecordedParticles, RecordedSound};
