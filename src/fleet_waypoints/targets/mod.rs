//! Game-version address tables for the fleet waypoint feature.
//!
//! The two builds share all logic; only addresses, stolen prologue bytes and a few GUI offsets
//! differ between Steam 1.151 and Steam 1.163. QoL's `1_151` feature selects the 1.151 table;
//! every other build uses the 1.163 table.

/// Where the cursor body for an empty-map click lives.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CursorSource {
    /// A global holding the cursor body pointer directly.
    GlobalPointer(usize),
    /// The first entry of the context vector; the cursor body is at `context + offset`.
    FirstContext {
        begin: usize,
        end: usize,
        offset: usize,
    },
}

#[cfg(feature = "1_151")]
mod v1_151;
#[cfg(feature = "1_151")]
pub(crate) use v1_151::*;

#[cfg(not(feature = "1_151"))]
mod v1_163;
#[cfg(not(feature = "1_151"))]
pub(crate) use v1_163::*;
