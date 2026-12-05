//! /etc/jonsbo-d34-rs.conf: the same key=value lines as the Windows settings.ini, reloaded when it changes.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const DEFAULT_PATH: &str = "/etc/jonsbo-d34-rs.conf";

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// Sensor key per metric (CpuTemp, GpuTemp, CpuUsage, CpuFreq); empty = automatic.
    pub sensors: [String; 4],
    pub fahrenheit: bool,
    pub screen_on: bool,
    /// How often the sensors are read; the screen itself gets a packet every 250 ms whatever this is.
    pub refresh_ms: u64,
}

impl Default for Config {
    fn default() -> Config {
        Config { sensors: Default::default(), fahrenheit: false, screen_on: true, refresh_ms: 1000 }
    }
}

impl Config {
    pub fn parse(text: &str) -> Config {
        let mut c = Config::default();
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else { continue };
            let (key, value) = (key.trim(), value.trim());
            let flag = matches!(value, "1" | "yes" | "true" | "on");
            match key {
                "CpuTemp" => c.sensors[0] = value.into(),
                "GpuTemp" => c.sensors[1] = value.into(),
                "CpuUsage" => c.sensors[2] = value.into(),
                "CpuFreq" => c.sensors[3] = value.into(),
                "Fahrenheit" => c.fahrenheit = flag,
                "ScreenOn" => c.screen_on = flag || value.is_empty(),
                "RefreshMs" => c.refresh_ms = value.parse().unwrap_or(1000).clamp(250, 10_000),
                _ => {}
            }
        }
        c
    }
}

/// The config file, re-read whenever its modification time changes. A missing file means the defaults.
pub struct Watched {
    path: PathBuf,
    stamp: Option<SystemTime>,
    pub config: Config,
}

impl Watched {
    pub fn new(path: &Path) -> Watched {
        let mut w = Watched { path: path.to_path_buf(), stamp: None, config: Config::default() };
        w.reload();
        w
    }

    /// True when the file changed and was re-read.
    pub fn refresh(&mut self) -> bool {
        let stamp = std::fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        if stamp == self.stamp {
            return false;
        }
        self.reload();
        true
    }

    fn reload(&mut self) {
        self.stamp = std::fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        self.config = match std::fs::read_to_string(&self.path) {
            Ok(text) => Config::parse(&text),
            Err(_) => Config::default(),
        };
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_keys_and_defaults() {
        let c = Config::parse("# comment\nCpuTemp = cpu:ccd1\nFahrenheit=1\nScreenOn=0\nRefreshMs=50\nUnknown=x\n");
        assert_eq!(c.sensors[0], "cpu:ccd1");
        assert!(c.fahrenheit && !c.screen_on);
        assert_eq!(c.refresh_ms, 250);
        assert_eq!(Config::parse(""), Config::default());
    }
}
