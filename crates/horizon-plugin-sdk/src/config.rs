//! Lightweight live-reloading key-value config file helper for plugins.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Simple `key = value` configuration file with automatic default creation
/// and modification-time based live reload.
#[derive(Debug, Clone)]
pub struct Config {
    path: PathBuf,
    defaults: Vec<(String, String, Option<String>)>,
    values: BTreeMap<String, String>,
    last_modified: Option<SystemTime>,
}

impl Config {
    /// Creates a new config handle bound to `path`. Call [`Self::default_entry`]
    /// to declare defaults, then [`Self::load_or_create`].
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            defaults: Vec::new(),
            values: BTreeMap::new(),
            last_modified: None,
        }
    }

    /// Declares a default key-value entry with an optional comment line.
    pub fn default_entry(
        mut self,
        key: impl Into<String>,
        value: impl Into<String>,
        comment: Option<&str>,
    ) -> Self {
        let k = key.into();
        let v = value.into();
        self.values.insert(k.clone(), v.clone());
        self.defaults.push((k, v, comment.map(str::to_owned)));
        self
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Loads the config from disk, writing a commented default file if missing.
    pub fn load_or_create(&mut self) -> std::io::Result<()> {
        if !self.path.exists() {
            if let Some(parent) = self.path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out = String::new();
            for (key, value, comment) in &self.defaults {
                if let Some(c) = comment {
                    out.push_str("# ");
                    out.push_str(c);
                    out.push('\n');
                }
                out.push_str(key);
                out.push_str(" = ");
                out.push_str(value);
                out.push('\n');
            }
            fs::write(&self.path, out)?;
        }
        self.reload()
    }

    /// Reloads the file unconditionally.
    pub fn reload(&mut self) -> std::io::Result<()> {
        let meta = fs::metadata(&self.path)?;
        self.last_modified = meta.modified().ok();
        let text = fs::read_to_string(&self.path)?;
        // Reset to defaults first so deleted keys fall back cleanly.
        self.values.clear();
        for (k, v, _) in &self.defaults {
            self.values.insert(k.clone(), v.clone());
        }
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let key = k.trim();
                let val = v.trim();
                if !key.is_empty() {
                    self.values.insert(key.to_owned(), val.to_owned());
                }
            }
        }
        Ok(())
    }

    /// Reloads the file only if its modification timestamp changed on disk.
    /// Returns `true` if a reload occurred.
    pub fn reload_if_changed(&mut self) -> bool {
        let Ok(meta) = fs::metadata(&self.path) else {
            return false;
        };
        let mtime = meta.modified().ok();
        if mtime.is_some() && mtime != self.last_modified {
            return self.reload().is_ok();
        }
        false
    }

    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    pub fn get_u64(&self, key: &str, fallback: u64) -> u64 {
        self.get_str(key)
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(fallback)
    }

    pub fn get_f64(&self, key: &str, fallback: f64) -> f64 {
        self.get_str(key)
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(fallback)
    }

    pub fn get_bool(&self, key: &str, fallback: bool) -> bool {
        match self.get_str(key).map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("true" | "1" | "yes" | "on") => true,
            Some("false" | "0" | "no" | "off") => false,
            _ => fallback,
        }
    }

    /// Parses a comma- or pipe-separated list of non-empty trimmed entries.
    pub fn get_list(&self, key: &str, sep: char) -> Vec<String> {
        self.get_str(key)
            .map(|s| {
                s.split(sep)
                    .map(str::trim)
                    .filter(|part| !part.is_empty())
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_parses_and_reloads_config() {
        let dir =
            std::env::temp_dir().join(format!("horizon-plugin-sdk-cfg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let path = dir.join("test.cfg");

        let mut cfg = Config::new(&path)
            .default_entry("interval_seconds", "60", Some("Seconds between messages"))
            .default_entry("enabled", "true", None)
            .default_entry("messages", "Hello | World", None);

        cfg.load_or_create().unwrap();
        assert_eq!(cfg.get_u64("interval_seconds", 0), 60);
        assert!(cfg.get_bool("enabled", false));
        assert_eq!(cfg.get_list("messages", '|'), vec!["Hello", "World"]);

        fs::write(&path, "interval_seconds = 15\nenabled = false\n").unwrap();
        cfg.reload().unwrap();
        assert_eq!(cfg.get_u64("interval_seconds", 0), 15);
        assert!(!cfg.get_bool("enabled", true));
        // Unspecified keys fall back to default.
        assert_eq!(cfg.get_list("messages", '|'), vec!["Hello", "World"]);

        let _ = fs::remove_dir_all(&dir);
    }
}
