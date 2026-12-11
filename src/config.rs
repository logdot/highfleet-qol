//! User-facing settings for HighFleet QOL.
//!
//! The mod normally reads these settings from `Modloader/config/qol.json`.
//! If that file does not exist, QOL creates one using [`Config::default`].
//! Most users can change the generated JSON file directly without needing to work with Rust code.

use std::{collections::HashMap, error::Error};

use highfleet::general::EscadraString;
use serde::{de::Deserializer, Deserialize, Serialize};

mod elevation_rules;
mod loadout;
mod part_menus;
mod plane;
mod refuel;
mod speed;
mod standstill;

pub use elevation_rules::ElevationRules;
pub use loadout::{ConfigItemMunition, ConfigLoadout};
pub use part_menus::{PartMenuConfig, PartMenuPart, PartMenuResource};
pub use plane::{ConfigPlane, DEFAULT_PLANE_HEALTH};
pub use refuel::RefuelConfig;
pub use speed::{SpeedConfig, SpeedCurve, SpeedPreset};
pub(crate) use standstill::parse_standstill_key;
pub use standstill::StandstillConfig;
pub(crate) use standstill::StandstillSettings;

use crate::plane as plane_runtime;

/// All settings available in `qol.json`.
///
/// Boolean settings are enabled with `true` and disabled with `false`.
/// The default values provide the standard QOL experience while leaving more disruptive gameplay changes turned off.
#[derive(Debug, Serialize, Deserialize)]
pub struct Config {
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
    #[serde(default = "default_enabled")]
    pub enable_flare_crash_fix: bool,
    /// Scales the engines' anti-tilt torque by the frame time, so it behaves the same at any frame rate.
    /// This does not change anything at the vanilla 50 fps.
    ///
    /// Enabled by default.
    /// Turn it off if another mod already applies the same frame-time factor to that torque.
    #[serde(default = "default_enabled")]
    pub enable_antitilt_fps_fix: bool,
    /// Scales the G-force blackout build-up by the frame time, so a blackout fills at the same speed at any frame rate.
    /// This does not change anything at the vanilla 50 fps.
    ///
    /// Enabled by default.
    #[serde(default = "default_enabled")]
    pub enable_blackout_fps_fix: bool,
    /// Turns the G-force blackout off, so the screen never darkens from manoeuvring and its breathing sounds stay silent.
    ///
    /// Enabled by default, which is the game's own effect.
    #[serde(default = "default_enabled")]
    pub enable_g_force_blackout: bool,
    /// Restore the native intro, skippable with a fresh key press or click.
    /// Steam 1.163 only; disabled by default.
    #[serde(default)]
    pub enable_intro: bool,
    /// Show gun pre-fire warning lines for both sides.
    /// Enabled by default; Steam 1.163 only.
    #[serde(default = "default_enabled")]
    pub enemy_laser_warning: bool,
    /// Play the enemy pre-fire sound warning.
    /// Enabled by default; Steam 1.163 only.
    #[serde(default = "default_enabled")]
    pub enemy_sound_warning: bool,
    /// Draws the yellow-green defence arcs around ships in combat.
    ///
    /// Each arc covers the directions a loaded weapon protects; on 1.163 it also grows thicker with the rounds left for them, so a Palash (KAZ) band shrinks as it spends charges.
    /// Set it to `false` to remove the arcs; every other combat marker stays.
    /// Enabled by default.
    #[serde(default = "default_enabled")]
    pub show_kaz_overlay: bool,
    /// Stops armor-piercing projectiles from being forced to a shorter lifetime.
    ///
    /// Disabled by default.
    #[serde(default)]
    pub enable_unblocked_ttl: bool,
    /// Enables configurable zoom levels during combat.
    ///
    /// Enabled by default.
    pub enable_arcade_zoom: bool,
    /// Highest zoom level the player can select.
    ///
    /// This level must have a matching entry in [`Config::zoom_levels`]. The default is `5`.
    pub max_zoom_level: u8,
    /// Lowest zoom level the player can select and the level used when combat begins.
    ///
    /// The default is `3`.
    pub min_zoom_level: u8,
    /// Zoom value for each level, starting with level `0`.
    ///
    /// The list must contain every level from `0` through [`Config::max_zoom_level`].
    pub zoom_levels: Vec<f32>,
    /// Settings and loadouts for each aircraft type.
    ///
    /// Each key is an aircraft's internal name.
    /// The default configuration copies the aircraft and loadout names from the game.
    /// The standard `30.0` health is automatically assigned.
    pub planes: HashMap<EscadraString, ConfigPlane>,
    /// Adds the entries in [`Config::shop_parts`] to city shops.
    ///
    /// Disabled by default.
    pub enable_shop_parts: bool,
    /// Additional parts that can appear in city shops, grouped by internal part name.
    ///
    /// A part can have one rule or several rules.
    /// Multiple rules are useful when it should have different chances or quantities in different city types.
    #[serde(default, deserialize_with = "deserialize_shop_parts")]
    pub shop_parts: HashMap<String, Vec<ShopPart>>,
    /// Part menus to add to city shops and the shipworks.
    ///
    /// Each entry is a bar (an `m_oid` with stats) plus the parts it offers.
    /// A menu with a vanilla bar oid (`ITEM_HULL`, `ITEM_ARMOR`, `ITEM_FUEL`, `ITEM_AMMO` or `ITEM_LEG`) adds its parts to that existing menu.
    /// Every other bar oid becomes a new part menu with its own stock.
    #[serde(default)]
    pub part_menus: Vec<PartMenuConfig>,
    /// Multiplies the money received when selling ship parts.
    ///
    /// `1.0` gives the normal amount, `2.0` doubles it, and `0.5` halves it.
    #[serde(default = "default_sell_multiplier")]
    pub sell_multiplier: f32,
    /// Changes how fast fleets refuel at stations. Only has an effect on Steam 1.163.
    ///
    /// Uses the game's own rate by default.
    #[serde(default)]
    pub refuel: RefuelConfig,
    /// Changes the map cruise-speed formula. Only has an effect on Steam 1.163.
    ///
    /// Uses the game's own curve by default.
    #[serde(default)]
    pub speed: SpeedConfig,
    /// Chooses the firing-arc rules on Steam 1.163.
    /// `classic` restores the 1.151 rules.
    /// These cover free-standing parts, engines and the KAZ intercept cone.
    /// `modern` uses the 1.163 rules, which make those checks stricter.
    /// `vanilla` uses the game's own rules and is the default.
    #[serde(default)]
    pub elevation_rules: ElevationRules,
    /// Holds the player's ship still with its own engines while its toggle key is on.
    /// Only has an effect on Steam 1.163.
    ///
    /// Disabled by default.
    #[serde(default)]
    pub standstill: StandstillConfig,
}

fn default_enabled() -> bool {
    true
}

fn default_sell_multiplier() -> f32 {
    1.0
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
    #[serde(default)]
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

impl Default for Config {
    fn default() -> Self {
        let plane_config = plane_runtime::get_planes();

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
            enable_unblocked_ttl: false,
            enable_arcade_zoom: true,
            max_zoom_level: 5,
            min_zoom_level: 3,
            zoom_levels: vec![14.0, 7.0, 1.0, 0.7, 0.5, 0.3],
            planes: plane_config,
            enable_shop_parts: false,
            shop_parts: HashMap::new(),
            part_menus: Vec::new(),
            sell_multiplier: 1.0,
            refuel: RefuelConfig::default(),
            speed: SpeedConfig::default(),
            elevation_rules: ElevationRules::default(),
            standstill: StandstillConfig::default(),
        }
    }
}

impl Config {
    /// Loads QOL settings from a JSON file.
    ///
    /// # Errors
    ///
    /// Returns an error if the file cannot be read or does not contain valid QOL settings.
    pub fn load(path: &str) -> Result<Self, Box<dyn Error>> {
        let config_str = std::fs::read_to_string(path)?;

        Ok(serde_json::from_str(&config_str)?)
    }

    /// Saves these settings as a neatly formatted JSON file.
    ///
    /// Missing parent folders are created automatically.
    ///
    /// # Errors
    ///
    /// Returns an error if the settings cannot be converted to JSON, a folder cannot
    /// be created, or the file cannot be written.
    pub fn save(&self, path: &str) -> Result<(), Box<dyn Error>> {
        let config_str = serde_json::to_string_pretty(self)?;

        std::fs::create_dir_all(std::path::Path::new(path).parent().unwrap())?;
        std::fs::write(path, config_str)?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn config_without_refuel_and_speed_sections_still_loads() {
        let config: Config = serde_json::from_str(OLD_CONFIG).unwrap();

        assert!(config.enable_reduced_shake);
        assert!(config.enable_blackout_fps_fix);
        assert_eq!(config.refuel.player_rate_multiplier, 1.0);
        assert_eq!(config.speed.preset, SpeedPreset::Vanilla);
        assert!(!config.standstill.enabled);
    }

    #[test]
    fn the_standstill_section_is_read() {
        let json = OLD_CONFIG.replacen(
            "\"planes\"",
            r#""standstill": {
            "enabled": true,
            "toggle_key": "V",
            "input_speed": 80.0,
            "stay_on_across_ships": true
        },
        "planes""#,
            1,
        );
        let config: Config = serde_json::from_str(&json).unwrap();

        assert!(config.standstill.enabled);
        assert_eq!(config.standstill.toggle_key, "V");
        assert_eq!(config.standstill.input_speed, 80.0);
        assert!(config.standstill.stay_on_across_ships);
        assert!(
            config.standstill.hold_horizontal,
            "missing values keep defaults"
        );
    }

    #[test]
    fn refuel_and_speed_sections_are_read() {
        let json = OLD_CONFIG.replacen(
            "\"planes\"",
            r#""refuel": {"player_rate_multiplier": 4.0},
        "speed": {"preset": "custom", "exponent": 0.75},
        "planes""#,
            1,
        );
        let config: Config = serde_json::from_str(&json).unwrap();

        assert_eq!(config.refuel.player_rate_multiplier, 4.0);
        assert_eq!(config.refuel.ai_rate_multiplier, 1.0);
        assert_eq!(config.speed.preset, SpeedPreset::Custom);
        assert_eq!(config.speed.exponent, 0.75);
    }

    #[test]
    fn the_part_menus_section_is_read_into_the_config() {
        let json = OLD_CONFIG.replacen(
            "\"planes\"",
            r#""part_menus": [{ "bar": "ITEM_PAPERS", "parts": ["MDL_QUARTERS_01"] }],
        "planes""#,
            1,
        );
        let config: Config = serde_json::from_str(&json).unwrap();

        assert_eq!(config.part_menus.len(), 1);
        assert_eq!(config.part_menus[0].bar, "ITEM_PAPERS");
        assert_eq!(
            config.part_menus[0].parts[0].oid_and_cost(),
            ("MDL_QUARTERS_01", None)
        );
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
}
