//! Reworks the battle **CRAFTS / MUNITION** panel so every aircraft type is listed, not just the T-7 and LA-29.
//!
//! The panel is drawn once per frame inside `combatEvents`.
//! Its aircraft list is not data: the oid of every part is compared against two hardcoded strings (`"CRAFT_LA29"` and `"CRAFT_T7"`), each feeding its own counter and its own draw block.
//! A third type - for example a QoL aircraft such as `CRAFT_SB15` - is therefore never counted and never gets an icon.
//!
//! This module replaces that call with the same drawing driven by the `planes` config:
//!
//! - a type is shown when its oid is a key of the `planes` section, which [`crate::plane::patch_planes`] writes into the game's own table.
//! - the icon is the `sign_<aircraft name>` animation, tinted with the side colour.
//! - a missing animation keeps the count and leaves the icon slot empty, so the row never shifts.
//! - three types fit per row, and a second row moves the captions, the divider and the munitions row down by one row pitch.
//! - counts and munitions are the game's own numbers, read from the same fields its own panel uses.
//!
//! The geometry, colours and draw calls are the game's own.
//! The single addition is that the enemy panel's left edge is pulled left when its widest row would run past the screen, because both rows grow rightwards and the enemy panel only has 400 units.

use std::{
    collections::{HashMap, HashSet},
    ffi::{c_char, c_void, CStr, CString},
    sync::{Mutex, OnceLock, PoisonError},
};

use highfleet::general::{EscadraString, Link, SentinelList};
#[cfg(feature = "1_151")]
use highfleet::v1_151::Body;
// 1.151 stores the aircraft logic untyped, so both versions read the 1.163 layout.
use highfleet::v1_163::AircraftLogic;
#[cfg(not(feature = "1_151"))]
use highfleet::v1_163::Body;
use patchy::{CallBridge, FlagPolicy, KeepReturn, PatchSession, Result, StackAlignment};

use crate::{config::ConfigPlane, structs::sign_sprite::SignSprite};

/// Reads one counter out of a side's totals.
type MunitionCounter = fn(&Totals) -> i32;

/// Steam 1.163 addresses.
#[cfg(not(feature = "1_151"))]
mod v1_163 {
    use super::MunitionCounter;

    /// The `CALL` to the aircraft panel inside `combatEvents`.
    pub(super) const PANEL_CALL: usize = 0x14029a8f6;
    /// The panel function that call reaches, logged when the patch is prepared.
    pub(super) const PANEL: usize = 0x14029b3e0;

    /// Draws the parts of both sides that carry the panel's marker flags.
    pub(super) const BODY_MARKERS: usize = 0x14029ae40;

    /// Loads an animation by name from the media manager.
    pub(super) const LOAD_MEDIA: usize = 0x140170230;
    /// Applies a tint and a draw mode to a loaded animation.
    pub(super) const SET_SPRITE_FIELDS: usize = 0x140172ae0;
    /// Draws an animation at its own size.
    pub(super) const SPRITE_POSITION: usize = 0x1401725c0;
    /// Draws an animation scaled about its hotspot.
    pub(super) const SPRITE_RENDER_EX: usize = 0x140172aa0;

    /// Creates one of the panel's fonts.
    pub(super) const FONT_SETUP: usize = 0x1401a8710;
    /// Recolours an existing font.
    pub(super) const FONT_SET_COLOR: usize = 0x14016f120;
    /// Measures a string in an existing font.
    pub(super) const MEASURE_STRING: usize = 0x14016e9f0;
    /// Draws one line of text in an existing font.
    pub(super) const DRAW_LABEL: usize = 0x14016eb40;
    /// Draws a screen-space line.
    pub(super) const DRAW_WORLD_LINE: usize = 0x140248ba0;
    /// Tests one `Stats.m_category` bit on a part.
    pub(super) const PART_HAS_CATEGORY: usize = 0x140049470;

    /// The media manager the game passes to its own animation loads.
    pub(super) const MEDIA_MANAGER: usize = 0x143a119e8;
    /// The game's frame width in pixels.
    pub(super) const GRAPHICS_WIDTH: usize = 0x143a158fc;

    /// Player roster header: `SentinelList<Link>` with the side's own parts.
    pub(super) const PLAYER_ROSTER: usize = 0x147fc73b0;
    /// Enemy roster header.
    pub(super) const ENEMY_ROSTER: usize = 0x147fc75a8;

    /// The munition icons in the game's order, with the counter each one shows.
    ///
    /// This panel has a gun entry after the three stock munitions.
    pub(super) const MUNITIONS: &[(&str, MunitionCounter)] = &[
        ("sign_GPB", |totals| totals.bombs),
        ("sign_NAR", |totals| totals.rockets),
        ("sign_AAM", |totals| totals.aam),
        ("sign_GUN", |totals| totals.gun),
    ];
    /// This panel hides a type it has no planes of.
    pub(super) const ALWAYS_SHOW_VANILLA_CRAFTS: bool = false;
    /// This panel skips a munition entry whose count is zero.
    pub(super) const HIDE_ZERO_MUNITIONS: bool = true;
}

/// Steam 1.151 addresses.
#[cfg(feature = "1_151")]
mod v1_151 {
    use super::MunitionCounter;

    /// The `CALL` to the aircraft panel inside `combatEvents`.
    pub(super) const PANEL_CALL: usize = 0x140277bad;
    /// The panel function that call reaches, logged when the patch is prepared.
    pub(super) const PANEL: usize = 0x140278780;

    /// Draws the parts of both sides that carry the panel's marker flags.
    pub(super) const BODY_MARKERS: usize = 0x140278120;

    /// Loads an animation by name from the media manager.
    pub(super) const LOAD_MEDIA: usize = 0x140164740;
    /// Applies a tint and a draw mode to a loaded animation.
    pub(super) const SET_SPRITE_FIELDS: usize = 0x140166ff0;
    /// Draws an animation at its own size.
    pub(super) const SPRITE_POSITION: usize = 0x140166ad0;
    /// Draws an animation scaled about its hotspot.
    pub(super) const SPRITE_RENDER_EX: usize = 0x140166fb0;

    /// Creates one of the panel's fonts.
    pub(super) const FONT_SETUP: usize = 0x140198e70;
    /// Recolours an existing font.
    pub(super) const FONT_SET_COLOR: usize = 0x140163630;
    /// Measures a string in an existing font.
    pub(super) const MEASURE_STRING: usize = 0x140162f00;
    /// Draws one line of text in an existing font.
    pub(super) const DRAW_LABEL: usize = 0x140163050;
    /// Draws a screen-space line.
    pub(super) const DRAW_WORLD_LINE: usize = 0x1402279a0;
    /// Tests one `Stats.m_category` bit on a part.
    pub(super) const PART_HAS_CATEGORY: usize = 0x140047960;

    /// The media manager the game passes to its own animation loads.
    pub(super) const MEDIA_MANAGER: usize = 0x143921f78;
    /// The game's frame width in pixels.
    pub(super) const GRAPHICS_WIDTH: usize = 0x1439443dc;

    /// Player roster header: `SentinelList<Link>` with the side's own parts.
    pub(super) const PLAYER_ROSTER: usize = 0x147eedd78;
    /// Enemy roster header.
    pub(super) const ENEMY_ROSTER: usize = 0x147eedec0;

    /// The munition icons in the game's order, with the counter each one shows.
    ///
    /// This panel has no gun entry: the game only counts bombs, rockets and K-13.
    pub(super) const MUNITIONS: &[(&str, MunitionCounter)] = &[
        ("sign_GPB", |totals| totals.bombs),
        ("sign_NAR", |totals| totals.rockets),
        ("sign_AAM", |totals| totals.aam),
    ];
    /// This panel always draws the T-7 and LA-29 icons, even with no planes of that type.
    pub(super) const ALWAYS_SHOW_VANILLA_CRAFTS: bool = true;
    /// This panel draws all three munition entries unconditionally.
    pub(super) const HIDE_ZERO_MUNITIONS: bool = false;
}

#[cfg(feature = "1_151")]
use v1_151 as imp;
#[cfg(not(feature = "1_151"))]
use v1_163 as imp;

/// Declares a typed wrapper around one game function at a fixed address.
macro_rules! game_fn {
    ($name:ident($($arg:ident: $ty:ty),* $(,)?) $(-> $ret:ty)? = $address:expr) => {
        #[inline]
        #[allow(clippy::too_many_arguments)]
        unsafe fn $name($($arg: $ty),*) $(-> $ret)? {
            let function: unsafe extern "C" fn($($ty),*) $(-> $ret)? =
                std::mem::transmute($address);
            // SAFETY: `$address` is this function's native entry point.
            unsafe { function($($arg),*) }
        }
    };
}

game_fn!(body_markers() = imp::BODY_MARKERS);
game_fn!(load_media(media: *const c_void, name: *const c_char) -> *mut SignSprite = imp::LOAD_MEDIA);
game_fn!(set_sprite_fields(sprite: *mut SignSprite, colour: u32, mode: i32) = imp::SET_SPRITE_FIELDS);
game_fn!(sprite_position(sprite: *mut SignSprite, x: f32, y: f32) = imp::SPRITE_POSITION);
game_fn!(sprite_render_ex(
    sprite: *mut SignSprite,
    x: f32,
    y: f32,
    angle: f32,
    scale_x: f32,
    scale_y: f32,
) = imp::SPRITE_RENDER_EX);
game_fn!(font_setup(name: *const c_char, scale: f32, arg: i32, colour: u32) -> *mut c_void = imp::FONT_SETUP);
game_fn!(font_set_colour(font: *mut c_void, colour: u32) = imp::FONT_SET_COLOR);
game_fn!(measure_string(font: *mut c_void, text: *const u8, arg: i32) -> f32 = imp::MEASURE_STRING);
game_fn!(draw_label(
    font: *mut c_void,
    x: f32,
    y: f32,
    arg: u32,
    text: *const u8,
    value: *mut f32,
    extra: *const c_void,
    offset_x: f32,
    offset_y: f32,
) -> i32 = imp::DRAW_LABEL);
game_fn!(draw_world_line(
    from: Vec2,
    to: Vec2,
    width: f32,
    colour: u32,
    blend: u32,
    mode: u8,
    arg_5: f32,
    arg_6: u32,
    arg_7: f32,
) = imp::DRAW_WORLD_LINE);
game_fn!(part_has_category(part: *mut Body, category: u32) -> bool = imp::PART_HAS_CATEGORY);

/// A near `CALL rel32` is five bytes.
const PANEL_CALL_LEN: usize = 5;

/// `Body` class code, the same value every serialised body carries.
const CODE_BODY: u64 = 15;
/// `Stats.m_category` bit that marks the aircraft category.
const CATEGORY_AIRCRAFT: u32 = 0x400;
/// Rounds per gun-ammo unit, the multiplier the game's own panel applies.
const ROUNDS_PER_GUN_AMMO: i32 = 20;

// The panel's own geometry, all of it the game's.
const PLAYER_X: f32 = 30.0;
const ENEMY_INSET: f32 = 400.0;
const EDGE_INSET: f32 = 30.0;
const LABEL_Y: f32 = 40.0;
const ICON_Y: f32 = 75.0;
const CRAFTS_CAPTION_Y: f32 = 107.0;
const LINE_Y: f32 = 130.0;
const MUNITION_CAPTION_Y: f32 = 132.0;
const MUNITION_LABEL_Y: f32 = 155.0;
const MUNITION_ICON_Y: f32 = 190.0;
const LINE_LENGTH: f32 = 240.0;
const LINE_WIDTH: f32 = 5.0;
/// `icon_x + 50`, the game's own advance between entries.
const ENTRY_ADVANCE: f32 = 50.0;
/// How far past the last icon the divider runs.
const DIVIDER_PAD: f32 = 8.0;
/// Three types per row, three rows.
const COLUMNS: usize = 3;
const MAX_ROWS: usize = 3;
const COLUMN_PITCH: f32 = 85.0;
const ROW_PITCH: f32 = 85.0;
/// Where the icon sits relative to its count: `label_x + text width + 35`.
const ICON_OFFSET: f32 = 35.0;
/// Art bigger than this is shrunk to fit; the game's own `sign_T7` is 58 x 73.
const ICON_MAX_WIDTH: f32 = 58.0;
const ICON_MAX_HEIGHT: f32 = 73.0;

const PLAYER_COLOR: u32 = 0xFF00_E4FF;
const ENEMY_COLOR: u32 = 0xFFA8_FC00;

const FONT_COUNT: &CStr = c"pollock_60";
const FONT_CAPTION: &CStr = c"dinpro_14_reg";

/// A 2D point by value: `Gfx_DrawWorldLine` takes two of them in `RCX` and `RDX`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Vec2 {
    x: f32,
    y: f32,
}

impl Vec2 {
    const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// The aircraft types of the `planes` section, installed once before the patch is prepared.
static AIRCRAFT_TYPES: OnceLock<HashSet<String>> = OnceLock::new();

/// What one side shows in the panel.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Totals {
    /// Craft oid -> planes of that type, in the order the panel draws them.
    crafts: Vec<(String, u32)>,
    bombs: i32,
    rockets: i32,
    aam: i32,
    /// Only the 1.163 panel has a gun entry, so 1.151 never reads this.
    #[cfg_attr(feature = "1_151", allow(dead_code))]
    gun: i32,
}

/// Replaces the battle CRAFTS / MUNITION panel so every aircraft in `planes` gets an icon.
///
/// # Safety
///
/// Installs a detour into the running game's `.text`; it must only be called from the mod loader's `init`, exactly like the other patches in this crate.
pub unsafe fn patch_plane_icons(
    session: &mut PatchSession,
    planes: &HashMap<EscadraString, ConfigPlane>,
) -> Result {
    let types: HashSet<String> = planes
        .keys()
        .map(|name| name.get_string().to_owned())
        .collect();
    let mut listed: Vec<&str> = types.iter().map(String::as_str).collect();
    listed.sort_unstable();
    let listed = if listed.is_empty() {
        "-".to_owned()
    } else {
        listed.join(", ")
    };
    log::info!("Plane icons: aircraft types from 'planes': {listed}");
    let _ = AIRCRAFT_TYPES.set(types);

    // SAFETY: the call site is one whole `CALL rel32` and the callback stays live for the process.
    unsafe {
        session.patch_call(
            imp::PANEL_CALL,
            PANEL_CALL_LEN,
            CallBridge {
                callback: draw_hook as *const (),
                incoming_stack: StackAlignment::Aligned16,
                flags: FlagPolicy::Preserve,
                keep_return: KeepReturn::Neither,
                before_call: &[],
                after_call: &[],
            },
        )?;
    }

    log::info!("Prepared plane icons rework (panel {:#x})", imp::PANEL);
    Ok(())
}

extern "C" fn draw_hook() {
    let _ = std::panic::catch_unwind(draw);
}

// ---------------------------------------------------------------------------------------------
// Aircraft types
// ---------------------------------------------------------------------------------------------

/// The live media manager that loads animations by name.
///
/// # Safety
///
/// The video task must have initialised the manager, which happens before any battle.
unsafe fn media_manager() -> *const c_void {
    // SAFETY: the game writes the manager pointer into this global at start-up.
    unsafe { *(imp::MEDIA_MANAGER as *const *const c_void) }
}

/// The game's frame width in pixels.
fn graphics_width() -> f32 {
    // SAFETY: the video task sets this before any battle HUD draw.
    (unsafe { *(imp::GRAPHICS_WIDTH as *const i32) }) as f32
}

/// The body's aircraft-logic record, read through the layout both versions share.
///
/// 1.163 types `Body::aircraft_logic` as [`AircraftLogic`], while 1.151 still stores it as a bare `*mut ISerializable`.
/// The record itself is identical, so both versions read the same type.
///
/// # Safety
///
/// `part` must be a live body of the current battle.
unsafe fn aircraft_logic(part: *mut Body) -> *mut AircraftLogic {
    // SAFETY: the field is a record the aircraft owns for as long as it exists.
    unsafe {
        #[cfg(feature = "1_151")]
        {
            (*part).aircraft_logic as *mut AircraftLogic
        }
        #[cfg(not(feature = "1_151"))]
        {
            (*part).aircraft_logic
        }
    }
}

/// Sums one side's roster, or `None` when that side has no roster at all.
///
/// This is the game's own rule: a part counts when its body carries the `Body` code and its `Stats.m_category` has the aircraft bit.
fn scan(roster_header: usize, types: &HashSet<String>) -> Option<Totals> {
    // SAFETY: the level scripts initialise this roster header before the battle HUD draws.
    let roster = unsafe { &*(roster_header as *const SentinelList<Link>) };
    if roster.length == 0 {
        return None;
    }

    let head = roster.head;
    let mut totals = Totals::default();
    let mut counts: Vec<(String, u32)> = Vec::new();

    // SAFETY: `head` is the sentinel of a live circular list, so its next pointer is a valid node.
    let mut node = unsafe { (*head).next };
    while node != head {
        // SAFETY: every non-sentinel node of this list holds a link to one part.
        let part = unsafe { (*node).value.target as *mut Body };
        // SAFETY: `part` is the linked body, or null for an empty entry.
        let is_aircraft = !part.is_null()
            && unsafe { (*part).base.base.base.code } == CODE_BODY
            && unsafe { part_has_category(part, CATEGORY_AIRCRAFT) };
        if is_aircraft {
            let oid = unsafe { (*part).oid.get_string() };
            match counts.iter_mut().find(|(name, _)| name.as_str() == oid) {
                Some((_, count)) => *count += 1,
                None => {
                    if types.contains(oid) {
                        counts.push((oid.to_owned(), 1));
                    }
                }
            }

            // SAFETY: the body owns its aircraft-logic record while the aircraft exists.
            let logic = unsafe { aircraft_logic(part) };
            if !logic.is_null() {
                // SAFETY: the record is live for the whole battle.
                let logic = unsafe { &*logic };
                // The panel counts list entries, and a list cannot hold more indices than the ammo table has rows.
                totals.bombs += logic.bomb_ammo_indices.length as i32;
                totals.rockets += logic.rocket_ammo_indices.length as i32;
                totals.aam += logic.missile_ammo_indices.length as i32;
                let rounds = logic.gun_load + logic.gun_reserve_ammo;
                totals.gun += rounds * ROUNDS_PER_GUN_AMMO;
            }
        }

        // SAFETY: the list is circular, so `next` is always a node of this list.
        node = unsafe { (*node).next };
    }

    if imp::ALWAYS_SHOW_VANILLA_CRAFTS {
        // 1.151 draws both vanilla icons unconditionally, so keep them even with zero planes.
        for vanilla in ["CRAFT_T7", "CRAFT_LA29"] {
            if types.contains(vanilla) && !counts.iter().any(|(name, _)| name == vanilla) {
                counts.push((vanilla.to_owned(), 0));
            }
        }
    }

    totals.crafts = order(counts);
    Some(totals)
}

/// T-7 first, LA-29 second, then everything else alphabetically so the row cannot reshuffle.
fn order(mut crafts: Vec<(String, u32)>) -> Vec<(String, u32)> {
    const VANILLA: [&str; 2] = ["CRAFT_T7", "CRAFT_LA29"];
    crafts.sort_by(|a, b| {
        let rank = |name: &str| {
            VANILLA
                .iter()
                .position(|vanilla| *vanilla == name)
                .unwrap_or(2)
        };
        rank(&a.0).cmp(&rank(&b.0)).then_with(|| a.0.cmp(&b.0))
    });
    crafts
}

/// `CRAFT_SB15` -> `sign_SB15`, the game's own naming for `sign_T7` and `sign_LA29`.
fn sign_name(oid: &str) -> String {
    match oid.strip_prefix("CRAFT_") {
        Some(stem) => format!("sign_{stem}"),
        None => format!("sign_{oid}"),
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

/// The animation handles loaded so far, keyed by animation name.
fn sprites() -> &'static Mutex<HashMap<String, usize>> {
    static SPRITES: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();
    SPRITES.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Loads a sign animation, or returns null when the media manager does not have it.
///
/// Handles are cached by animation name, so a missing icon is reported once instead of every frame.
fn sprite(name: &str) -> *mut SignSprite {
    let mut cache = sprites().lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(&handle) = cache.get(name) {
        return handle as *mut SignSprite;
    }

    let handle = match CString::new(name) {
        // SAFETY: the media manager is live and `requested` is NUL-terminated ASCII.
        Ok(requested) => unsafe { load_media(media_manager(), requested.as_ptr()) },
        Err(_) => {
            log::warn!("Plane icons: '{name}' is not a valid animation name");
            std::ptr::null_mut()
        }
    };

    if handle.is_null() {
        log::warn!("Plane icons: animation '{name}' is missing; its slot is drawn empty");
    } else {
        // SAFETY: a freshly loaded animation is this module's to configure, as it is the game's.
        unsafe { (*handle).blend_state = 0 };
    }

    cache.insert(name.to_owned(), handle as usize);
    handle
}

/// How wide the game draws `text` in this font.
fn measure(font: *mut c_void, text: &CStr) -> f32 {
    // SAFETY: the font was created this frame and `text` is NUL-terminated ASCII.
    unsafe { measure_string(font, text.as_ptr().cast(), 0) }.max(0.0)
}

/// The scale an icon is drawn at, and its drawn half width.
///
/// Art that already fits the pixel box is drawn at its own size.
/// Art larger than the box is shrunk to fit, and a zero, negative or NaN extent falls back to its own size.
fn icon_fit(sprite: *mut SignSprite) -> (f32, f32) {
    if sprite.is_null() {
        return (1.0, 0.0);
    }

    // SAFETY: the handle came from the media manager and is live for the whole battle.
    let (width, height) = unsafe { ((*sprite).extent_x, (*sprite).extent_y) };
    let fit = (ICON_MAX_WIDTH / width).min(ICON_MAX_HEIGHT / height);
    let scale = if fit > 0.0 && fit < 1.0 { fit } else { 1.0 };

    (scale, width * scale * 0.5)
}

fn draw_icon(sprite: *mut SignSprite, scale: f32, colour: u32, x: f32, y: f32) {
    if sprite.is_null() {
        return;
    }

    // SAFETY: the handle came from the media manager; this is the game's own tint call.
    unsafe { set_sprite_fields(sprite, colour, -1) };

    if (scale - 1.0).abs() < 1e-4 {
        // SAFETY: the game's own draw path for a sign sprite.
        unsafe { sprite_position(sprite, x, y) };
    } else {
        // SAFETY: the same quad, scaled about its cached hotspot.
        unsafe { sprite_render_ex(sprite, x, y, 0.0, scale, scale) };
    }
}

fn draw_text(font: *mut c_void, x: f32, y: f32, text: &CStr) {
    // SAFETY: the font was created this frame, the text is NUL-terminated ASCII, and the panel's 2D state is bound - the game's own call at this point of the frame.
    unsafe {
        draw_label(
            font,
            x,
            y,
            0,
            text.as_ptr().cast(),
            std::ptr::null_mut(),
            std::ptr::null(),
            0.0,
            0.0,
        );
    }
}

fn draw_divider(colour: u32, x: f32, y: f32, length: f32) {
    let from = Vec2::new(x, y);
    let to = Vec2::new(x + length, y);
    // SAFETY: the game's own call shape for this primitive: screen space, solid, 5 units wide.
    unsafe { draw_world_line(from, to, LINE_WIDTH, colour, 0, 1, 0.0, 1, 1.0) };
}

/// One entry of the panel, with its laid-out position.
struct Entry {
    text: CString,
    sprite: *mut SignSprite,
    scale: f32,
    half_width: f32,
    width: f32,
    label_x: f32,
    icon_x: f32,
}

/// Resolves one count and its icon before anything is drawn.
fn entry(count_font: *mut c_void, value: i32, sprite: *mut SignSprite) -> Entry {
    let text = CString::new(value.to_string()).expect("a decimal count has no interior NUL");
    let width = measure(count_font, &text);
    let (scale, half_width) = icon_fit(sprite);

    Entry {
        text,
        sprite,
        scale,
        half_width,
        width,
        label_x: 0.0,
        icon_x: 0.0,
    }
}

/// Where one entry sits in a row and where the next one starts.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Placement {
    label_x: f32,
    icon_x: f32,
    next_x: f32,
}

/// The game's own advance: the icon clears the count by [`ICON_OFFSET`], and the next label starts [`ENTRY_ADVANCE`] after the icon.
/// [`COLUMN_PITCH`] is a floor, so very narrow counts cannot pack two icons into one another.
fn placement(x: f32, width: f32) -> Placement {
    let icon_x = x + width + ICON_OFFSET;

    Placement {
        label_x: x,
        icon_x,
        next_x: (icon_x + ENTRY_ADVANCE).max(x + COLUMN_PITCH),
    }
}

/// Splits entries into rows of at most `columns` entries.
fn rows(entries: Vec<Entry>, columns: usize) -> Vec<Vec<Entry>> {
    let mut rows = Vec::new();
    let mut row = Vec::with_capacity(columns);

    for entry in entries {
        row.push(entry);
        if row.len() == columns {
            rows.push(std::mem::take(&mut row));
        }
    }
    if !row.is_empty() {
        rows.push(row);
    }

    rows
}

/// Positions every entry of every row and returns the widest right edge.
fn lay_out(rows: &mut [Vec<Entry>]) -> f32 {
    rows.iter_mut()
        .map(|row| lay_out_row(row))
        .fold(0.0, f32::max)
}

/// Positions one row and returns its right edge, divider padding included.
fn lay_out_row(row: &mut [Entry]) -> f32 {
    let mut x = 0.0;

    for entry in row.iter_mut() {
        let placed = placement(x, entry.width);
        entry.label_x = placed.label_x;
        entry.icon_x = placed.icon_x;
        x = placed.next_x;
    }

    row.iter()
        .map(|entry| entry.icon_x + entry.half_width)
        .fold(0.0, f32::max)
        + DIVIDER_PAD
}

/// A side's left edge: its anchor, pulled left when the content would leave the screen.
fn panel_x0(anchor: f32, max_right: f32, content_width: f32) -> f32 {
    (max_right - content_width).min(anchor)
}

fn draw_side(
    anchor: f32,
    max_right: f32,
    colour: u32,
    count_font: *mut c_void,
    caption_font: *mut c_void,
    totals: &Totals,
) {
    // SAFETY: both fonts were created this frame; the game recolours them the same way.
    unsafe {
        font_set_colour(count_font, colour);
        font_set_colour(caption_font, colour);
    }

    let visible = COLUMNS * MAX_ROWS;
    if totals.crafts.len() > visible {
        static WARNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if !WARNED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            log::warn!(
                "Plane icons: {} aircraft types are present but only {visible} fit ({COLUMNS} x {MAX_ROWS}); the rest are hidden",
                totals.crafts.len()
            );
        }
    }

    let craft_entries = totals
        .crafts
        .iter()
        .take(visible)
        .map(|(oid, count)| entry(count_font, *count as i32, sprite(&sign_name(oid))))
        .collect();
    let mut craft_rows = rows(craft_entries, COLUMNS);
    let craft_extent = lay_out(&mut craft_rows);

    let mut munition_entries = imp::MUNITIONS
        .iter()
        .filter_map(|(name, value)| {
            let count = value(totals);
            (count != 0 || !imp::HIDE_ZERO_MUNITIONS)
                .then(|| entry(count_font, count, sprite(name)))
        })
        .collect::<Vec<_>>();
    let munition_extent = lay_out_row(&mut munition_entries);

    let content_width = LINE_LENGTH.max(craft_extent).max(munition_extent);
    let x0 = panel_x0(anchor, max_right, content_width);
    let shift = craft_rows.len().saturating_sub(1) as f32 * ROW_PITCH;

    // Aircraft rows.
    for (row_index, row) in craft_rows.iter().enumerate() {
        let label_y = LABEL_Y + row_index as f32 * ROW_PITCH;
        let icon_y = ICON_Y + row_index as f32 * ROW_PITCH;

        for item in row {
            draw_text(count_font, x0 + item.label_x, label_y, &item.text);
            draw_icon(item.sprite, item.scale, colour, x0 + item.icon_x, icon_y);
        }
    }

    draw_text(caption_font, x0, CRAFTS_CAPTION_Y + shift, c"CRAFTS");
    draw_divider(colour, x0, LINE_Y + shift, content_width);
    draw_text(caption_font, x0, MUNITION_CAPTION_Y + shift, c"MUNITION");

    // Munitions row: always a single row, laid out from the same left edge.
    for item in &munition_entries {
        draw_text(
            count_font,
            x0 + item.label_x,
            MUNITION_LABEL_Y + shift,
            &item.text,
        );
        draw_icon(
            item.sprite,
            item.scale,
            colour,
            x0 + item.icon_x,
            MUNITION_ICON_Y + shift,
        );
    }
}

/// The whole panel: body markers first, as the game does, then both sides.
fn draw() {
    // SAFETY: the game calls this as the first statement of the function this hook replaces.
    unsafe { body_markers() };

    let Some(types) = AIRCRAFT_TYPES.get() else {
        return;
    };

    let player = scan(imp::PLAYER_ROSTER, types);
    let enemy = scan(imp::ENEMY_ROSTER, types);
    if player.is_none() && enemy.is_none() {
        // Neither side has a battle roster: the game draws nothing either.
        return;
    }

    // SAFETY: the game's own font creation, with the same names and scale.
    let count_font = unsafe { font_setup(FONT_COUNT.as_ptr(), 1.0, 0, ENEMY_COLOR) };
    // SAFETY: as above, with the caption's own font.
    let caption_font = unsafe { font_setup(FONT_CAPTION.as_ptr(), 1.0, 0, ENEMY_COLOR) };

    let width = graphics_width();

    if let Some(player) = &player {
        draw_side(
            PLAYER_X,
            width - EDGE_INSET,
            PLAYER_COLOR,
            count_font,
            caption_font,
            player,
        );
    }
    if let Some(enemy) = &enemy {
        draw_side(
            width - ENEMY_INSET,
            width - EDGE_INSET,
            ENEMY_COLOR,
            count_font,
            caption_font,
            enemy,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An entry without a game behind it, for the layout tests only.
    fn test_entry(width: f32, half_width: f32) -> Entry {
        Entry {
            text: CString::default(),
            sprite: std::ptr::null_mut(),
            scale: 1.0,
            half_width,
            width,
            label_x: 0.0,
            icon_x: 0.0,
        }
    }

    #[test]
    fn a_row_follows_the_game_advance() {
        let mut row = vec![
            test_entry(21.0, 29.0),
            test_entry(21.0, 29.0),
            test_entry(21.0, 29.0),
        ];
        lay_out_row(&mut row);

        assert_eq!(row[0].label_x, 0.0);
        assert_eq!(row[0].icon_x, 56.0);
        assert_eq!(row[1].label_x, 106.0);
        assert_eq!(row[1].icon_x, 162.0);
        assert_eq!(row[2].label_x, 212.0);
        assert_eq!(row[2].icon_x, 268.0);
    }

    #[test]
    fn a_narrow_count_keeps_the_column_pitch() {
        // A zero-width count would put the next label at +50; the floor holds it at +85.
        assert_eq!(placement(0.0, 0.0).next_x, COLUMN_PITCH);
        assert_eq!(placement(0.0, 21.0).next_x, 106.0);
    }

    #[test]
    fn the_row_extent_is_the_last_icon_edge() {
        let mut row = vec![test_entry(21.0, 29.0), test_entry(21.0, 29.0)];
        assert_eq!(lay_out_row(&mut row), 199.0);

        let mut narrow_icons = vec![test_entry(21.0, 29.0), test_entry(21.0, 24.0)];
        assert_eq!(lay_out_row(&mut narrow_icons), 194.0);
    }

    #[test]
    fn rows_break_after_the_column_count() {
        let entries = (0..4).map(|_| test_entry(21.0, 29.0)).collect::<Vec<_>>();
        let laid_out = rows(entries, COLUMNS);

        assert_eq!(laid_out.len(), 2);
        assert_eq!(laid_out[0].len(), COLUMNS);
        assert_eq!(laid_out[1].len(), 1);
        assert!(rows(Vec::new(), COLUMNS).is_empty());
    }

    #[test]
    fn the_enemy_panel_only_moves_left_when_it_has_to() {
        assert_eq!(panel_x0(1520.0, 1890.0, 240.0), 1520.0);
        assert_eq!(panel_x0(1520.0, 1890.0, 600.0), 1290.0);
        assert_eq!(panel_x0(30.0, 1890.0, 600.0), 30.0);
    }

    #[test]
    fn sign_names_follow_the_game() {
        assert_eq!(sign_name("CRAFT_T7"), "sign_T7");
        assert_eq!(sign_name("CRAFT_SB15"), "sign_SB15");
        assert_eq!(sign_name("MYPLANE"), "sign_MYPLANE");
    }

    #[test]
    fn vanilla_types_come_first_then_alphabetical() {
        let ordered = order(vec![
            ("CRAFT_SB15".to_owned(), 1),
            ("CRAFT_T7".to_owned(), 2),
            ("CRAFT_MB110".to_owned(), 3),
            ("CRAFT_LA29".to_owned(), 4),
        ]);
        assert_eq!(
            ordered
                .iter()
                .map(|(name, _)| name.as_str())
                .collect::<Vec<_>>(),
            ["CRAFT_T7", "CRAFT_LA29", "CRAFT_MB110", "CRAFT_SB15"]
        );
    }
}
