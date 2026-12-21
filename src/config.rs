//! `config/solcarrot.conf` through the host's checked, mod-owned config service.
//!
//! Upstream keeps its settings in a NeoForge `ModConfigSpec`; the port reads a plain
//! `key = value` file (the format [`crate::runtime`] documents) from the game's own `config/`
//! folder, writing the defaults when it is absent. The file is read before the worlds
//! open and again after a server data reload (the reload listener in `lib.rs` requests
//! it), so an edited file applies without a restart.

use mod_api::{ConfigFileError, ConfigPath, Host};

use crate::runtime::{Config, format_config, parse_config};

/// The file's name in the game's `config/` folder, beside `options.txt`.
const CONFIG_FILE: &str = "solcarrot.conf";

/// The tooltip toggle's key. Upstream keeps it in its **client** config
/// (`SOLCarrotConfig.Client.isFoodTooltipEnabled`, default true); this port has
/// one server-side file, so the toggle lives beside the server rules there
/// (recorded deviation, like the plain-text config itself).
const FOOD_TOOLTIP_ENABLED_KEY: &str = "food_tooltip_enabled";

/// The settings this port understands: the runtime's server rules plus the
/// tooltip toggle.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    /// The server rules (`runtime::Config`).
    pub config: Config,
    /// Draw the mod's food tooltip lines (upstream's client toggle).
    pub food_tooltip_enabled: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            config: Config::default(),
            // Upstream's default (`SOLCarrotConfig.java:241-244`).
            food_tooltip_enabled: true,
        }
    }
}

impl Settings {
    /// Parse the file's text: the server rules through the runtime's parser,
    /// the toggle beside them.
    pub fn parse(text: &str) -> Self {
        Self {
            config: parse_config(text),
            food_tooltip_enabled: parse_food_tooltip_enabled(text),
        }
    }

    /// The file's full text: the toggle line first, then the runtime's server
    /// keys (so a written default file is complete and round-trips).
    pub fn format(&self) -> String {
        format!(
            "{FOOD_TOOLTIP_ENABLED_KEY} = {}\n{}",
            self.food_tooltip_enabled,
            format_config(&self.config)
        )
    }
}

/// The tooltip toggle read from the file's text. A missing key keeps the
/// upstream default `true`; a malformed value does too (the runtime's rule for
/// badly typed values).
pub fn parse_food_tooltip_enabled(text: &str) -> bool {
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != FOOD_TOOLTIP_ENABLED_KEY {
            continue;
        }
        if let Some(enabled) = parse_bool(value.trim()) {
            return enabled;
        }
    }
    true
}

/// The runtime's boolean spellings (`true|1|yes|on`, `false|0|no|off`,
/// case-insensitive); `None` for anything else.
fn parse_bool(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// Read `config/solcarrot.conf`, writing the upstream defaults when it is not there.
///
/// A read the service refuses is answered with the defaults, which is what upstream starts
/// with too; a failed default write only means the next start reads the defaults again.
pub fn load(host: &dyn Host) -> Settings {
    let Ok(path) = ConfigPath::new(CONFIG_FILE) else {
        return Settings::default();
    };
    let files = host.config_files();
    match files.read(&path) {
        Ok(bytes) => Settings::parse(&String::from_utf8_lossy(&bytes)),
        Err(ConfigFileError::NotFound) => {
            let settings = Settings::default();
            let _ = files.write(&path, settings.format().as_bytes());
            settings
        }
        Err(_) => Settings::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tooltip_toggle_defaults_on_and_reads_the_key() {
        // Upstream default true (`SOLCarrotConfig.Client.isFoodTooltipEnabled`).
        assert!(parse_food_tooltip_enabled(""));
        assert!(parse_food_tooltip_enabled("blacklist = minecraft:apple\n"));
        assert!(!parse_food_tooltip_enabled(
            "food_tooltip_enabled = false\n"
        ));
        assert!(parse_food_tooltip_enabled("food_tooltip_enabled = true\n"));
        // The runtime's boolean spellings.
        assert!(!parse_food_tooltip_enabled("food_tooltip_enabled = no\n"));
        // A malformed value keeps the default.
        assert!(parse_food_tooltip_enabled("food_tooltip_enabled = maybe\n"));
    }

    #[test]
    fn settings_keep_the_toggle_and_the_runtime_config() {
        let settings = Settings {
            config: Config {
                minimum_food_value: 4,
                ..Config::default()
            },
            food_tooltip_enabled: false,
        };
        let text = settings.format();
        assert!(text.contains("food_tooltip_enabled = false"), "{text}");
        assert!(text.contains("minimum_food_value = 4"), "{text}");
        assert_eq!(Settings::parse(&text), settings);
    }
}
