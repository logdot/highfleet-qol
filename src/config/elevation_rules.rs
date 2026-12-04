use serde::{Deserialize, Deserializer, Serialize};

/// Which game version's firing-arc rules an [`ElevationRules`] starts from.
///
/// Steam 1.151 lets a free-standing part block only a part above itself and lifts engines like guns.
/// Steam 1.163 makes a free-standing part block a gun on its own height level and never lifts engines.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ElevationPreset {
    /// The game's own rules for the running version.
    /// Only Steam 1.163 is patched, so this is [`Modern`](Self::Modern).
    #[default]
    Vanilla,
    /// The 1.163 rules.
    /// Free-standing parts block guns on their own height level.
    /// Parts carrying engines receive no adjacency elevation.
    /// The KAZ intercept cone is pi/4 (45 degrees).
    Modern,
    /// The 1.151 rules.
    /// Free-standing parts (swivel guns, engines, legs) do not block a gun on their own height level.
    /// Parts carrying engines receive adjacency elevation like parts carrying guns.
    /// The KAZ intercept cone is 1.2 rad (about 68.75 degrees).
    ///
    /// The KAZ covered cone, threshold and sector ray start are `OL.seria` data and are not patched.
    /// For the full 1.151 KAZ, also change these fields on `MDL_KAZ`.
    /// Set `m_mdl_sectors_type=3`, `m_mdl_sectors_threshold=0.5` and `m_mdl_sectors_shift=1`.
    Classic,
}

/// Which firing-arc and elevation rules Steam 1.163 uses.
///
/// Elevation is the height level (`m_floor`) of a part.
/// It decides which parts can block a gun's firing arc, and whether engine parts are lifted by their neighbours.
/// A `preset` selects a starting point and each override replaces one rule of it.
/// An override of `null` or a missing key keeps the preset's value.
/// The KAZ intercept cone follows the preset alone and cannot be overridden.
///
/// A bare preset string (`"vanilla"`, `"modern"` or `"classic"`) is also accepted and means that preset with no overrides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ElevationRules {
    /// The ruleset the three overrides start from.
    pub preset: ElevationPreset,
    /// Whether a free-standing cannon at the shooter's own height level blocks another gun's arc.
    ///
    /// This is the 1.163 rule; `false` restores the 1.151 rule.
    /// Free-standing parts that are neither guns nor engines (legs and debris) follow this value.
    pub guns_block_arcs: Option<bool>,
    /// Whether a free-standing engine at the shooter's own height level blocks a gun's arc.
    ///
    /// `true` is the 1.163 rule and `false` the 1.151 rule.
    pub engines_block_arcs: Option<bool>,
    /// Whether `Ship_UpdatePartElevation` lifts engine parts by adjacency.
    ///
    /// `true` treats the engine category bit `0x100` like the gun bit `0x20`, which is the 1.151 rule.
    /// `false` leaves engines at their own height level, which is the 1.163 rule.
    pub engines_get_elevation: Option<bool>,
}

/// The values [`ElevationRules`] resolves to after the preset and the overrides are applied.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedElevationRules {
    /// Whether a free-standing cannon blocks a gun on its own height level.
    pub guns_block_arcs: bool,
    /// Whether a free-standing engine blocks a gun on its own height level.
    pub engines_block_arcs: bool,
    /// Whether engine parts receive adjacency elevation.
    pub engines_get_elevation: bool,
    /// Whether the KAZ intercept half-angle is the 1.151 1.2 rad instead of pi/4.
    pub wide_kaz_cone: bool,
}

/// The gun category bit in a `GetPartFlagsWord` result.
const GUN_CATEGORY: u32 = 0x20;
/// The engine category bit in a `GetPartFlagsWord` result.
const ENGINE_CATEGORY: u32 = 0x100;

impl Default for ResolvedElevationRules {
    fn default() -> Self {
        Self {
            guns_block_arcs: true,
            engines_block_arcs: true,
            engines_get_elevation: false,
            wide_kaz_cone: false,
        }
    }
}

impl ResolvedElevationRules {
    /// Whether these are the game's own 1.163 rules, which need no patch at all.
    pub fn is_game_rules(self) -> bool {
        self.guns_block_arcs
            && self.engines_block_arcs
            && !self.engines_get_elevation
            && !self.wide_kaz_cone
    }

    /// Whether the candidate-floor detour changes anything.
    ///
    /// The detour only has to be installed when at least one part category drops its height-level
    /// adjustment; with both categories adjusted the game's own instruction is already correct.
    pub fn needs_floor_detour(self) -> bool {
        !(self.guns_block_arcs && self.engines_block_arcs)
    }

    /// Whether a free-standing part of this category blocks at its own height level.
    ///
    /// `flags` is the category word from `GetPartFlagsWord`.
    /// Legs and debris carry neither category bit, so they follow the gun rule.
    pub fn free_standing_blocks(self, flags: u32) -> bool {
        if flags & GUN_CATEGORY != 0 {
            self.guns_block_arcs
        } else if flags & ENGINE_CATEGORY != 0 {
            self.engines_block_arcs
        } else {
            self.guns_block_arcs
        }
    }
}

impl Default for ElevationRules {
    fn default() -> Self {
        Self {
            preset: ElevationPreset::Vanilla,
            guns_block_arcs: None,
            engines_block_arcs: None,
            engines_get_elevation: None,
        }
    }
}

impl ElevationRules {
    /// Resolves the preset and the overrides into the values the patches use.
    pub fn resolve(self) -> ResolvedElevationRules {
        let (guns, engines, elevation, wide_kaz_cone) = match self.preset {
            ElevationPreset::Vanilla | ElevationPreset::Modern => (true, true, false, false),
            ElevationPreset::Classic => (false, false, true, true),
        };

        ResolvedElevationRules {
            guns_block_arcs: self.guns_block_arcs.unwrap_or(guns),
            engines_block_arcs: self.engines_block_arcs.unwrap_or(engines),
            engines_get_elevation: self.engines_get_elevation.unwrap_or(elevation),
            wide_kaz_cone,
        }
    }
}

/// The object form of [`ElevationRules`].
///
/// The separate type keeps `null` distinct from a missing key: both inherit the preset, never `false`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ElevationRulesObject {
    #[serde(default)]
    preset: ElevationPreset,
    #[serde(default)]
    guns_block_arcs: Option<bool>,
    #[serde(default)]
    engines_block_arcs: Option<bool>,
    #[serde(default)]
    engines_get_elevation: Option<bool>,
}

/// The two accepted `elevation_rules` shapes.
#[derive(Deserialize)]
#[serde(untagged)]
enum ElevationRulesRepr {
    /// The bare preset string that older config files use.
    Preset(ElevationPreset),
    /// The full object.
    Object(ElevationRulesObject),
}

impl<'de> Deserialize<'de> for ElevationRules {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        Ok(match ElevationRulesRepr::deserialize(deserializer)? {
            ElevationRulesRepr::Preset(preset) => Self {
                preset,
                ..Self::default()
            },
            ElevationRulesRepr::Object(object) => Self {
                preset: object.preset,
                guns_block_arcs: object.guns_block_arcs,
                engines_block_arcs: object.engines_block_arcs,
                engines_get_elevation: object.engines_get_elevation,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resolved(json: &str) -> ResolvedElevationRules {
        serde_json::from_str::<ElevationRules>(json)
            .unwrap()
            .resolve()
    }

    #[test]
    fn the_presets_resolve_to_their_tables() {
        assert_eq!(
            resolved(r#""vanilla""#),
            ResolvedElevationRules {
                guns_block_arcs: true,
                engines_block_arcs: true,
                engines_get_elevation: false,
                wide_kaz_cone: false,
            }
        );
        assert_eq!(resolved(r#""modern""#), resolved(r#""vanilla""#));
        assert_eq!(
            resolved(r#""classic""#),
            ResolvedElevationRules {
                guns_block_arcs: false,
                engines_block_arcs: false,
                engines_get_elevation: true,
                wide_kaz_cone: true,
            }
        );
    }

    #[test]
    fn only_the_game_rules_need_no_patch() {
        assert!(resolved(r#""vanilla""#).is_game_rules());
        assert!(resolved(r#""modern""#).is_game_rules());
        assert!(!resolved(r#""classic""#).is_game_rules());
    }

    #[test]
    fn a_null_override_inherits_the_preset() {
        let rules = resolved(
            r#"{"preset":"classic","guns_block_arcs":true,"engines_block_arcs":null,"engines_get_elevation":null}"#,
        );

        assert!(rules.guns_block_arcs);
        assert!(!rules.engines_block_arcs);
        assert!(rules.engines_get_elevation);
        assert!(rules.wide_kaz_cone);
    }

    #[test]
    fn an_omitted_preset_is_vanilla_and_an_omitted_override_inherits_it() {
        let rules = resolved(r#"{"engines_block_arcs":false}"#);

        assert_eq!(
            serde_json::from_str::<ElevationRules>(r#"{"engines_block_arcs":false}"#)
                .unwrap()
                .preset,
            ElevationPreset::Vanilla
        );
        assert!(rules.guns_block_arcs);
        assert!(!rules.engines_block_arcs);
    }

    #[test]
    fn the_kaz_cone_follows_the_preset_alone() {
        let rules = resolved(
            r#"{"preset":"classic","guns_block_arcs":true,"engines_block_arcs":true,"engines_get_elevation":false}"#,
        );

        assert!(rules.wide_kaz_cone);
    }

    #[test]
    fn free_standing_legs_follow_the_gun_rule() {
        let rules = resolved(r#""classic""#);
        assert!(!rules.free_standing_blocks(0));
        assert!(!rules.free_standing_blocks(0x20));
        assert!(!rules.free_standing_blocks(0x100));

        let rules = resolved(r#""vanilla""#);
        assert!(rules.free_standing_blocks(0));
    }

    #[test]
    fn the_floor_detour_is_needed_only_when_a_category_drops_its_adjustment() {
        assert!(!resolved(r#""vanilla""#).needs_floor_detour());
        assert!(resolved(r#""classic""#).needs_floor_detour());
        assert!(resolved(r#"{"guns_block_arcs":false}"#).needs_floor_detour());
        assert!(resolved(r#"{"engines_block_arcs":false}"#).needs_floor_detour());
    }

    #[test]
    fn a_malformed_ruleset_is_rejected() {
        for json in [
            r#""medieval""#,
            r#"{"preset":"medieval"}"#,
            r#"{"guns_block_arc":true}"#,
            r#"{"preset":"classic","guns_block_arcs":"yes"}"#,
        ] {
            assert!(
                serde_json::from_str::<ElevationRules>(json).is_err(),
                "{json}"
            );
        }
    }

    #[test]
    fn serializing_the_default_writes_the_object_form_with_explicit_nulls() {
        let json = serde_json::to_string(&ElevationRules::default()).unwrap();

        assert_eq!(
            json,
            r#"{"preset":"vanilla","guns_block_arcs":null,"engines_block_arcs":null,"engines_get_elevation":null}"#
        );
        assert_eq!(
            serde_json::from_str::<ElevationRules>(&json).unwrap(),
            ElevationRules::default()
        );
    }
}
