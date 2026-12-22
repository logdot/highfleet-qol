//! User-facing settings for HighFleet QOL.
//!
//! The mod reads these settings from `Modloader/config/qol/`, split into
//! `toggles.json`, `aircraft.json`, `shops.json` and `misc.json`.
//! Missing files are created using [`Config::default`].
//! Most users can change the generated JSON files directly without needing to work with Rust code.

use std::{collections::HashMap, error::Error, path::Path};

use highfleet::general::EscadraString;
use serde::{de::DeserializeOwned, de::Deserializer, Deserialize, Serialize};

mod elevation_rules;
mod loadout;
mod part_menus;
mod plane;
mod refuel;
mod speed;

pub use elevation_rules::ElevationRules;
pub use loadout::{ConfigItemMunition, ConfigLoadout};
pub use part_menus::{PartMenuConfig, PartMenuResource};
pub use plane::{ConfigPlane, DEFAULT_PLANE_HEALTH};
pub use refuel::RefuelConfig;
pub use speed::{SpeedConfig, SpeedCurve, SpeedPreset};

use crate::plane as plane_runtime;

const TOGGLES_FILE: &str = "toggles.json";
const AIRCRAFT_FILE: &str = "aircraft.json";
const SHOPS_FILE: &str = "shops.json";
const MISC_FILE: &str = "misc.json";

/// All settings, grouped by their configuration files in `Modloader/config/qol/`.
#[derive(Debug, Default)]
pub struct Config {
    /// Settings from `toggles.json`.
    pub toggles: TogglesConfig,
    /// Settings from `aircraft.json`.
    pub aircraft: AircraftConfig,
    /// Settings from `shops.json`.
    pub shops: ShopsConfig,
    /// Settings from `misc.json`.
    pub misc: MiscConfig,
}

/// Top-level gameplay switches and zoom settings from `toggles.json`.
///
/// Boolean settings are enabled with `true` and disabled with `false`.
/// The default values provide the standard QOL experience while leaving more disruptive gameplay changes turned off.
#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct TogglesConfig {
    /// Stops mod-added combat interface elements from moving with screen shake.
    ///
    /// Disabled by default.
    pub enable_anti_wobble: bool,
    /// Allows guns to fire through parts of the ship carrying them.
    ///
    /// Disabled by default so the normal gun-blocking rules remain active.
    pub enable_unblocked_guns: bool,
    /// Greatly reduces combat screen shake from gunfire, thrusters, and similar effects.
    ///
    /// Disabled by default.
    pub enable_reduced_shake: bool,
    /// Prevents a crash in version 1.163 when a missile fuze loses its linked target.
    ///
    /// Enabled by default. Version 1.151 does not require this fix.
    pub enable_flare_crash_fix: bool,
    /// Scales the engines' anti-tilt torque by the frame time, so it behaves the same at any frame rate.
    /// This does not change anything at the vanilla 50 fps.
    ///
    /// Enabled by default.
    /// Turn it off if another mod already applies the same frame-time factor to that torque.
    pub enable_antitilt_fps_fix: bool,
    /// Scales the G-force blackout build-up by the frame time, so a blackout fills at the same speed at any frame rate.
    /// This does not change anything at the vanilla 50 fps.
    ///
    /// Enabled by default.
    pub enable_blackout_fps_fix: bool,
    /// Turns the G-force blackout off, so the screen never darkens from manoeuvring and its breathing sounds stay silent.
    ///
    /// Enabled by default, which is the game's own effect.
    pub enable_g_force_blackout: bool,
    /// Restore the native intro, skippable with a fresh key press or click.
    /// Steam 1.163 only; disabled by default.
    pub enable_intro: bool,
    /// Show gun pre-fire warning lines for both sides.
    /// Enabled by default; Steam 1.163 only.
    pub enemy_laser_warning: bool,
    /// Play the enemy pre-fire sound warning.
    /// Enabled by default; Steam 1.163 only.
    pub enemy_sound_warning: bool,
    /// Draws the yellow-green defence arcs around ships in combat.
    ///
    /// Each arc covers the directions a loaded weapon protects; on 1.163 it also grows thicker with the rounds left for them, so a Palash (KAZ) band shrinks as it spends charges.
    /// Set it to `false` to remove the arcs; every other combat marker stays.
    /// Enabled by default.
    pub show_kaz_overlay: bool,
    /// Queues multi-point waypoints for the selected player ship escadra on the strategic map
    /// with `Ctrl+RMB`, mirroring aircraft-group loops and paths.
    /// Works on Steam 1.163 and Steam 1.151.
    ///
    /// Disabled by default.
    /// Remove the standalone `hf_fleet_waypoints` DLL before enabling this.
    pub enable_fleet_waypoints: bool,
    /// Stops armor-piercing projectiles from being forced to a shorter lifetime.
    ///
    /// Disabled by default.
    pub enable_unblocked_ttl: bool,
    /// Enables configurable zoom levels during combat.
    ///
    /// Enabled by default.
    pub enable_arcade_zoom: bool,
    /// Highest zoom level the player can select.
    ///
    /// This level must have a matching entry in [`TogglesConfig::zoom_levels`]. The default is `5`.
    pub max_zoom_level: u8,
    /// Lowest zoom level the player can select and the level used when combat begins.
    ///
    /// The default is `3`.
    pub min_zoom_level: u8,
    /// Zoom value for each level, starting with level `0`.
    ///
    /// The list must contain every level from `0` through [`TogglesConfig::max_zoom_level`].
    pub zoom_levels: Vec<f32>,
}

impl Default for TogglesConfig {
    fn default() -> Self {
        Self {
            enable_anti_wobble: false,
            enable_unblocked_guns: false,
            enable_reduced_shake: false,
            enable_flare_crash_fix: true,
            enable_antitilt_fps_fix: true,
            enable_blackout_fps_fix: true,
            enable_g_force_blackout: true,
            enable_intro: false,
            enemy_laser_warning: true,
            enemy_sound_warning: true,
            show_kaz_overlay: true,
            enable_fleet_waypoints: false,
            enable_unblocked_ttl: false,
            enable_arcade_zoom: true,
            max_zoom_level: 5,
            min_zoom_level: 3,
            zoom_levels: vec![14.0, 7.0, 1.0, 0.7, 0.5, 0.3],
        }
    }
}

/// Aircraft settings from `aircraft.json`.
#[derive(Debug, Serialize, Deserialize)]
pub struct AircraftConfig {
    /// Settings and loadouts for each aircraft type.
    ///
    /// Each key is an aircraft's internal name.
    /// The default configuration copies the aircraft and loadout names from the game.
    /// The standard `30.0` health is automatically assigned.
    #[serde(default)]
    pub planes: HashMap<EscadraString, ConfigPlane>,
}

impl Default for AircraftConfig {
    fn default() -> Self {
        Self {
            planes: plane_runtime::get_planes(),
        }
    }
}

/// City shop settings from `shops.json`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct ShopsConfig {
    /// Adds the entries in [`ShopsConfig::shop_parts`] to city shops.
    ///
    /// Disabled by default.
    pub enable_shop_parts: bool,
    /// Additional parts that can appear in city shops, grouped by internal part name.
    ///
    /// A part can have one rule or several rules.
    /// Multiple rules are useful when it should have different chances or quantities in different city types.
    #[serde(deserialize_with = "deserialize_shop_parts")]
    pub shop_parts: HashMap<String, Vec<ShopPart>>,
    /// Part menus to add to city shops and the player inventory.
    ///
    /// Each entry is a bar (an `m_oid` with stats) plus the parts it offers.
    /// A vanilla resource bar oid (`ITEM_HULL`, `ITEM_ARMOR`, `ITEM_FUEL`, `ITEM_AMMO` or `ITEM_LEG`) extends that existing bar, adding the configured parts to its flyout.
    /// Every other bar oid becomes a new part menu with its own stock.
    /// Steam 1.163 only.
    pub part_menus: Vec<PartMenuConfig>,
}

impl Default for ShopsConfig {
    fn default() -> Self {
        Self {
            enable_shop_parts: false,
            shop_parts: HashMap::new(),
            part_menus: Vec::new(),
        }
    }
}

/// Gameplay tuning sections from `misc.json`.
#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct MiscConfig {
    /// Multiplies the money received when selling ship parts.
    ///
    /// `1.0` gives the normal amount, `2.0` doubles it, and `0.5` halves it.
    pub sell_multiplier: f32,
    /// Changes how fast fleets refuel at stations. Only has an effect on Steam 1.163.
    ///
    /// Uses the game's own rate by default.
    pub refuel: RefuelConfig,
    /// Changes the map cruise-speed formula. Only has an effect on Steam 1.163.
    ///
    /// Uses the game's own curve by default.
    pub speed: SpeedConfig,
    /// Chooses the firing-arc rules on Steam 1.163.
    /// `classic` restores the 1.151 rules.
    /// These cover free-standing parts, engines and the KAZ intercept cone.
    /// `modern` uses the 1.163 rules, which make those checks stricter.
    /// `vanilla` uses the game's own rules and is the default.
    pub elevation_rules: ElevationRules,
}

impl Default for MiscConfig {
    fn default() -> Self {
        Self {
            sell_multiplier: 1.0,
            refuel: RefuelConfig::default(),
            speed: SpeedConfig::default(),
            elevation_rules: ElevationRules::default(),
        }
    }
}

/// Controls how often and in what quantity one part can appear in city shops.
///
/// The same rule shape is used by the `rules` of a [`PartMenuConfig`], so every field can be omitted.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ShopPart {
    /// Chance that the part will be added when a shop is generated.
    ///
    /// Use a value from `0.0` (never) to `1.0` (always). For example, `0.25` is a 25% chance.
    /// The default is `1.0`.
    pub probability: f32,
    /// Smallest number of copies that can be added when the chance succeeds.
    ///
    /// The default is `1`.
    pub min_parts: u32,
    /// Largest number of copies that can be added when the chance succeeds.
    ///
    /// The default is `1`.
    pub max_parts: u32,
    /// City type numbers where this rule is allowed to apply.
    ///
    /// Valid city types are `1` through `7`.
    /// Leave the list empty or omit it to allow the part to appear in every city type.
    ///
    /// City types:
    ///
    /// - 1 UR
    /// - 2 Repair city
    /// - 3 Merchant city
    /// - 4 Fuel city
    /// - 5 Intel city
    /// - 6 Mercenary city
    /// - 7 Fleet HQ (save city)
    pub city_types: Vec<u32>,
}

impl Default for ShopPart {
    fn default() -> Self {
        Self {
            probability: 1.0,
            min_parts: 1,
            max_parts: 1,
            city_types: Vec::new(),
        }
    }
}

/// Accepts either a single item or an array of items.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum OneOrMany<T> {
    Many(Vec<T>),
    One(T),
}

impl<T> OneOrMany<T> {
    fn into_vec(self) -> Vec<T> {
        match self {
            Self::One(value) => vec![value],
            Self::Many(values) => values,
        }
    }
}

/// Custom deserializer for `shop_parts`.
/// It accepts each value as either a single `ShopPart` object or an array of `ShopPart` objects.
/// This allows both formats to coexist in the same config file.
fn deserialize_shop_parts<'de, D>(
    deserializer: D,
) -> Result<HashMap<String, Vec<ShopPart>>, D::Error>
where
    D: Deserializer<'de>,
{
    let raw: HashMap<String, OneOrMany<ShopPart>> = HashMap::deserialize(deserializer)?;
    Ok(raw.into_iter().map(|(k, v)| (k, v.into_vec())).collect())
}

/// Returns the `shop_parts` entries that should be injected into city shops.
///
/// The list is ignored while `enable_shop_parts` is off, so leftover entries cannot silently re-enable the feature.
#[must_use]
pub fn shop_parts_to_inject(
    enable: bool,
    parts: &HashMap<String, Vec<ShopPart>>,
) -> HashMap<String, Vec<ShopPart>> {
    if enable {
        parts.clone()
    } else {
        HashMap::new()
    }
}

/// Writes one configuration section as pretty JSON.
fn write_section<T: Serialize>(dir: &Path, file: &str, value: &T) -> Result<(), Box<dyn Error>> {
    let path = dir.join(file);
    let config_str = serde_json::to_string_pretty(value)?;

    std::fs::write(&path, config_str)?;

    Ok(())
}

/// Reads one configuration section, creating its file from defaults when missing.
///
/// A file that exists but does not parse logs the error and falls back to that section's defaults.
fn load_section<T>(dir: &Path, file: &str) -> Result<T, Box<dyn Error>>
where
    T: Serialize + DeserializeOwned + Default,
{
    let path = dir.join(file);
    if !path.exists() {
        let value = T::default();
        write_section(dir, file, &value)?;
        log::info!("Created default config {}", path.display());
        return Ok(value);
    }

    let config_str = std::fs::read_to_string(&path)?;
    match serde_json::from_str(&config_str) {
        Ok(value) => Ok(value),
        Err(error) => {
            log::error!(
                "Failed to load {}: {error}; using defaults for this file",
                path.display()
            );
            Ok(T::default())
        }
    }
}

/// Checks whether any of the split config files already exists in `dir`.
fn any_section_exists(dir: &Path) -> bool {
    [TOGGLES_FILE, AIRCRAFT_FILE, SHOPS_FILE, MISC_FILE]
        .iter()
        .any(|file| dir.join(file).exists())
}

/// Flat layout of the old single `qol.json` file, used to split it on first launch.
#[derive(Deserialize)]
struct LegacyConfig {
    #[serde(flatten)]
    toggles: TogglesConfig,
    #[serde(flatten)]
    aircraft: AircraftConfig,
    #[serde(flatten)]
    shops: ShopsConfig,
    #[serde(flatten)]
    misc: MiscConfig,
}

/// Reads the old `qol.json` next to `dir` and splits it into the four section structs.
fn load_legacy(path: &Path) -> Result<Config, Box<dyn Error>> {
    let config_str = std::fs::read_to_string(path)?;
    let legacy: LegacyConfig = serde_json::from_str(&config_str)?;

    Ok(Config {
        toggles: legacy.toggles,
        aircraft: legacy.aircraft,
        shops: legacy.shops,
        misc: legacy.misc,
    })
}

impl Config {
    /// Loads QOL settings from the JSON files in `dir`.
    ///
    /// Missing section files are created with default values.
    /// When no section files exist yet and the old `qol.json` sits next to `dir`, its contents are split into the new files.
    ///
    /// # Errors
    ///
    /// Returns an error if a file cannot be read or written.
    pub fn load(dir: impl AsRef<Path>) -> Result<Self, Box<dyn Error>> {
        let dir = dir.as_ref();
        let legacy_path = dir.with_extension("json");
        if !any_section_exists(dir) && legacy_path.is_file() {
            match load_legacy(&legacy_path) {
                Ok(config) => {
                    config.save(dir)?;
                    log::info!(
                        "Split {} into the config files in {}",
                        legacy_path.display(),
                        dir.display()
                    );
                    return Ok(config);
                }
                Err(error) => {
                    log::error!("Failed to split {}: {error}", legacy_path.display());
                }
            }
        }

        std::fs::create_dir_all(dir)?;

        Ok(Self {
            toggles: load_section(dir, TOGGLES_FILE)?,
            aircraft: load_section(dir, AIRCRAFT_FILE)?,
            shops: load_section(dir, SHOPS_FILE)?,
            misc: load_section(dir, MISC_FILE)?,
        })
    }

    /// Saves each section as a neatly formatted JSON file in `dir`.
    ///
    /// Missing parent folders are created automatically.
    ///
    /// # Errors
    ///
    /// Returns an error if a section cannot be converted to JSON, a folder cannot
    /// be created, or a file cannot be written.
    pub fn save(&self, dir: impl AsRef<Path>) -> Result<(), Box<dyn Error>> {
        let dir = dir.as_ref();
        std::fs::create_dir_all(dir)?;

        write_section(dir, TOGGLES_FILE, &self.toggles)?;
        write_section(dir, AIRCRAFT_FILE, &self.aircraft)?;
        write_section(dir, SHOPS_FILE, &self.shops)?;
        write_section(dir, MISC_FILE, &self.misc)?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A `qol.json` written before the `refuel` and `speed` sections existed.
    const OLD_CONFIG: &str = r#"{
        "enable_anti_wobble": false,
        "enable_unblocked_guns": false,
        "enable_reduced_shake": true,
        "enable_arcade_zoom": true,
        "max_zoom_level": 5,
        "min_zoom_level": 3,
        "zoom_levels": [14.0, 7.0, 1.0, 0.7, 0.5, 0.3],
        "planes": {},
        "enable_shop_parts": false
    }"#;

    static NEXT_DIR: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let id = NEXT_DIR.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "highfleet-qol-config-{name}-{}-{id}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Builds a config whose aircraft section does not read game memory.
    fn test_config() -> Config {
        Config {
            toggles: TogglesConfig::default(),
            aircraft: AircraftConfig {
                planes: HashMap::new(),
            },
            shops: ShopsConfig::default(),
            misc: MiscConfig::default(),
        }
    }

    #[test]
    fn config_without_refuel_and_speed_sections_still_loads() {
        let misc: MiscConfig = serde_json::from_str("{}").unwrap();

        assert_eq!(misc.refuel.player_rate_multiplier, 1.0);
        assert_eq!(misc.speed.preset, SpeedPreset::Vanilla);
    }

    #[test]
    fn missing_toggle_fields_keep_their_defaults() {
        let toggles: TogglesConfig = serde_json::from_str(OLD_CONFIG).unwrap();

        assert!(toggles.enable_reduced_shake);
        assert!(toggles.enable_blackout_fps_fix);
        assert!(toggles.enable_antitilt_fps_fix);
        assert!(toggles.enable_flare_crash_fix);
        assert!(toggles.enable_arcade_zoom);
        assert!(!toggles.enable_fleet_waypoints);
        assert_eq!(toggles.max_zoom_level, 5);
        assert_eq!(toggles.min_zoom_level, 3);
        assert_eq!(toggles.zoom_levels, [14.0, 7.0, 1.0, 0.7, 0.5, 0.3]);
    }

    #[test]
    fn the_fleet_waypoints_toggle_is_read_from_toggles_json() {
        let toggles: TogglesConfig =
            serde_json::from_str(r#"{ "enable_fleet_waypoints": true }"#).unwrap();

        assert!(toggles.enable_fleet_waypoints);
    }

    #[test]
    fn refuel_and_speed_sections_are_read() {
        let misc: MiscConfig = serde_json::from_str(
            r#"{
                "refuel": {"player_rate_multiplier": 4.0},
                "speed": {"preset": "custom", "exponent": 0.75}
            }"#,
        )
        .unwrap();

        assert_eq!(misc.refuel.player_rate_multiplier, 4.0);
        assert_eq!(misc.refuel.ai_rate_multiplier, 1.0);
        assert_eq!(misc.speed.preset, SpeedPreset::Custom);
        assert_eq!(misc.speed.exponent, 0.75);
    }

    #[test]
    fn the_part_menus_section_is_read_into_the_shops_config() {
        let shops: ShopsConfig = serde_json::from_str(
            r#"{ "part_menus": [{ "bar": "ITEM_PAPERS", "parts": ["MDL_QUARTERS_01"] }] }"#,
        )
        .unwrap();

        assert_eq!(shops.part_menus.len(), 1);
        assert_eq!(shops.part_menus[0].bar, "ITEM_PAPERS");
        assert_eq!(shops.part_menus[0].parts, ["MDL_QUARTERS_01"]);
    }

    #[test]
    fn a_shop_part_rule_can_omit_every_field() {
        let rule: ShopPart = serde_json::from_str("{}").unwrap();

        assert_eq!(rule.probability, 1.0);
        assert_eq!(rule.min_parts, 1);
        assert_eq!(rule.max_parts, 1);
        assert!(rule.city_types.is_empty());
    }

    #[test]
    fn disabled_shop_parts_are_not_injected_even_when_listed() {
        let mut parts = HashMap::new();
        parts.insert("MDL_QUARTERS_01".to_string(), vec![ShopPart::default()]);

        assert!(shop_parts_to_inject(false, &parts).is_empty());
        assert_eq!(shop_parts_to_inject(true, &parts).len(), 1);
    }

    #[test]
    fn loading_creates_the_four_default_files() {
        let temp = TempDir::new("defaults");
        let dir = temp.0.join("qol");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(AIRCRAFT_FILE), r#"{"planes": {}}"#).unwrap();

        let config = Config::load(&dir).unwrap();

        assert!(!config.toggles.enable_anti_wobble);
        assert!(config.aircraft.planes.is_empty());
        assert!(!config.shops.enable_shop_parts);
        assert_eq!(config.misc.sell_multiplier, 1.0);
        for file in [TOGGLES_FILE, AIRCRAFT_FILE, SHOPS_FILE, MISC_FILE] {
            assert!(dir.join(file).is_file(), "{file} should be created");
        }
    }

    #[test]
    fn saved_sections_load_back() {
        let temp = TempDir::new("roundtrip");
        let dir = temp.0.join("qol");
        let mut config = test_config();
        config.toggles.enable_reduced_shake = true;
        config.shops.enable_shop_parts = true;
        config.misc.sell_multiplier = 1.5;
        config.misc.speed.preset = SpeedPreset::Custom;
        config.misc.speed.exponent = 0.75;

        config.save(&dir).unwrap();
        let loaded = Config::load(&dir).unwrap();

        assert!(loaded.toggles.enable_reduced_shake);
        assert!(loaded.shops.enable_shop_parts);
        assert_eq!(loaded.misc.sell_multiplier, 1.5);
        assert_eq!(loaded.misc.speed.preset, SpeedPreset::Custom);
        assert_eq!(loaded.misc.speed.exponent, 0.75);
        assert!(loaded.aircraft.planes.is_empty());
    }

    #[test]
    fn an_invalid_section_falls_back_to_its_defaults_without_touching_other_files() {
        let temp = TempDir::new("invalid");
        let dir = temp.0.join("qol");
        let mut config = test_config();
        config.toggles.enable_reduced_shake = true;
        config.save(&dir).unwrap();
        std::fs::write(dir.join(SHOPS_FILE), "{ not json").unwrap();

        let loaded = Config::load(&dir).unwrap();

        assert!(loaded.toggles.enable_reduced_shake);
        assert!(!loaded.shops.enable_shop_parts);
        assert_eq!(
            std::fs::read_to_string(dir.join(SHOPS_FILE)).unwrap(),
            "{ not json",
            "the broken file is left for the user to fix"
        );
    }

    #[test]
    fn the_old_single_file_is_split_on_first_load() {
        let temp = TempDir::new("legacy");
        let dir = temp.0.join("qol");
        let legacy_path = temp.0.join("qol.json");
        let legacy_json = OLD_CONFIG.replacen(
            "\"planes\"",
            r#""refuel": {"player_rate_multiplier": 4.0},
        "speed": {"preset": "custom", "exponent": 0.75},
        "elevation_rules": "classic",
        "part_menus": [{ "bar": "ITEM_PAPERS", "parts": ["MDL_QUARTERS_01"] }],
        "planes""#,
            1,
        );
        std::fs::write(&legacy_path, legacy_json).unwrap();

        let loaded = Config::load(&dir).unwrap();

        assert!(loaded.toggles.enable_reduced_shake);
        assert!(loaded.toggles.enable_blackout_fps_fix);
        assert_eq!(loaded.misc.refuel.player_rate_multiplier, 4.0);
        assert_eq!(loaded.misc.speed.preset, SpeedPreset::Custom);
        assert_eq!(loaded.misc.elevation_rules, ElevationRules::Classic);
        assert_eq!(loaded.shops.part_menus.len(), 1);
        assert_eq!(loaded.shops.part_menus[0].bar, "ITEM_PAPERS");
        for file in [TOGGLES_FILE, AIRCRAFT_FILE, SHOPS_FILE, MISC_FILE] {
            assert!(dir.join(file).is_file(), "{file} should be created");
        }
        assert!(legacy_path.is_file(), "the old file is left in place");
    }
}
