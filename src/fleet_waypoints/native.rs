//! Raw engine access for the strategic map and `Escadra` waypoints.
//!
//! Version-specific addresses live in `targets/`; the compile-time assertions there pin each
//! constant to the address read in that game build.

use std::mem::MaybeUninit;

use crate::fleet_waypoints::targets::*;

/// A game `Vec2` (two little-endian `f32`s, 8 bytes).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub(crate) const ZERO: Self = Self { x: 0.0, y: 0.0 };

    #[cfg(test)]
    pub(crate) const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub(crate) fn distance_sq(self, other: Self) -> f32 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        dx * dx + dy * dy
    }
}

// Escadra fields (identical offsets in Steam 1.163 and 1.151).
pub(crate) const ESCADRA_TARGET_POS: usize = 0x2d0;
pub(crate) const ESCADRA_WAYPOINTS: usize = 0x318;
pub(crate) const ESCADRA_WAYPOINTS_COUNT: usize = 0x320;
pub(crate) const ESCADRA_ALTITUDE_NEED: usize = 0x368;
pub(crate) const ESCADRA_ENGINES_ON: usize = 0x461;
pub(crate) const ESCADRA_VELOCITY_COEF: usize = 0x464;

// Native sentinel-list cell: next at +0, previous at +8, Vec2 payload at +0x10.
const CELL_SIZE: usize = 0x18;
const CELL_NEXT: usize = 0x00;
const CELL_PREV: usize = 0x08;
const CELL_DATA: usize = 0x10;

// Mark / map-object position.
pub(crate) const MAP_OBJECT_POSITION: usize = 0x150;

/// The map GUI element that was right-clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MapElement {
    Map,
    Location,
    Escadra,
    Craft,
    Missile,
}

const MAP_ELEMENT_NAMES: [(MapElement, &[u8]); 5] = [
    (MapElement::Map, b"MAP_MAP"),
    (MapElement::Location, b"MAP_LOCATION"),
    (MapElement::Escadra, b"MAP_ESCADRA"),
    (MapElement::Craft, b"MAP_CRAFT"),
    (MapElement::Missile, b"MAP_MISSILE"),
];

/// The selected player ship escadra (`PLAYER_ESCADRA`), or 0 when an aircraft group is selected.
pub(crate) fn player_escadra() -> usize {
    // SAFETY: fixed game global read.
    unsafe { *(PLAYER_ESCADRA as *const usize) }
}

pub(crate) fn ctrl_held() -> bool {
    // SAFETY: fixed game global byte set by `Input_HandleKeyDown` for VK_CONTROL.
    unsafe { *(CTRL_HELD as *const u8) != 0 }
}

/// True while the map is in ship-detaching or missile-targeting mode; those modes own RMB.
pub(crate) fn map_mode_blocks_orders() -> bool {
    // SAFETY: fixed game global bytes.
    unsafe { *(MAP_DETACH as *const u8) != 0 || *(MAP_TARGET_TOOL as *const u8) != 0 }
}

pub(crate) fn zoom_factor() -> f32 {
    // SAFETY: fixed game global int.
    unsafe {
        if *(MAP_ZOOM_MODE as *const i32) == 1 {
            1.3
        } else {
            1.0
        }
    }
}

/// Matches a GUI element identifier (`std::string` at `gui+0xa40`) against `expected`.
pub(crate) fn gui_name_matches(gui: usize, expected: &[u8]) -> bool {
    if gui == 0 {
        return false;
    }

    // SAFETY: a live GUI element keeps its identifier triple initialized; the heap threshold is
    // the MSVC `std::string` capacity >= 16 rule read in `GUI_HandleClick` / `GUI_ClickFunc`.
    unsafe {
        let length = *((gui + GUI_IDENTIFIER_LEN) as *const u64) as usize;
        if length != expected.len() {
            return false;
        }
        let capacity = *((gui + GUI_IDENTIFIER_CAP) as *const u64) as usize;
        let data = if capacity < 0x10 {
            (gui + GUI_IDENTIFIER) as *const u8
        } else {
            *((gui + GUI_IDENTIFIER) as *const usize) as *const u8
        };
        if data.is_null() {
            return false;
        }
        std::slice::from_raw_parts(data, length) == expected
    }
}

/// Identifies the right-clicked map element by its GUI identifier.
pub(crate) fn map_element(gui: usize) -> Option<MapElement> {
    MAP_ELEMENT_NAMES
        .iter()
        .find_map(|(element, name)| gui_name_matches(gui, name).then_some(*element))
}

/// Resolves the cursor body the same way the map click handler does for an empty-map click.
unsafe fn cursor_body() -> Option<usize> {
    match CURSOR_SOURCE {
        CursorSource::GlobalPointer(address) => {
            // SAFETY: fixed game global pointer to the cursor body.
            let cursor = unsafe { *(address as *const usize) };
            (cursor != 0).then_some(cursor)
        }
        CursorSource::FirstContext { begin, end, offset } => {
            // SAFETY: the input context vector is {begin, end}; each context holds the cursor body
            // at `offset` (1.151 reads the same fields before calling `get_screen_pos`).
            unsafe {
                let first = *(begin as *const usize);
                let last = *(end as *const usize);
                if first == 0 || last.wrapping_sub(first) < 8 {
                    return None;
                }
                let context = *(first as *const usize);
                if context == 0 {
                    return None;
                }
                let cursor = *((context + offset) as *const usize);
                (cursor != 0).then_some(cursor)
            }
        }
    }
}

/// The world point the click is aimed at.
pub(crate) unsafe fn click_world_point(gui: usize, element: MapElement) -> Option<Vec2> {
    match element {
        MapElement::Map => {
            // SAFETY: the cursor body is what `GUI_ClickFunc` passes to the same helper.
            let cursor = unsafe { cursor_body() }?;
            let mut point = MaybeUninit::<Vec2>::uninit();
            let get_screen_pos: unsafe extern "C" fn(usize, *mut Vec2, bool) -> *mut Vec2 =
                unsafe { std::mem::transmute(GET_SCREEN_POS) };
            let out = unsafe { get_screen_pos(cursor, point.as_mut_ptr(), true) };
            if out.is_null() {
                return None;
            }
            let point = unsafe { point.assume_init() };
            finite(point)
        }
        _ => {
            // SAFETY: map markers hold their linked Mark/Escadra/MapCraft/Location at the
            // version's GUI linked-node field, whose world position is `+0x150`.
            let linked = unsafe { *((gui + GUI_LINKED_NODE) as *const usize) };
            if linked == 0 {
                return None;
            }
            let point = unsafe { *((linked + MAP_OBJECT_POSITION) as *const Vec2) };
            finite(point)
        }
    }
}

fn finite(point: Vec2) -> Option<Vec2> {
    (point.x.is_finite() && point.y.is_finite()).then_some(point)
}

pub(crate) unsafe fn waypoint_list_head(fleet: usize) -> usize {
    // SAFETY: an `Escadra` owns an initialized sentinel list at `+0x318`.
    unsafe { *((fleet + ESCADRA_WAYPOINTS) as *const usize) }
}

pub(crate) unsafe fn waypoint_count(fleet: usize) -> usize {
    // SAFETY: count field of the same sentinel list.
    unsafe { *((fleet + ESCADRA_WAYPOINTS_COUNT) as *const u64) as usize }
}

/// Appends one waypoint node to the tail of `Escadra::waypoints` using the game's allocator.
pub(crate) unsafe fn push_waypoint(fleet: usize, point: Vec2) -> bool {
    let head = unsafe { waypoint_list_head(fleet) };
    if head == 0 {
        return false;
    }

    let new: unsafe extern "C" fn(usize) -> *mut u8 = unsafe { std::mem::transmute(GAME_NEW) };
    let node = unsafe { new(CELL_SIZE) };
    if node.is_null() {
        return false;
    }

    // SAFETY: list cell layout {next, prev, Vec2}; append before the sentinel.
    unsafe {
        let tail = *((head + CELL_PREV) as *const usize);
        *((node as usize + CELL_NEXT) as *mut usize) = head;
        *((node as usize + CELL_PREV) as *mut usize) = tail;
        *(tail as *mut usize) = node as usize;
        *((head + CELL_PREV) as *mut usize) = node as usize;
        *((node as usize + CELL_DATA) as *mut Vec2) = point;
        *((fleet + ESCADRA_WAYPOINTS_COUNT) as *mut u64) += 1;
    }
    true
}

/// Removes and frees the tail node (used to undo a just-pushed loop-closing point).
pub(crate) unsafe fn pop_tail_waypoint(fleet: usize) -> Option<Vec2> {
    let head = unsafe { waypoint_list_head(fleet) };
    if head == 0 {
        return None;
    }

    // SAFETY: list cell layout {next at +0, prev at +8, payload at +0x10}.
    unsafe {
        let tail = *((head + CELL_PREV) as *const usize);
        if tail == head || tail == 0 {
            return None;
        }
        let previous = *((tail + CELL_PREV) as *const usize);
        *(previous as *mut usize) = head;
        *((head + CELL_PREV) as *mut usize) = previous;

        let point = *((tail + CELL_DATA) as *const Vec2);
        let free: unsafe extern "C" fn(usize) = std::mem::transmute(GAME_FREE);
        free(tail);
        *((fleet + ESCADRA_WAYPOINTS_COUNT) as *mut u64) -= 1;
        Some(point)
    }
}

/// Clears the native waypoint list with the game's own list destructor.
pub(crate) unsafe fn clear_waypoints(fleet: usize) {
    let head = unsafe { waypoint_list_head(fleet) };
    if head == 0 {
        return;
    }
    let clear: unsafe extern "C" fn(usize) = unsafe { std::mem::transmute(LL_CLEAR_FREE_CELLS) };
    unsafe { clear(fleet + ESCADRA_WAYPOINTS) };
}

/// Copies up to `out.len()` queued waypoints in head-to-tail order; returns the copied count.
pub(crate) unsafe fn read_waypoints_into(fleet: usize, out: &mut [Vec2]) -> usize {
    let head = unsafe { waypoint_list_head(fleet) };
    if head == 0 || out.is_empty() {
        return 0;
    }

    // SAFETY: walk the circular list from `head->next` until `head`; cap by `out.len()`.
    unsafe {
        let mut node = *(head as *const usize);
        let mut count = 0usize;
        while node != head && node != 0 && count < out.len() {
            out[count] = *((node + CELL_DATA) as *const Vec2);
            count += 1;
            let next = *(node as *const usize);
            if next == node {
                break;
            }
            node = next;
        }
        count
    }
}

/// Applies the vanilla map-order takeoff state and points `targetPos` at the queue head.
pub(crate) unsafe fn activate_fleet_order(fleet: usize) {
    let head = unsafe { waypoint_list_head(fleet) };
    if head != 0 {
        // SAFETY: first node data is the next waypoint while the queue is non-empty.
        unsafe {
            let first = *(head as *const usize);
            if first != head && first != 0 {
                let point = *((first + CELL_DATA) as *const Vec2);
                *((fleet + ESCADRA_TARGET_POS) as *mut Vec2) = point;
            }
        }
    }

    // SAFETY: these are the four fields every vanilla player-map order writes.
    unsafe {
        *((fleet + ESCADRA_ENGINES_ON) as *mut u8) = 1;
        *((fleet + ESCADRA_ALTITUDE_NEED) as *mut f32) = 9000.0;
        if *((fleet + ESCADRA_VELOCITY_COEF) as *const f32) == 0.0 {
            let find: unsafe extern "C" fn(*const u8) -> usize =
                std::mem::transmute(FIND_GUI_ELEMENT);
            let slider = find(b"MAPMODE_THRUST_SLIDER\0".as_ptr());
            if slider != 0 {
                let vtable = *(slider as *const usize);
                let slot = (vtable + VTABLE_SLOT_SET_VALUE_AND_TEXT) as *const usize;
                let set_value: unsafe extern "C" fn(usize, f32) = std::mem::transmute(*slot);
                set_value(slider, 0.0);
            }
            *((fleet + ESCADRA_VELOCITY_COEF) as *mut f32) = 1.0;
        }
    }
}

/// Projects one world point the same way `displayLables` and `displayAircraftStrategicMap` do.
pub(crate) unsafe fn project_world_point(point: Vec2, zoom: f32) -> Vec2 {
    let mut screen = point;
    let project: unsafe extern "C" fn(*mut Vec2, bool, f32) =
        unsafe { std::mem::transmute(VEC2_WORLD_TO_SCREEN) };
    unsafe { project(&mut screen, false, zoom) };

    let floor: unsafe extern "C" fn(*mut Vec2) = unsafe { std::mem::transmute(VEC2_FLOOR_IF_GRID) };
    unsafe { floor(&mut screen) };
    screen
}

/// Draws one line in the map's screen-space colour/width form.
pub(crate) unsafe fn draw_map_line(from: Vec2, to: Vec2, width: f32, colour: u32) {
    type DrawWorldLine = unsafe extern "C" fn(Vec2, Vec2, f32, u32, u32, u8, f32, u32, f32);
    let draw: DrawWorldLine = unsafe { std::mem::transmute(GFX_DRAW_WORLD_LINE) };
    // Matches `displayLables`/`displayAircraftStrategicMap`: style 3, alreadyScreen = 1.
    unsafe { draw(from, to, width, colour, 3, 1, 0.0, 1, 1.0) };
}
