//! Settings for the optional standstill controller on Steam 1.163.
//!
//! The feature replaces the player's thrust commands with a velocity-holding PI controller while
//! its toggle key is on.
//! `W/A/S/D` remain additive as a target velocity.
//! The section is ignored on 1.151, which has no hook.

use serde::{Deserialize, Serialize};

/// Turns a toggle-key name into a Windows virtual-key code.
///
/// This is deliberately local so the standstill section does not depend on the editor key parser.
/// It accepts a single letter or digit, `F1` to `F12`, and the common named keys.
pub(crate) fn parse_standstill_key(name: &str) -> Option<u16> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }

    let mut chars = name.chars();
    if let (Some(only), None) = (chars.next(), chars.next()) {
        let only = only.to_ascii_uppercase();
        if only.is_ascii_alphabetic() || only.is_ascii_digit() {
            return Some(only as u16);
        }
    }

    let code = match name.to_ascii_lowercase().as_str() {
        "space" => 0x20,
        "tab" => 0x09,
        "capslock" | "caps" => 0x14,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "end" => 0x23,
        "home" => 0x24,
        "insert" => 0x2d,
        "delete" => 0x2e,
        "lshift" => 0xa0,
        "rshift" => 0xa1,
        "lctrl" => 0xa2,
        "rctrl" => 0xa3,
        "lalt" => 0xa4,
        "ralt" => 0xa5,
        "semicolon" => 0xba,
        "equals" => 0xbb,
        "comma" => 0xbc,
        "minus" => 0xbd,
        "period" => 0xbe,
        "slash" => 0xbf,
        "quote" => 0xde,
        "leftbracket" => 0xdb,
        "backslash" => 0xdc,
        "rightbracket" => 0xdd,
        other => {
            let number = other.strip_prefix('f')?.parse::<u8>().ok()?;
            if !(1..=12).contains(&number) {
                return None;
            }
            return Some(0x70 + u16::from(number) - 1);
        }
    };

    Some(code)
}

/// Settings for the standstill controller.
///
/// The controller is dormant until `enabled` is true and the toggle key is pressed in battle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StandstillConfig {
    /// Installs the standstill hook.
    ///
    /// Disabled by default.
    /// While it is on, the toggle key engages and disengages the controller in battle.
    pub enabled: bool,
    /// Key that toggles standstill in battle.
    ///
    /// The default is `H`.
    /// A single letter or digit, `F1` to `F12`, or a named key accepted by [`parse_key`].
    pub toggle_key: String,
    /// Also drive horizontal velocity to zero (default `true`).
    ///
    /// Needs at least one gimballed engine.
    /// A static-only ship can still hover vertically.
    pub hold_horizontal: bool,
    /// Keep standstill on when the player ship changes (default `false`).
    ///
    /// With `false`, entering a new battle or switching ships turns it off until the toggle is
    /// pressed again.
    pub stay_on_across_ships: bool,
    /// Largest lean of the commanded thrust away from straight up, in degrees (default `45`).
    ///
    /// This also limits how fast `A/D` can move the ship.
    pub max_tilt_degrees: f32,
    /// Largest thrust fraction the controller may ask for (default `1.0`).
    ///
    /// `1.0` is the normal maximum; vanilla Shift uses `2.0` at much higher heat.
    pub max_thrust_fraction: f32,
    /// Target speed for a full `W/A/S/D` input, game units per second (default `50`).
    ///
    /// `0` disables additive input, so the flight keys are ignored.
    /// A negative value inverts the keys.
    pub input_speed: f32,
    /// Velocity error to acceleration gain, in 1/s (default `1.0`).
    ///
    /// Higher values react harder and can overshoot.
    pub kp: f32,
    /// Velocity integral gain, in 1/s^2 (default `0.4`).
    ///
    /// Removes a remaining velocity offset.
    pub ki: f32,
    /// Velocity derivative gain, in seconds (default `0.0`).
    ///
    /// Usually not needed because the proportional term already damps the velocity.
    pub kd: f32,
    /// Gravity the hover feed-forward cancels, in game units/s^2 (default `9.82`).
    pub gravity: f32,
    /// Largest length of the velocity integral vector (default `20.0`).
    pub integral_limit: f32,
    /// Logs one standstill line every half second while the controller is active.
    ///
    /// Disabled by default.
    pub verbose_logging: bool,
}

impl Default for StandstillConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            toggle_key: "H".to_string(),
            hold_horizontal: true,
            stay_on_across_ships: false,
            max_tilt_degrees: 45.0,
            max_thrust_fraction: 1.0,
            input_speed: 50.0,
            kp: 1.0,
            ki: 0.4,
            kd: 0.0,
            gravity: 9.82,
            integral_limit: 20.0,
            verbose_logging: false,
        }
    }
}

impl StandstillConfig {
    /// The configuration reduced to what the controller needs.
    ///
    /// Non-finite numbers fall back to their defaults.
    /// `max_tilt_degrees` is kept inside `(0, 90)` so its tangent stays finite.
    pub(crate) fn settings(&self) -> StandstillSettings {
        let defaults = Self::default();
        let finite = |value: f32, fallback: f32| {
            if value.is_finite() {
                value
            } else {
                fallback
            }
        };

        let max_tilt_degrees = finite(self.max_tilt_degrees, defaults.max_tilt_degrees);
        let max_tilt_degrees = if (0.0..90.0).contains(&max_tilt_degrees) {
            max_tilt_degrees
        } else {
            defaults.max_tilt_degrees
        };

        StandstillSettings {
            hold_horizontal: self.hold_horizontal,
            stay_on_across_ships: self.stay_on_across_ships,
            max_tilt_radians: max_tilt_degrees.to_radians(),
            max_thrust_fraction: finite(self.max_thrust_fraction, defaults.max_thrust_fraction)
                .max(0.0),
            input_speed: finite(self.input_speed, defaults.input_speed),
            kp: finite(self.kp, defaults.kp),
            ki: finite(self.ki, defaults.ki),
            kd: finite(self.kd, defaults.kd),
            gravity: finite(self.gravity, defaults.gravity),
            integral_limit: finite(self.integral_limit, defaults.integral_limit).max(0.0),
            verbose_logging: self.verbose_logging,
        }
    }

    /// The toggle key as a Windows virtual-key code.
    ///
    /// An invalid name falls back to `H`; `prepare` logs the rejection.
    pub(crate) fn toggle_key_code(&self) -> u16 {
        parse_standstill_key(&self.toggle_key).unwrap_or('H' as u16)
    }
}

/// The controller values derived from [`StandstillConfig`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct StandstillSettings {
    /// Also drive horizontal velocity to zero.
    pub(crate) hold_horizontal: bool,
    /// Keep the toggle on when the player ship changes.
    pub(crate) stay_on_across_ships: bool,
    /// Tilt cap in radians.
    pub(crate) max_tilt_radians: f32,
    /// Largest thrust fraction.
    pub(crate) max_thrust_fraction: f32,
    /// Target speed for a full movement input.
    pub(crate) input_speed: f32,
    /// Proportional gain.
    pub(crate) kp: f32,
    /// Integral gain.
    pub(crate) ki: f32,
    /// Derivative gain.
    pub(crate) kd: f32,
    /// Gravity feed-forward.
    pub(crate) gravity: f32,
    /// Integral clamp.
    pub(crate) integral_limit: f32,
    /// Periodic diagnostic logging.
    pub(crate) verbose_logging: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_defaults_are_the_agreed_ones() {
        let config = StandstillConfig::default();

        assert!(!config.enabled);
        assert_eq!(config.toggle_key, "H");
        assert!(config.hold_horizontal);
        assert!(!config.stay_on_across_ships);
        assert_eq!(config.max_tilt_degrees, 45.0);
        assert_eq!(config.max_thrust_fraction, 1.0);
        assert_eq!(config.input_speed, 50.0);
        assert_eq!(config.kp, 1.0);
        assert_eq!(config.ki, 0.4);
        assert_eq!(config.kd, 0.0);
        assert_eq!(config.gravity, 9.82);
        assert_eq!(config.integral_limit, 20.0);
        assert!(!config.verbose_logging);
    }

    #[test]
    fn settings_keep_finite_values_and_replace_nonsense() {
        let config = StandstillConfig {
            max_tilt_degrees: f32::NAN,
            max_thrust_fraction: f32::NEG_INFINITY,
            input_speed: f32::NAN,
            kp: f32::NAN,
            ki: f32::INFINITY,
            kd: f32::NAN,
            gravity: f32::NAN,
            integral_limit: f32::NAN,
            ..StandstillConfig::default()
        };
        let settings = config.settings();

        assert!((settings.max_tilt_radians.to_degrees() - 45.0).abs() < 1e-4);
        assert_eq!(settings.max_thrust_fraction, 1.0);
        assert_eq!(settings.input_speed, 50.0);
        assert_eq!(settings.kp, 1.0);
        assert_eq!(settings.ki, 0.4);
        assert_eq!(settings.kd, 0.0);
        assert_eq!(settings.gravity, 9.82);
        assert_eq!(settings.integral_limit, 20.0);
    }

    #[test]
    fn a_ninety_degree_tilt_falls_back_to_the_default() {
        let settings = StandstillConfig {
            max_tilt_degrees: 90.0,
            ..StandstillConfig::default()
        }
        .settings();

        assert!((settings.max_tilt_radians.to_degrees() - 45.0).abs() < 1e-4);
    }

    #[test]
    fn the_toggle_key_accepts_the_same_names_as_the_other_settings() {
        let config = StandstillConfig {
            toggle_key: "F7".to_string(),
            ..StandstillConfig::default()
        };
        assert_eq!(config.toggle_key_code(), 0x76);

        let invalid = StandstillConfig {
            toggle_key: "not-a-key".to_string(),
            ..StandstillConfig::default()
        };
        assert_eq!(invalid.toggle_key_code(), 'H' as u16);
    }
}
