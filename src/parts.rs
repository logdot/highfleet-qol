//! Patches the SomethingWithLevelSerias function to inject custom parts into generated shops.
//!
//! This module hooks the weapons category's one-time shop generation path and calls
//! DefinePart for each user-configured part string.
//!
//! Each part has a configurable probability of appearing and a random count in
//! `[min_parts, max_parts]`, rolled when a city's shop is first generated.

use std::{collections::HashMap, ffi::CString};

use patchy::{CallBridge, FlagPolicy, KeepReturn, PatchSession, Result, StackAlignment};

use crate::{config::ShopPart, replay_call::replay_then_call, rng};

/// Stored representation of a custom part with its RNG parameters.
struct CustomPart {
    /// Null-terminated model ID string for DefinePart.
    moid: CString,
    /// Probability in [0.0, 1.0] that this part appears in a shop.
    probability: f32,
    /// Minimum number of this part to spawn (inclusive).
    min_parts: u32,
    /// Maximum number of this part to spawn (inclusive).
    max_parts: u32,
    /// Optional list of city types (1–7) where this part can appear.
    /// If empty, the part appears in all city types.
    city_types: Vec<u32>,
}

/// The list of custom parts (with config) to inject into weapon shops.
static mut CUSTOM_PARTS: Vec<CustomPart> = Vec::new();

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

/// The city type offset inside the city object.
const CITY_TYPE_OFFSET: usize = 0x25c;

// We follow `[CURRENT_LOCATION] + SHOP_NODE_OFFSET` if non-null, else fall back to `[CATEGORY_FALLBACK_PTR]`.
#[cfg(feature = "1_151")]
const CATEGORY_FALLBACK_PTR: usize = 0x147eed968;

#[cfg(any(feature = "1_163", not(any(feature = "1_151", feature = "1_163"))))]
const CATEGORY_FALLBACK_PTR: usize = 0x147fc6f90;

// This hook must be inside the category's creation path. On 1.151, the existing-category
// branches jump directly to the shared tail at 0x14029ae0a, bypassing shop generation.
// At 0x140299c5c, after the new category has been initialized, there is one instruction:
//   MOV ESI,dword ptr [RAX + 0x25c]   (6 bytes: 8b b0 5c 02 00 00)
// Replaying it in the cave preserves the game's city-type load before injecting the parts.
#[cfg(feature = "1_151")]
const HOOK_ADDRESS: usize = 0x140299c5c;
#[cfg(any(feature = "1_163", not(any(feature = "1_151", feature = "1_163"))))]
const HOOK_ADDRESS: usize = 0x1402bcd49;

/// Prepares a shop-generation patch that includes custom parts and/or part menus.
///
/// `parts` is a map of part model ID strings (e.g. `"MDL_WEAPON_01"`) to their
/// [`ShopPart`] configuration (probability, min/max count). Each time a shop is
/// generated the probability is rolled independently per part; if it passes, a
/// random count in `[min_parts, max_parts]` is chosen.
///
/// `menus` is the part-menu configuration. Each menu whose rule matches the
/// city is injected by [`crate::part_menus::inject_menus`] as a shop bar.
///
/// The hook is installed when either list is non-empty, because both features
/// share the same shop-generation site.
///
/// # Safety
/// Must be called while the game process memory is accessible and before the shop
/// generation function runs.
pub unsafe fn patch_custom_parts(
    session: &mut PatchSession,
    parts: HashMap<String, Vec<ShopPart>>,
    menus: &[crate::config::PartMenuConfig],
) -> Result {
    if parts.is_empty() && menus.is_empty() {
        log::info!("No custom parts or part menus to inject, skipping patch.");
        return Ok(());
    }

    if HOOK_ADDRESS == 0x0 {
        log::warn!("Custom parts patching is not supported on this game version.");
        return Ok(());
    }

    let mut custom_parts: Vec<CustomPart> = Vec::new();
    if !parts.is_empty() {
        // Convert to CustomPart structs with stable CString pointers.
        // Each part name can have multiple ShopPart entries (e.g. different
        // probabilities per city type), so we flatten them all into one list.
        custom_parts = parts
            .into_iter()
            .flat_map(|(name, cfgs)| {
                let cs = match CString::new(name.clone()) {
                    Ok(cs) => cs,
                    Err(e) => {
                        log::error!("Invalid part string '{}': {}", name, e);
                        return Vec::new();
                    }
                };

                cfgs.into_iter()
                    .filter_map({
                        let name = name.clone();
                        let cs = cs.clone();
                        move |cfg| {
                            let probability = cfg.probability.clamp(0.0, 1.0);
                            let min_parts = cfg.min_parts.max(1);
                            let max_parts = cfg.max_parts.max(min_parts);
                            log::info!(
                                "  Part '{}': probability={:.0}%, count=[{}, {}]",
                                name,
                                probability * 100.0,
                                min_parts,
                                max_parts,
                            );
                            let city_types = cfg.city_types.clone();
                            if !city_types.is_empty() {
                                log::info!("    city_types={:?}", city_types);
                            }
                            Some(CustomPart {
                                moid: cs.clone(),
                                probability,
                                min_parts,
                                max_parts,
                                city_types,
                            })
                        }
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
    }

    if custom_parts.is_empty() && menus.is_empty() {
        log::warn!("All custom part strings were invalid, skipping patch.");
        return Ok(());
    }

    log::info!(
        "Preparing shop-generation patch for up to {} custom part type(s) and {} part menu(s).",
        custom_parts.len(),
        menus.len()
    );

    // Seed the RNG once at init time.
    rng::seed();

    // SAFETY: We only write to CUSTOM_PARTS once during init, before any reads occur.
    CUSTOM_PARTS = custom_parts;

    // Replay the complete overwritten instruction before injecting the additional parts.
    replay_then_call(
        session,
        HOOK_ADDRESS,
        6,
        CallBridge {
            callback: inject_custom_parts as *const (),
            incoming_stack: StackAlignment::Aligned16,
            flags: FlagPolicy::Preserve,
            keep_return: KeepReturn::Neither,
            before_call: &[],
            after_call: &[],
        },
    )?;
    Ok(())
}

/// Reads the current city type from the city object.
///
/// Returns `Some(1..=7)` on success, or `None` if the city object pointer is null
/// or the value is outside the expected range.
unsafe fn read_city_type() -> Option<u32> {
    let city_obj = *(CURRENT_LOCATION as *const *const u8);
    if city_obj.is_null() {
        return None;
    }
    let city_type = *((city_obj as usize + CITY_TYPE_OFFSET) as *const i32);
    if (1..=7).contains(&city_type) {
        Some(city_type as u32)
    } else {
        log::warn!("Unexpected city type value: {}", city_type);
        None
    }
}

/// Resolves the category library node pointer using the same logic as the game:
/// Try `[CURRENT_LOCATION] + SHOP_NODE_OFFSET`, fall back to `[CATEGORY_FALLBACK_PTR]`.
unsafe fn get_category_node() -> *const u8 {
    let root = *(CURRENT_LOCATION as *const *const u8);
    if !root.is_null() {
        let node = *((root as usize + SHOP_NODE_OFFSET) as *const *const u8);
        if !node.is_null() {
            return node;
        }
    }
    *(CATEGORY_FALLBACK_PTR as *const *const u8)
}

/// Called from the patch cave while the shop category is being populated.
/// Iterates over all custom parts, rolls probability, picks a random count,
/// and calls DefinePart for each part that passes the check.
///
/// On x86_64 Windows the standard calling convention (used by `__fastcall`)
/// passes the first four integer/pointer arguments in RCX, RDX, R8, R9,
/// which is exactly what `extern "C"` produces on this target.
unsafe extern "C" fn inject_custom_parts() {
    // Function pointer type matching DefinePart's signature on x64 Windows.
    // extern "C" on x86_64-pc-windows-msvc uses the Microsoft x64 ABI (RCX, RDX, R8, R9).
    type DefinePartFn = unsafe extern "C" fn(
        all_part_library: *const u8,
        moid: *const u8,
        category_library: *const u8,
        count: i32,
    ) -> *const u8;

    let define_part: DefinePartFn = std::mem::transmute(DEFINE_PART as *const ());

    let all_part_library = *(ALL_PARTS as *const *const u8);
    if all_part_library.is_null() {
        return;
    }

    let category_node = get_category_node();
    if category_node.is_null() {
        return;
    }

    // Read the current city type (re-read every call since the pointer may change).
    let city_type = read_city_type();

    // SAFETY: CUSTOM_PARTS is only written to once during init before this callback
    // can ever fire. After that it is effectively read-only.
    let parts_ptr = std::ptr::addr_of!(CUSTOM_PARTS);
    for part in (*parts_ptr).iter() {
        // If the part has a city_types filter, skip it when the current city doesn't match.
        if !part.city_types.is_empty() {
            match city_type {
                Some(ct) if part.city_types.contains(&ct) => { /* allowed */ }
                Some(_) => continue,
                None => {
                    // Could not determine city type; skip filtered parts to be safe.
                    continue;
                }
            }
        }

        let roll = rng::random_f32();
        if roll >= part.probability {
            continue;
        }

        let count = rng::random_range(part.min_parts, part.max_parts) as i32;

        let moid_ptr = part.moid.as_ptr() as *const u8;
        define_part(all_part_library, moid_ptr, category_node, count);
    }

    // Part menus share this hook. They inject one bar per matching rule into
    // the same city shop node.
    #[cfg(not(feature = "1_151"))]
    crate::part_menus::inject_menus(category_node as usize, city_type);
}
