use serde::{Deserialize, Serialize};

/// Which firing-arc rules the game uses, for [`MiscConfig::elevation_rules`](super::MiscConfig).
///
/// Elevation is the height level (`m_floor`) of a part.
/// It affects which parts can block a gun's firing arc.
/// The KAZ module has its own arc tests.
/// Steam 1.163 made both checks stricter than Steam 1.151.
/// This setting only has an effect on Steam 1.163.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ElevationRules {
    /// The game's own rules for the running version.
    /// These are [`Classic`](Self::Classic) on 1.151 and [`Modern`](Self::Modern) on 1.163.
    /// Only 1.163 is patched, so this leaves the game's rules unchanged.
    #[default]
    Vanilla,
    /// The 1.163 rules.
    /// Free-standing parts block guns on the same height level.
    /// Parts carrying engines receive no adjacency elevation.
    /// The KAZ intercept cone is pi/4 (45 degrees).
    /// This leaves the game's rules unchanged and does not enable blocked guns.
    Modern,
    /// The 1.151 rules.
    /// Free-standing parts (swivel guns, engines, legs) do not block a gun on the same height level.
    /// Parts carrying engines receive adjacency elevation like parts carrying guns.
    /// The KAZ intercept cone is 1.2 rad (about 68.75 degrees).
    ///
    /// The KAZ covered cone, threshold and sector ray start are `OL.seria` data and are not patched.
    /// For the full 1.151 KAZ, also change these fields on `MDL_KAZ`.
    /// Set `m_mdl_sectors_type=3`, `m_mdl_sectors_threshold=0.5` and `m_mdl_sectors_shift=1`.
    Classic,
}

impl ElevationRules {
    /// Whether the 1.151 rules should be patched in.
    pub fn is_classic(self) -> bool {
        self == Self::Classic
    }
}
