//! Steam 1.163 addresses and stolen instruction bytes.

use super::CursorSource;

pub(crate) const VERSION_LABEL: &str = "Steam 1.163";

// Game globals.
pub(crate) const PLAYER_ESCADRA: usize = 0x1_43a1_3eb0;
pub(crate) const CTRL_HELD: usize = 0x1_439e_92c9;
pub(crate) const MAP_DETACH: usize = 0x1_47fc_6fd6;
pub(crate) const MAP_TARGET_TOOL: usize = 0x1_47fc_6fd7;
pub(crate) const MAP_ZOOM_MODE: usize = 0x1_403c_11cc;
pub(crate) const CURSOR_SOURCE: CursorSource = CursorSource::GlobalPointer(0x1_403c_0d40);

// Game functions.
pub(crate) const GAME_NEW: usize = 0x1_4033_4094;
pub(crate) const GAME_FREE: usize = 0x1_4033_40d0;
pub(crate) const LL_CLEAR_FREE_CELLS: usize = 0x1_400a_3180;
pub(crate) const GET_SCREEN_POS: usize = 0x1_4004_8930;
pub(crate) const FIND_GUI_ELEMENT: usize = 0x1_401a_9170;
pub(crate) const VEC2_WORLD_TO_SCREEN: usize = 0x1_401a_dfc0;
pub(crate) const VEC2_FLOOR_IF_GRID: usize = 0x1_402e_51c0;
pub(crate) const GFX_DRAW_WORLD_LINE: usize = 0x1_4024_8ba0;

// GUI fields.
pub(crate) const GUI_IDENTIFIER: usize = 0xa40;
pub(crate) const GUI_IDENTIFIER_LEN: usize = 0xa50;
pub(crate) const GUI_IDENTIFIER_CAP: usize = 0xa58;
pub(crate) const GUI_LINKED_NODE: usize = 0xbc0;
pub(crate) const VTABLE_SLOT_SET_VALUE_AND_TEXT: usize = 0x2f0;

// Hook sites and stolen bytes.
pub(crate) const CLICK_ENTRY: usize = 0x1_4012_f120;
pub(crate) const CLICK_STOLEN: [u8; 26] = [
    0x40, 0x55, 0x53, 0x56, 0x57, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57, 0x48, 0x8d, 0xac,
    0x24, 0xf8, 0xd3, 0xff, 0xff, 0xb8, 0x08, 0x2d, 0x00, 0x00,
];
pub(crate) const CLICK_CONTINUATION: usize = 0x1_4012_f13a;
pub(crate) const CLICK_CALL_SITE: usize = 0x1_4012_d168;
pub(crate) const CLICK_CALL_STOLEN: [u8; 5] = [0xe8, 0xb3, 0x1f, 0x00, 0x00];

pub(crate) const DISPLAY_SITE: usize = 0x1_4010_ab6c;
pub(crate) const DISPLAY_STOLEN: [u8; 9] = [0xf2, 0x41, 0x0f, 0x10, 0x85, 0xd0, 0x02, 0x00, 0x00];
pub(crate) const DISPLAY_CONTINUATION: usize = 0x1_4010_ab75;
/// `MOV RCX,R13`.
pub(crate) const DISPLAY_ARGUMENT_SETUP: [u8; 3] = [0x4c, 0x89, 0xe9];

pub(crate) const POP_COUNT_SITE: usize = 0x1_4011_2c26;
pub(crate) const POP_COUNT_STOLEN: [u8; 7] = [0x48, 0x8b, 0x86, 0x20, 0x03, 0x00, 0x00];
pub(crate) const POP_COUNT_CONTINUATION: usize = 0x1_4011_2c2d;

pub(crate) const POP_REACH_SITE: usize = 0x1_4011_36a7;
pub(crate) const POP_REACH_STOLEN: [u8; 8] = [0x48, 0x83, 0xbe, 0x20, 0x03, 0x00, 0x00, 0x00];
pub(crate) const POP_REACH_CONTINUATION: usize = 0x1_4011_36af;

pub(crate) const DESTRUCTOR_SITE: usize = 0x1_400e_4cd0;
pub(crate) const DESTRUCTOR_STOLEN: [u8; 5] = [0x48, 0x89, 0x5c, 0x24, 0x08];
pub(crate) const DESTRUCTOR_CONTINUATION: usize = 0x1_400e_4cd5;

pub(crate) const NO_DEST_SITE: usize = 0x1_4011_37be;
pub(crate) const NO_DEST_STOLEN: [u8; 8] = [0x48, 0x83, 0xbe, 0xe0, 0x02, 0x00, 0x00, 0x00];
pub(crate) const NO_DEST_CONTINUATION: usize = 0x1_4011_37c6;
pub(crate) const NO_DEST_SKIP: usize = 0x1_4011_3806;

const _: () = assert!(PLAYER_ESCADRA == 0x143a13eb0);
const _: () = assert!(CTRL_HELD == 0x1439e92c9);
const _: () = assert!(MAP_DETACH == 0x147fc6fd6);
const _: () = assert!(MAP_TARGET_TOOL == 0x147fc6fd7);
const _: () = assert!(MAP_ZOOM_MODE == 0x1403c11cc);
const _: () = assert!(GAME_NEW == 0x140334094);
const _: () = assert!(GAME_FREE == 0x1403340d0);
const _: () = assert!(LL_CLEAR_FREE_CELLS == 0x1400a3180);
const _: () = assert!(GET_SCREEN_POS == 0x140048930);
const _: () = assert!(FIND_GUI_ELEMENT == 0x1401a9170);
const _: () = assert!(VEC2_WORLD_TO_SCREEN == 0x1401adfc0);
const _: () = assert!(VEC2_FLOOR_IF_GRID == 0x1402e51c0);
const _: () = assert!(GFX_DRAW_WORLD_LINE == 0x140248ba0);
const _: () = assert!(CLICK_ENTRY == 0x14012f120);
const _: () = assert!(CLICK_CONTINUATION == 0x14012f13a);
const _: () = assert!(CLICK_CALL_SITE == 0x14012d168);
const _: () = assert!(DISPLAY_SITE == 0x14010ab6c);
const _: () = assert!(DISPLAY_CONTINUATION == 0x14010ab75);
const _: () = assert!(POP_COUNT_SITE == 0x140112c26);
const _: () = assert!(POP_COUNT_CONTINUATION == 0x140112c2d);
const _: () = assert!(POP_REACH_SITE == 0x1401136a7);
const _: () = assert!(POP_REACH_CONTINUATION == 0x1401136af);
const _: () = assert!(DESTRUCTOR_SITE == 0x1400e4cd0);
const _: () = assert!(DESTRUCTOR_CONTINUATION == 0x1400e4cd5);
const _: () = assert!(NO_DEST_SITE == 0x1401137be);
const _: () = assert!(NO_DEST_CONTINUATION == 0x1401137c6);
const _: () = assert!(NO_DEST_SKIP == 0x140113806);
