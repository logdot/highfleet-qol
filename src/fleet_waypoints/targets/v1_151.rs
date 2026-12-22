//! Steam 1.151 addresses and stolen instruction bytes.

use super::CursorSource;

pub(crate) const VERSION_LABEL: &str = "Steam 1.151";

// Game globals.
pub(crate) const PLAYER_ESCADRA: usize = 0x1_4394_2990;
pub(crate) const CTRL_HELD: usize = 0x1_4391_db77;
pub(crate) const MAP_DETACH: usize = 0x1_47ee_d9b0;
pub(crate) const MAP_TARGET_TOOL: usize = 0x1_47ee_d9b1;
pub(crate) const MAP_ZOOM_MODE: usize = 0x1_4039_115c;
/// `CURSOR_LINK` is resolved through the first context: `context + 8`.
pub(crate) const CURSOR_SOURCE: CursorSource = CursorSource::FirstContext {
    begin: 0x1_4391_dbe8,
    end: 0x1_4391_dbf0,
    offset: 0x08,
};

// Game functions.
pub(crate) const GAME_NEW: usize = 0x1_4030_9078;
pub(crate) const GAME_FREE: usize = 0x1_4030_90b4;
pub(crate) const LL_CLEAR_FREE_CELLS: usize = 0x1_4009_f430;
pub(crate) const GET_SCREEN_POS: usize = 0x1_4004_65e0;
pub(crate) const FIND_GUI_ELEMENT: usize = 0x1_4019_9890;
pub(crate) const VEC2_WORLD_TO_SCREEN: usize = 0x1_4019_e6e0;
pub(crate) const VEC2_FLOOR_IF_GRID: usize = 0x1_402b_9cc0;
pub(crate) const GFX_DRAW_WORLD_LINE: usize = 0x1_4022_79a0;

// GUI fields (1.151 GUI is 0x38 bytes shorter than 1.163).
pub(crate) const GUI_IDENTIFIER: usize = 0xa08;
pub(crate) const GUI_IDENTIFIER_LEN: usize = 0xa18;
pub(crate) const GUI_IDENTIFIER_CAP: usize = 0xa20;
pub(crate) const GUI_LINKED_NODE: usize = 0xb88;
pub(crate) const VTABLE_SLOT_SET_VALUE_AND_TEXT: usize = 0x2e8;

// Hook sites and stolen bytes.
pub(crate) const CLICK_ENTRY: usize = 0x1_4012_61d0;
pub(crate) const CLICK_STOLEN: [u8; 26] = [
    0x40, 0x55, 0x53, 0x56, 0x57, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57, 0x48, 0x8d, 0xac,
    0x24, 0x68, 0xd9, 0xff, 0xff, 0xb8, 0x98, 0x27, 0x00, 0x00,
];
pub(crate) const CLICK_CONTINUATION: usize = 0x1_4012_61ea;
pub(crate) const CLICK_CALL_SITE: usize = 0x1_4012_4415;
pub(crate) const CLICK_CALL_STOLEN: [u8; 5] = [0xe8, 0xb6, 0x1d, 0x00, 0x00];

pub(crate) const DISPLAY_SITE: usize = 0x1_4010_51f8;
pub(crate) const DISPLAY_STOLEN: [u8; 9] = [0xf2, 0x41, 0x0f, 0x10, 0x87, 0xd0, 0x02, 0x00, 0x00];
pub(crate) const DISPLAY_CONTINUATION: usize = 0x1_4010_5201;
/// `MOV RCX,R15`.
pub(crate) const DISPLAY_ARGUMENT_SETUP: [u8; 3] = [0x4c, 0x89, 0xf9];

pub(crate) const POP_COUNT_SITE: usize = 0x1_4010_cfd6;
pub(crate) const POP_COUNT_STOLEN: [u8; 7] = [0x48, 0x8b, 0x86, 0x20, 0x03, 0x00, 0x00];
pub(crate) const POP_COUNT_CONTINUATION: usize = 0x1_4010_cfdd;

pub(crate) const POP_REACH_SITE: usize = 0x1_4010_da4f;
pub(crate) const POP_REACH_STOLEN: [u8; 8] = [0x48, 0x83, 0xbe, 0x20, 0x03, 0x00, 0x00, 0x00];
pub(crate) const POP_REACH_CONTINUATION: usize = 0x1_4010_da57;

pub(crate) const DESTRUCTOR_SITE: usize = 0x1_400d_f670;
pub(crate) const DESTRUCTOR_STOLEN: [u8; 5] = [0x48, 0x89, 0x5c, 0x24, 0x08];
pub(crate) const DESTRUCTOR_CONTINUATION: usize = 0x1_400d_f675;

pub(crate) const NO_DEST_SITE: usize = 0x1_4010_db60;
pub(crate) const NO_DEST_STOLEN: [u8; 8] = [0x48, 0x83, 0xbe, 0xe0, 0x02, 0x00, 0x00, 0x00];
pub(crate) const NO_DEST_CONTINUATION: usize = 0x1_4010_db68;
pub(crate) const NO_DEST_SKIP: usize = 0x1_4010_dba8;

const _: () = assert!(PLAYER_ESCADRA == 0x143942990);
const _: () = assert!(CTRL_HELD == 0x14391db77);
const _: () = assert!(MAP_DETACH == 0x147eed9b0);
const _: () = assert!(MAP_TARGET_TOOL == 0x147eed9b1);
const _: () = assert!(MAP_ZOOM_MODE == 0x14039115c);
const _: () = assert!(GAME_NEW == 0x140309078);
const _: () = assert!(GAME_FREE == 0x1403090b4);
const _: () = assert!(LL_CLEAR_FREE_CELLS == 0x14009f430);
const _: () = assert!(GET_SCREEN_POS == 0x1400465e0);
const _: () = assert!(FIND_GUI_ELEMENT == 0x140199890);
const _: () = assert!(VEC2_WORLD_TO_SCREEN == 0x14019e6e0);
const _: () = assert!(VEC2_FLOOR_IF_GRID == 0x1402b9cc0);
const _: () = assert!(GFX_DRAW_WORLD_LINE == 0x1402279a0);
const _: () = assert!(CLICK_ENTRY == 0x1401261d0);
const _: () = assert!(CLICK_CONTINUATION == 0x1401261ea);
const _: () = assert!(CLICK_CALL_SITE == 0x140124415);
const _: () = assert!(DISPLAY_SITE == 0x1401051f8);
const _: () = assert!(DISPLAY_CONTINUATION == 0x140105201);
const _: () = assert!(POP_COUNT_SITE == 0x14010cfd6);
const _: () = assert!(POP_COUNT_CONTINUATION == 0x14010cfdd);
const _: () = assert!(POP_REACH_SITE == 0x14010da4f);
const _: () = assert!(POP_REACH_CONTINUATION == 0x14010da57);
const _: () = assert!(DESTRUCTOR_SITE == 0x1400df670);
const _: () = assert!(DESTRUCTOR_CONTINUATION == 0x1400df675);
const _: () = assert!(NO_DEST_SITE == 0x14010db60);
const _: () = assert!(NO_DEST_CONTINUATION == 0x14010db68);
const _: () = assert!(NO_DEST_SKIP == 0x14010dba8);
