//! Game globals shared by the shop hooks in `crate::parts` and `crate::part_menus`.

/// `DefinePart(ALL_PARTS, oid, library, count)`.
#[cfg(feature = "1_151")]
pub(crate) const DEFINE_PART: usize = 0x1401fde40;
/// `DefinePart(ALL_PARTS, oid, library, count)`.
#[cfg(any(feature = "1_163", not(any(feature = "1_151", feature = "1_163"))))]
pub(crate) const DEFINE_PART: usize = 0x14021b190;

/// The global `ALL_PARTS` library pointer.
#[cfg(feature = "1_151")]
pub(crate) const ALL_PARTS: usize = 0x143942568;
/// The global `ALL_PARTS` library pointer.
#[cfg(any(feature = "1_163", not(any(feature = "1_151", feature = "1_163"))))]
pub(crate) const ALL_PARTS: usize = 0x143a139f0;

/// The city object (`CURRENT_LOCATION`).
#[cfg(feature = "1_151")]
pub(crate) const CURRENT_LOCATION: usize = 0x1439220f0;
/// The city object (`CURRENT_LOCATION`).
#[cfg(any(feature = "1_163", not(any(feature = "1_151", feature = "1_163"))))]
pub(crate) const CURRENT_LOCATION: usize = 0x143a11940;

/// `CURRENT_LOCATION + shop node` (the city object is not modeled in `highfleet-rs`).
pub(crate) const SHOP_NODE_OFFSET: usize = 0x348;
