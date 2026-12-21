//! Custom part menus: shop bars that open a list of configured parts.
//!
//! Vanilla city shops sell a handful of resource bars and push every part without a resource into the shop as its own row.
//! This module adds a bar with its own stock whose flyout is built from a private library node.
//! A menu configured on a vanilla resource bar (`ITEM_HULL`, `ITEM_ARMOR`, `ITEM_FUEL`, `ITEM_AMMO` or `ITEM_LEG`) keeps the game's own bar and builds a private library from the current vanilla library plus the configured parts.
//!
//! # Hooks
//!
//! `inject_menus` runs from the shop-generation hook in [`crate::parts`] and pushes one bar per matching rule into the city shop node, or records whether a vanilla-bar extension is active in that city.
//! `hover` is a shared GUI host hover callback (or a direct hover-entry detour when no v2 host exists) that builds the native `ObjectList` flyout from the menu node.
//! `Shipworks_BuyPart` is detoured so replacement purchases also search the built menu library nodes, like the vanilla resource libraries.
//! The `PreLoadLibraries` call in `initGame` is wrapped so that, after the libraries are loaded, the custom resource ids are named after their menu bars.
//! `Stats.m_resources` is left untouched: the configured parts' native `m_resources` entries in `OL.seria` decide what a purchase spends.

use std::{
    collections::{HashMap, HashSet},
    ffi::{c_char, c_void, CStr, CString},
    mem::{offset_of, size_of},
    sync::{
        atomic::{AtomicUsize, Ordering},
        OnceLock,
    },
    time::Instant,
};

use highfleet::allocator;
use highfleet::general::{EscadraString, Link, Node};
use highfleet::v1_163::{Body, Gui, PartStats};
use patchy::{CallBridge, FlagPolicy, KeepReturn, PatchSession, StackAlignment, Trampoline};

use crate::{
    config::{PartMenuConfig, PartMenuResource},
    gui_hooks,
    parts::{ALL_PARTS, CURRENT_LOCATION, DEFINE_PART, SHOP_NODE_OFFSET},
    rng,
};

#[cfg(not(feature = "1_151"))]
mod addresses {
    /// `Node::Node`.
    pub const NODE_CONSTRUCTOR: usize = 0x14027f200;

    /// `FindGuiElement(name)`; active elements only.
    pub const FIND_GUI_ELEMENT: usize = 0x1401a9170;
    /// `Node_GetWorldPosition(node, out)`.
    pub const NODE_GET_WORLD_POSITION: usize = 0x140048b60;
    /// `ObjectList::ObjectList_Constructor`; the allocation is `OBJECT_LIST_SIZE` bytes.
    pub const OBJECT_LIST_CONSTRUCTOR: usize = 0x14012b0d0;
    /// `EscadraString` assignment helper used by the native bottom-menu builder.
    pub const COPY_STRING: usize = 0x1400056e0;
    /// `SetLink(link, node)`.
    pub const SET_LINK: usize = 0x140194de0;
    /// `Level_m_world`; the GUI root every screen element is attached to.
    pub const LEVEL_WORLD_PTR: usize = 0x147fc6f88;

    /// `PLAYER_ESCADRA_`; its `+0x520` node is the player's part inventory.
    pub const PLAYER_ESCADRA: usize = 0x143a13eb0;

    /// Runtime resource table: `EscadraName` records, stride `0x40`.
    pub const RESOURCE_TABLE: usize = 0x143a13f10;
    /// `GetStats(part_index)`.
    pub const GET_STATS: usize = 0x140281e00;

    /// `PreLoadLibraries`, called from `initGame`; loads `parts.seria` and the `Ships` designs
    /// after `PrepareMainLoop` has loaded `OL.seria` and the resource name table.
    pub const PRELOAD_LIBRARIES: usize = 0x140233710;
    /// The five-byte `CALL PreLoadLibraries` in `initGame`.
    pub const PRELOAD_CALL_SITE: usize = 0x1401a9538;

    /// `Shipworks_BuyPart(partId, count, force, libraries, shopNode)`; searches part libraries
    /// and buys the first matching body through `Shop_BuyPart`.
    pub const SHIPWORKS_BUY_PART: usize = 0x140221700;
    /// The first whole instruction of `Shipworks_BuyPart`: `MOV [RSP+8], RBX`.
    pub const SHIPWORKS_BUY_PART_STOLEN: [u8; 5] = [0x48, 0x89, 0x5c, 0x24, 0x08];
    /// Continuation after the stolen prologue instruction.
    pub const SHIPWORKS_BUY_PART_RESUME: usize = 0x140221705;

    /// `EditorLibraryHull`; the global holding the vanilla hull library node.
    pub const EDITOR_LIBRARY_HULL: usize = 0x1403bd400;
    /// `EditorLibraryArmor`; the global holding the vanilla armor library node.
    pub const EDITOR_LIBRARY_ARMOR: usize = 0x1403bd418;
    /// `EditorLibraryFuel`; the global holding the vanilla fuel library node.
    pub const EDITOR_LIBRARY_FUEL: usize = 0x1403bd430;
    /// `EditorLibraryAmmo`; the global holding the vanilla ammo library node.
    pub const EDITOR_LIBRARY_AMMO: usize = 0x1403bd448;
    /// `LegLibrary`; the global holding the vanilla leg library node.
    pub const EDITOR_LIBRARY_LEG: usize = 0x1403bd460;
}

#[cfg(not(feature = "1_151"))]
use addresses::*;

/// `PLAYER_ESCADRA + part inventory node`.
const PLAYER_INVENTORY_OFFSET: usize = 0x520;

/// Class code of a serialized `Body`.
const CODE_BODY: u64 = 15;

/// `IObject::code` mask and value of an `ObjectList` node.
const CODE_OBJECTLIST: u64 = 0x44_000f;

/// Native `ObjectList` allocation size.
const OBJECT_LIST_SIZE: usize = 0xf18;
/// `ObjectList.linkedObject` (`Link`); native bottom-menu builder reads the row's link target from here.
const OBJECT_LIST_LINKED_OBJECT_OFFSET: usize = size_of::<Gui>() + size_of::<Link>();
/// `ObjectList` virtual slot that initializes the panel shell, its cells and its slider.
const OBJECT_LIST_INIT_SLOT: usize = 0x358;
/// `ObjectList` virtual slot that links the source library node and refreshes the list.
const OBJECT_LIST_SET_LIBRARY_SLOT: usize = 0x360;
/// `ObjectList` virtual slot that links the target object (the shop or inventory node).
const OBJECT_LIST_SET_LINKED_OBJECT_SLOT: usize = 0x368;
/// `Gui` virtual slot that loads the element's media.
const GUI_LOAD_SLOT: usize = 0x88;
/// `Node` virtual slot that removes an element from the GUI registry.
const NODE_KILL_SLOT: usize = 0x48;
/// `Node` virtual slot that attaches a child element.
const NODE_ADD_CHILD_SLOT: usize = 0x50;

/// Byte offset of the original-body thunk in the `Shipworks_BuyPart` detour trampoline.
const SHIPWORKS_BUY_PART_THUNK_OFFSET: usize = 31;

/// Original-body thunk of `Shipworks_BuyPart`, set when the detour is staged.
static ORIGINAL_SHIPWORKS_BUY_PART: AtomicUsize = AtomicUsize::new(0);

/// First and last unused ids in the game's resource table.
const FIRST_CUSTOM_RESOURCE: u32 = 61;
const LAST_CUSTOM_RESOURCE: u32 = 98;

unsafe fn as_body(pointer: usize) -> &'static mut Body {
    &mut *(pointer as *mut Body)
}

unsafe fn as_node(pointer: usize) -> &'static mut Node {
    &mut *(pointer as *mut Node)
}

/// A part clone in a no-gating menu still needs a large count because the money
/// path decrements the clone.
const UNLIMITED_COUNT: i32 = i32::MAX;

type NodeConstructorFn = unsafe extern "C" fn(usize) -> usize;
type DefinePartFn = unsafe extern "C" fn(usize, *const c_char, usize, i32) -> usize;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Resource {
    Vanilla(u32),
    Custom(u32),
    None,
}

impl Resource {
    /// The native `m_resources` id this menu consumes, or `None` for a money-only menu.
    fn gating_id(self) -> Option<u32> {
        match self {
            Self::Vanilla(id) | Self::Custom(id) => Some(id),
            Self::None => None,
        }
    }
}

struct RuntimePart {
    oid: String,
    cstr: CString,
}

struct RuntimeRule {
    probability: f32,
    min: u32,
    max: u32,
    city_types: Vec<u32>,
}

struct RuntimeMenu {
    bar: String,
    bar_cstr: CString,
    parts: Vec<RuntimePart>,
    resource: Resource,
    rules: Vec<RuntimeRule>,
    /// The private library node, built on first use.
    node: MenuNode,
    /// Global slot of the vanilla editor library when this menu extends an existing resource bar.
    vanilla_library_slot: Option<usize>,
    /// `CURRENT_LOCATION` pointers of cities where this menu's rule rolled active.
    active_cities: HashSet<usize>,
}

/// State of a menu's private library node.
enum MenuNode {
    /// Not built yet.
    Pending,
    /// Built node address.
    Built(usize),
    /// The menu cannot be offered (a bad resource id or no usable part).
    ///
    /// Cached so a broken menu is not retried on every shop.
    Unusable,
}

static mut MENUS: Vec<RuntimeMenu> = Vec::new();

/// When the hooks were prepared, for the `PreLoadLibraries` startup-delay timing log.
static PREPARED_AT: OnceLock<Instant> = OnceLock::new();

fn menus() -> &'static mut Vec<RuntimeMenu> {
    // SAFETY: every access happens on the game's main thread, from the same hooks that own the state.
    // The vector is written once during init.
    unsafe { &mut *std::ptr::addr_of_mut!(MENUS) }
}

/// Prepares the hooks for the configured part menus.
///
/// # Safety
///
/// Must be called during mod init, after the game's image has been loaded and
/// before the first shop or shipworks screen is opened.
pub(crate) unsafe fn prepare(
    session: &mut PatchSession,
    configs: &[PartMenuConfig],
) -> Result<(), String> {
    // The shared GUI host must be able to call our hover callback before a menu can spawn a bar.
    // When another host is installed QoL skips its own host installation, so part menus are
    // disabled instead of spawning bars with no flyout.
    if !gui_hooks::hover_available() {
        log::warn!("Part menus: shared GUI hover is unavailable; part menus disabled");
        return Ok(());
    }

    let runtime = build_runtime(configs);
    if runtime.is_empty() {
        log::warn!("Part menus: no usable menus configured, skipping the hooks");
        return Ok(());
    }

    log::info!("Part menus: {} menu(s) configured", runtime.len());
    for menu in &runtime {
        log::info!(
            "Part menus: \"{}\": {} part(s), resource {}, {} rule(s)",
            menu.bar,
            menu.parts.len(),
            match menu.resource {
                Resource::Vanilla(id) => format!("vanilla id {id}"),
                Resource::Custom(id) => format!("custom id {id}"),
                Resource::None => "none".to_string(),
            },
            menu.rules.len()
        );
    }

    rng::seed();

    *menus() = runtime;

    // Name the custom resources after the game has loaded `OL.seria` and `parts.seria` in
    // `PreLoadLibraries`, then report what each configured part's native `m_resources` says.
    // SAFETY: `PRELOAD_CALL_SITE` is the five-byte `CALL PreLoadLibraries` in `initGame`.
    let bridge = CallBridge {
        callback: on_preload_libraries as *const (),
        incoming_stack: StackAlignment::Aligned16,
        flags: FlagPolicy::Preserve,
        keep_return: KeepReturn::Rax,
        before_call: &[],
        after_call: &[],
    };
    unsafe { session.patch_call(PRELOAD_CALL_SITE, 5, bridge) }
        .map_err(|error| format!("PreLoadLibraries hook not prepared: {error}"))?;

    unsafe { stage_buy_part_hook(session) }?;

    let _ = PREPARED_AT.set(Instant::now());
    log::info!("Part menus enabled");

    Ok(())
}

/// Replacement for the `CALL PreLoadLibraries` in `initGame`.
///
/// Runs the game's loader first, then names the custom resources and validates the configured
/// parts' native `m_resources`, and returns the loader's own bool result.
unsafe extern "C" fn on_preload_libraries() -> u8 {
    if let Some(prepared_at) = PREPARED_AT.get() {
        log::info!(
            "Part menus: PreLoadLibraries hook entered {:?} after part menus prepare",
            prepared_at.elapsed()
        );
    }

    let preload: unsafe extern "C" fn() -> u8 = unsafe { std::mem::transmute(PRELOAD_LIBRARIES) };
    let started = Instant::now();
    let result = unsafe { preload() };
    log::info!(
        "Part menus: PreLoadLibraries took {:?} (result {result})",
        started.elapsed()
    );

    if result != 0 {
        let applied = Instant::now();
        unsafe { apply_resource_names() };
        log::info!(
            "Part menus: resource names and validation took {:?}",
            applied.elapsed()
        );
    } else {
        log::warn!("Part menus: PreLoadLibraries failed; custom resource names not applied");
    }
    result
}

/// Native library vector view passed to `Shipworks_BuyPart`.
#[repr(C)]
struct LibraryList {
    begin: *const usize,
    end: *const usize,
    capacity_end: *const usize,
}

/// Machine code for the `Shipworks_BuyPart` detour and its original-body thunk.
fn buy_part_trampoline_code() -> Vec<u8> {
    let mut code = Vec::new();
    // Make room for the callback's shadow space and its fifth argument slot.
    code.extend_from_slice(&[0x48, 0x83, 0xEC, 0x28]); // sub rsp, 0x28
                                                       // The original fifth argument (shopNode) sits at [rsp+0x28] on entry.
    code.extend_from_slice(&[0x48, 0x8B, 0x44, 0x24, 0x50]); // mov rax, [rsp+0x50]
    code.extend_from_slice(&[0x48, 0x89, 0x44, 0x24, 0x20]); // mov [rsp+0x20], rax
    code.extend_from_slice(&[0x48, 0xB8]); // mov rax, imm64
    code.extend_from_slice(&(on_shipworks_buy_part as *const () as usize as u64).to_le_bytes());
    code.extend_from_slice(&[0xFF, 0xD0]); // call rax
    code.extend_from_slice(&[0x48, 0x83, 0xC4, 0x28]); // add rsp, 0x28
    code.push(0xC3); // ret
    debug_assert_eq!(code.len(), SHIPWORKS_BUY_PART_THUNK_OFFSET);
    code.extend_from_slice(&SHIPWORKS_BUY_PART_STOLEN);
    code.extend_from_slice(&[0xFF, 0x25, 0x00, 0x00, 0x00, 0x00]); // jmp [rip+0]
    code.extend_from_slice(&(SHIPWORKS_BUY_PART_RESUME as u64).to_le_bytes());
    code
}

/// Stages the `Shipworks_BuyPart` entry detour and records its original-body thunk.
unsafe fn stage_buy_part_hook(session: &mut PatchSession) -> Result<(), String> {
    let code = buy_part_trampoline_code();
    let patch = unsafe {
        session.detour_trampoline(
            SHIPWORKS_BUY_PART,
            SHIPWORKS_BUY_PART_STOLEN.len(),
            move |_| {
                let mut trampoline = Trampoline::new();
                trampoline.bytes(&code);
                Ok(trampoline)
            },
        )
    }
    .map_err(|error| format!("Shipworks_BuyPart hook not prepared: {error}"))?;
    let base = patch
        .trampoline_address()
        .ok_or_else(|| "the Shipworks_BuyPart hook has no trampoline".to_owned())?;
    ORIGINAL_SHIPWORKS_BUY_PART.store(base + SHIPWORKS_BUY_PART_THUNK_OFFSET, Ordering::Release);
    Ok(())
}

/// Built menu library nodes in configured order.
fn built_menu_nodes() -> Vec<usize> {
    menus()
        .iter()
        .filter_map(|menu| match menu.node {
            MenuNode::Built(node) => Some(node),
            _ => None,
        })
        .collect()
}

/// Puts the custom menu libraries ahead of the caller's libraries.
fn combine_libraries(menu_nodes: &[usize], originals: &[usize]) -> Vec<usize> {
    let mut libraries = Vec::with_capacity(menu_nodes.len() + originals.len());
    libraries.extend_from_slice(menu_nodes);
    libraries.extend_from_slice(originals);
    libraries
}

/// Replacement for `Shipworks_BuyPart`.
///
/// Adds the built menu libraries to the search list, then runs the game's own library search
/// and `Shop_BuyPart` purchase. Shift+LMB replacement and auto-repair both funnel through here.
unsafe extern "C" fn on_shipworks_buy_part(
    part_id: *const c_char,
    count: i32,
    force: u8,
    libraries: *const LibraryList,
    shop_node: usize,
) -> usize {
    let thunk = ORIGINAL_SHIPWORKS_BUY_PART.load(Ordering::Acquire);
    if thunk == 0 {
        return 0;
    }

    let original: unsafe extern "C" fn(*const c_char, i32, u8, *const LibraryList, usize) -> usize =
        unsafe { std::mem::transmute(thunk) };

    if part_id.is_null() || count == 0 || libraries.is_null() {
        return unsafe { original(part_id, count, force, libraries, shop_node) };
    }

    let menu_nodes = built_menu_nodes();
    if menu_nodes.is_empty() {
        return unsafe { original(part_id, count, force, libraries, shop_node) };
    }

    let original_list = unsafe { &*libraries };
    let original_count = if !original_list.begin.is_null() && !original_list.end.is_null() {
        let begin = original_list.begin as usize;
        let end = original_list.end as usize;
        if end > begin {
            (end - begin) / size_of::<usize>()
        } else {
            0
        }
    } else {
        0
    };
    let original_nodes: &[usize] = if original_count == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(original_list.begin, original_count) }
    };

    let combined = combine_libraries(&menu_nodes, original_nodes);
    let combined_list = LibraryList {
        begin: combined.as_ptr(),
        end: unsafe { combined.as_ptr().add(combined.len()) },
        capacity_end: unsafe { combined.as_ptr().add(combined.len()) },
    };

    let result = unsafe { original(part_id, count, force, &combined_list, shop_node) };
    let oid = unsafe { CStr::from_ptr(part_id) }.to_string_lossy();
    log::debug!(
        "Part menus: Shipworks_BuyPart \"{oid}\" x{count} -> {result:#x} via {} menu library(ies) + {original_count} native",
        menu_nodes.len()
    );
    result
}

/// Names every custom resource and checks each configured part's native `m_resources` in `OL.seria`.
unsafe fn apply_resource_names() {
    write_all_resource_names();
    validate_part_resources();
}

/// Logs the native `m_resources` of each configured part and warns when a gated menu's part
/// does not spend the menu's resource id.
unsafe fn validate_part_resources() {
    let mut claimed: HashMap<String, String> = HashMap::new();

    for menu in menus() {
        let resource_id = menu.resource.gating_id();
        for part in &menu.parts {
            if let Some(first_bar) = claimed.get(&part.oid) {
                log::warn!(
                    "Part menus: \"{}\" is listed by both \"{first_bar}\" and \"{}\"; its \
                     OL.seria m_resources decides what it spends",
                    part.oid,
                    menu.bar
                );
                continue;
            }
            claimed.insert(part.oid.clone(), menu.bar.clone());

            let all_parts = unsafe { *(ALL_PARTS as *const usize) };
            let Some(prototype) = (unsafe { find_child(all_parts, &part.oid) }) else {
                log::warn!(
                    "Part menus: cannot check resource for \"{}\" ({}): part prototype not loaded",
                    part.oid,
                    menu.bar
                );
                continue;
            };
            let stats_index = unsafe { as_body(prototype).part_index };
            let stats = unsafe { get_stats_by_index(stats_index) };
            if stats.is_null() {
                log::warn!(
                    "Part menus: cannot check resource for \"{}\" ({}): Stats index \
                     {stats_index} missing",
                    part.oid,
                    menu.bar
                );
                continue;
            }

            // SAFETY: `stats` is the original game Stats record for the prototype.
            let resources = unsafe { (*stats).resources.as_slice() };
            log::info!(
                "Part menus: \"{}\" ({}) has native m_resources {resources:?}",
                part.oid,
                menu.bar
            );

            let Some(resource_id) = resource_id else {
                continue;
            };
            if resources.is_empty() {
                log::warn!(
                    "Part menus: \"{}\" ({}) has no m_resources in OL.seria, so buying it does \
                     not consume resource {resource_id}",
                    part.oid,
                    menu.bar
                );
            } else if !resources.contains(&(resource_id as i32)) {
                log::warn!(
                    "Part menus: \"{}\" ({}) has m_resources {resources:?}, which does not \
                     include menu resource {resource_id}",
                    part.oid,
                    menu.bar
                );
            }
        }
    }
}

/// Names every custom resource id in the game's resource table. The custom id maps to its bar
/// oid, which is how `Stats.m_resources=61` resolves to the `ITEM_PAPERS` bar.
unsafe fn write_all_resource_names() {
    for menu in menus() {
        if let Resource::Custom(id) = menu.resource {
            if !unsafe { write_resource_name(id, &menu.bar) } {
                log::error!(
                    "Part menus: resource id {id} for \"{}\" could not be named",
                    menu.bar
                );
            }
        }
    }
}

fn build_runtime(configs: &[PartMenuConfig]) -> Vec<RuntimeMenu> {
    let mut menus = Vec::new();
    let mut used_bars = HashSet::new();
    let mut next_custom = FIRST_CUSTOM_RESOURCE;
    // Reserve explicit custom ids first so automatic allocation does not take them.
    let mut taken_ids: HashSet<u32> = configs
        .iter()
        .filter_map(|config| match config.resource {
            Some(PartMenuResource::CustomId(id)) => Some(id),
            _ => None,
        })
        .collect();
    let mut claimed_ids: HashSet<u32> = HashSet::new();

    for (index, config) in configs.iter().enumerate() {
        let bar = config.bar.trim();
        if bar.is_empty() {
            log::error!("Part menus: entry {index} has an empty bar id, skipping it");
            continue;
        }

        let vanilla = vanilla_bar(bar);

        if !used_bars.insert(bar.to_ascii_uppercase()) {
            log::error!(
                "Part menus: \"{}\" is used by more than one menu, skipping the duplicate",
                bar
            );
            continue;
        }

        let mut parts = Vec::new();
        for oid in &config.parts {
            let oid = oid.trim();
            if oid.is_empty() {
                continue;
            }
            let cstr = match CString::new(oid) {
                Ok(value) => value,
                Err(_) => {
                    log::error!(
                        "Part menus: \"{}\" contains a NUL byte, skipping the part",
                        oid
                    );
                    continue;
                }
            };
            parts.push(RuntimePart {
                oid: oid.to_string(),
                cstr,
            });
        }

        if parts.is_empty() {
            log::warn!(
                "Part menus: \"{}\" has no usable parts, skipping the menu",
                bar
            );
            continue;
        }

        let resource = if let Some((vanilla_id, _)) = vanilla {
            match config.resource {
                None => Resource::Vanilla(vanilla_id),
                Some(PartMenuResource::Custom) => {
                    log::warn!(
                        "Part menus: \"{bar}\" is a vanilla bar; using its own resource id \
                         {vanilla_id} instead of a new custom resource"
                    );
                    Resource::Vanilla(vanilla_id)
                }
                Some(choice) => {
                    match resolve_resource(Some(choice), &mut next_custom, &mut taken_ids) {
                        Ok(value) => value,
                        Err(message) => {
                            log::error!("Part menus: \"{bar}\": {message}, skipping the menu");
                            continue;
                        }
                    }
                }
            }
        } else {
            match resolve_resource(config.resource, &mut next_custom, &mut taken_ids) {
                Ok(value) => value,
                Err(message) => {
                    log::error!("Part menus: \"{bar}\": {message}, skipping the menu");
                    continue;
                }
            }
        };

        // An explicit id that two menus name would leave the second one unusable at shop time.
        if let Resource::Custom(id) = resource {
            if !claimed_ids.insert(id) {
                log::error!(
                    "Part menus: custom resource id {id} is used by more than one menu, skipping \"{bar}\""
                );
                continue;
            }
        }

        let mut rules = Vec::new();
        for rule in &config.rules {
            rules.push(RuntimeRule {
                probability: rule.probability,
                min: rule.min_parts,
                max: rule.max_parts,
                city_types: rule.city_types.clone(),
            });
        }
        if rules.is_empty() {
            rules.push(RuntimeRule {
                probability: 1.0,
                min: 1,
                max: 1,
                city_types: Vec::new(),
            });
        }

        let bar_cstr = match CString::new(bar) {
            Ok(value) => value,
            Err(_) => {
                log::error!("Part menus: \"{bar}\" contains a NUL byte, skipping the menu");
                continue;
            }
        };

        menus.push(RuntimeMenu {
            bar: bar.to_string(),
            bar_cstr,
            parts,
            resource,
            rules,
            node: MenuNode::Pending,
            vanilla_library_slot: vanilla.map(|(_, slot)| slot),
            active_cities: HashSet::new(),
        });
    }

    menus
}

fn resolve_resource(
    choice: Option<PartMenuResource>,
    next_custom: &mut u32,
    taken_ids: &mut HashSet<u32>,
) -> std::result::Result<Resource, String> {
    match choice {
        None | Some(PartMenuResource::Custom) => {
            allocate_custom(next_custom, taken_ids).map(Resource::Custom)
        }
        Some(PartMenuResource::None) => Ok(Resource::None),
        Some(PartMenuResource::Vanilla(id)) => Ok(Resource::Vanilla(id)),
        Some(PartMenuResource::CustomId(id)) => Ok(Resource::Custom(id)),
    }
}

fn allocate_custom(
    next_custom: &mut u32,
    taken_ids: &mut HashSet<u32>,
) -> std::result::Result<u32, String> {
    let mut id = (*next_custom).max(FIRST_CUSTOM_RESOURCE);
    while id <= LAST_CUSTOM_RESOURCE {
        if taken_ids.insert(id) {
            *next_custom = id + 1;
            return Ok(id);
        }
        id += 1;
    }
    Err(format!(
        "no free custom resource id left in {FIRST_CUSTOM_RESOURCE}..={LAST_CUSTOM_RESOURCE}"
    ))
}

/// Returns the vanilla resource id and editor library slot for a vanilla resource bar oid.
fn vanilla_bar(bar: &str) -> Option<(u32, usize)> {
    match bar.to_ascii_uppercase().as_str() {
        "ITEM_HULL" => Some((10, EDITOR_LIBRARY_HULL)),
        "ITEM_ARMOR" => Some((20, EDITOR_LIBRARY_ARMOR)),
        "ITEM_FUEL" => Some((30, EDITOR_LIBRARY_FUEL)),
        "ITEM_AMMO" => Some((40, EDITOR_LIBRARY_AMMO)),
        "ITEM_LEG" => Some((50, EDITOR_LIBRARY_LEG)),
        _ => None,
    }
}

/// Called from the shop-generation hook after the city shop node exists.
///
/// # Safety
///
/// Must run on the game's main thread while `shop_node` is a live city shop
/// node and `ALL_PARTS` has been loaded.
pub(crate) unsafe fn inject_menus(shop_node: usize, city_type: Option<u32>) {
    if shop_node == 0 {
        return;
    }

    for index in 0..menus().len() {
        let (bar, bar_cstr, vanilla_library_slot) = {
            let menu = &menus()[index];
            (
                menu.bar.clone(),
                menu.bar_cstr.clone(),
                menu.vanilla_library_slot,
            )
        };

        let rule = {
            let menu = &menus()[index];
            pick_rule(&menu.rules, city_type).map(|rule| (rule.probability, rule.min, rule.max))
        };
        let Some((probability, min, max)) = rule else {
            continue;
        };

        let enabled = rng::random_f32() < probability;
        if vanilla_library_slot.is_some() {
            let city = *(CURRENT_LOCATION as *const usize);
            if city != 0 {
                if enabled {
                    menus()[index].active_cities.insert(city);
                    log::debug!("Part menus: \"{bar}\" active for city {city:#x}");
                } else {
                    menus()[index].active_cities.remove(&city);
                }
            }
            continue;
        }
        if !enabled {
            continue;
        }

        if !ensure_built(index) {
            continue;
        }

        let count = rng::random_range(min, max) as i32;
        let clone = define_part(&bar_cstr, shop_node, count);
        if clone == 0 {
            log::error!(
                "Part menus: could not create bar \"{bar}\" (unknown part id or missing stats in OL.seria)"
            );
            continue;
        }

        let body = as_body(clone);
        body.count = count;
        body.is_loot = 1;
        body.is_blueprint = 0;

        let price = bar_price(clone);
        if price > 0 {
            log::warn!(
                "Part menus: bar \"{bar}\" has price {price}; every resource unit will also cost that much money (use a loot/item oid with price 0 to avoid this)"
            );
        }
        log::debug!("Part menus: \"{bar}\" spawned with {count} stock");
    }
}

unsafe fn ensure_built(index: usize) -> bool {
    match menus()[index].node {
        MenuNode::Built(_) => return true,
        MenuNode::Unusable => return false,
        MenuNode::Pending => {}
    }

    let (bar, resource, parts_len, vanilla_library_slot) = {
        let menu = &menus()[index];
        (
            menu.bar.clone(),
            menu.resource,
            menu.parts.len(),
            menu.vanilla_library_slot,
        )
    };

    // A menu whose parts are all unknown would only add an empty bar to the shop.
    if !has_known_part(index) {
        log::error!(
            "Part menus: \"{bar}\" has no part that exists in parts.seria, skipping the menu"
        );
        menus()[index].node = MenuNode::Unusable;
        return false;
    }

    // Name the resource before anything is allocated: a taken id must not leave a node behind.
    if let Resource::Custom(id) = resource {
        if !write_resource_name(id, &bar) {
            menus()[index].node = MenuNode::Unusable;
            return false;
        }
    }

    let node = create_node("PART_MENU");
    if node == 0 {
        log::error!("Part menus: could not allocate a library node");
        menus()[index].node = MenuNode::Unusable;
        return false;
    }

    // Vanilla resource bars are loot prototypes.
    // Make the configured bar prototype loot too, so a bought bar is a resource item rather than a placeable hull body.
    mark_prototype_loot(&bar);

    let mut seen_oids = HashSet::new();
    let mut vanilla_count = 0;
    if let Some(slot) = vanilla_library_slot {
        let library = *(slot as *const usize);
        if library == 0 {
            log::warn!("Part menus: \"{bar}\" vanilla library is not loaded yet; retrying later");
            free_node(node);
            return false;
        }
        vanilla_count = clone_vanilla_library(library, node, &mut seen_oids);
    }

    let mut added = 0;
    for part_index in 0..parts_len {
        let (cstr, oid) = {
            let menu = &menus()[index];
            let part = &menu.parts[part_index];
            (part.cstr.clone(), part.oid.clone())
        };
        if seen_oids.contains(&oid) {
            log::debug!(
                "Part menus: \"{bar}\": part \"{oid}\" is already in the vanilla library, skipping the duplicate"
            );
            continue;
        }
        let clone = define_part(&cstr, node, 1);
        if clone == 0 {
            log::warn!("Part menus: \"{bar}\": part \"{oid}\" does not exist, skipping it");
            continue;
        }
        configure_flyout_clone(&mut *as_body(clone));
        seen_oids.insert(oid);
        added += 1;
    }

    if added == 0 && vanilla_count == 0 {
        free_node(node);
        log::error!("Part menus: no part of \"{bar}\" could be added, skipping the menu");
        menus()[index].node = MenuNode::Unusable;
        return false;
    }
    if added == 0 {
        log::warn!(
            "Part menus: \"{bar}\": no configured part was added; the menu matches the vanilla library only"
        );
    }

    menus()[index].node = MenuNode::Built(node);
    log::info!(
        "Part menus: built \"{bar}\" with {vanilla_count} vanilla + {added}/{parts_len} part(s), resource {}",
        match resource {
            Resource::Vanilla(id) => format!("vanilla id {id}"),
            Resource::Custom(id) => format!("custom id {id}"),
            Resource::None => "none".to_string(),
        }
    );
    true
}

/// Clones the children of a vanilla editor library into a private menu node.
///
/// The clones are native resource blueprints (`count = 1`, `is_blueprint = 1`), like the library
/// the game builds for a city shipyard.
unsafe fn clone_vanilla_library(
    library: usize,
    node: usize,
    seen_oids: &mut HashSet<String>,
) -> usize {
    let sentinel = as_node(library).children.head;
    if sentinel.is_null() {
        return 0;
    }

    let mut current = (*sentinel).next;
    let mut cloned = 0;
    while current != sentinel {
        let child = (*current).value as usize;
        if child != 0 {
            let body = &*(child as *const Body);
            if body.base.base.base.code as u8 & 0x0f == CODE_BODY as u8 {
                let oid = body.oid.get_string().to_owned();
                if !oid.is_empty() && seen_oids.insert(oid.clone()) {
                    if let Ok(cstr) = CString::new(oid.clone()) {
                        let clone = define_part(&cstr, node, 1);
                        if clone != 0 {
                            let clone_body = as_body(clone);
                            clone_body.count = 1;
                            clone_body.is_blueprint = 1;
                            cloned += 1;
                        } else {
                            log::warn!(
                                "Part menus: vanilla library part \"{oid}\" could not be cloned"
                            );
                        }
                    }
                }
            }
        }
        current = (*current).next;
    }
    cloned
}

/// Returns the menu count and blueprint flag for a flyout clone.
fn flyout_clone_state(has_native_resources: bool) -> (i32, u8) {
    if has_native_resources {
        (1, 1)
    } else {
        (UNLIMITED_COUNT, 0)
    }
}

/// Puts a flyout clone into the native palette-prototype state.
///
/// A blueprint makes `Shop_BuyPart` deduct its native `m_resources` from the shop's resource bar
/// and return a physical copy, leaving the flyout entry in place.
/// A part with no resources stays a normal unlimited-count item instead, so buying it copies it.
unsafe fn configure_flyout_clone(clone: &mut Body) {
    let stats = unsafe { get_stats_by_index(clone.part_index) };
    let has_resources = !stats.is_null() && !unsafe { (*stats).resources.is_empty() };
    let (count, blueprint) = flyout_clone_state(has_resources);
    clone.count = count;
    clone.is_blueprint = blueprint;
}

/// True when at least one configured part id exists in the global part library.
unsafe fn has_known_part(index: usize) -> bool {
    for part_index in 0..menus()[index].parts.len() {
        let oid = menus()[index].parts[part_index].oid.clone();
        let all_parts = *(ALL_PARTS as *const usize);
        if all_parts != 0 && find_child(all_parts, &oid).is_some() {
            return true;
        }
    }
    false
}

/// Releases a private node that was never linked into the game.
unsafe fn free_node(node: usize) {
    let (children, joints, registered) = {
        let node_ref = &*(node as *const Node);
        (
            node_ref.children.head.cast::<std::ffi::c_void>(),
            node_ref.joints.head.cast::<std::ffi::c_void>(),
            node_ref.registered_links.head.cast::<std::ffi::c_void>(),
        )
    };
    for head in [children, joints, registered] {
        if !head.is_null() {
            allocator::free(head);
        }
    }
    allocator::free(node as *mut std::ffi::c_void);
}

/// Shared GUI host hover callback: returns `-1` when the hover is not one of our shop bars.
pub(crate) unsafe extern "C" fn hover(parent: usize, body: usize) -> i32 {
    if parent == 0 || body == 0 {
        return -1;
    }

    let Some(oid) = body_oid(body) else {
        return -1;
    };

    let Some(index) = find_menu(&oid) else {
        return -1;
    };
    if !bar_in_current_row(body) {
        return -1;
    }
    {
        let menu = &menus()[index];
        if menu.vanilla_library_slot.is_some() {
            let city = *(CURRENT_LOCATION as *const usize);
            if city == 0 || !menu.active_cities.contains(&city) {
                return -1;
            }
        }
    }
    if !ensure_built(index) {
        return -1;
    }

    let library = {
        let menu = &menus()[index];
        let MenuNode::Built(node) = menu.node else {
            return -1;
        };
        node
    };

    i32::from(build_flyout(parent, body, library))
}

/// Flyout geometry matching the native bottom-menu builder.
#[derive(Debug, Clone, Copy, PartialEq)]
struct FlyoutLayout {
    columns: i32,
    rows: i32,
    width: f32,
    height: f32,
}

/// Computes the two-column layout used when the library has more than eight parts.
fn flyout_layout(cells: i32) -> FlyoutLayout {
    let columns = i32::from(cells > 8) + 1;
    let rows = if cells > 8 { (cells + 1) / 2 } else { cells };

    FlyoutLayout {
        columns,
        rows,
        width: (columns * 100) as f32,
        height: (rows * 100) as f32,
    }
}

#[repr(C)]
struct Vec2 {
    x: f32,
    y: f32,
}

type FindGuiElementFn = unsafe extern "C" fn(*const c_char) -> usize;
type NodeGetWorldPositionFn = unsafe extern "C" fn(usize, *mut Vec2) -> *mut Vec2;
type ObjectListConstructorFn = unsafe extern "C" fn(usize) -> usize;
type CopyStringFn = unsafe extern "C" fn(*mut c_void, *const c_char, usize);
type SetLinkFn = unsafe extern "C" fn(*mut c_void, usize);
type AddChildFn = unsafe extern "C" fn(usize, usize, usize, usize);
type NodeCallFn = unsafe extern "C" fn(usize);
type NodeCall2Fn = unsafe extern "C" fn(usize, usize);
type ObjectListInitFn = unsafe extern "C" fn(
    usize,
    *const c_char,
    f32,
    f32,
    f32,
    f32,
    i32,
    f32,
    u8,
    u8,
    u8,
    *const c_char,
);

/// Reads a virtual method pointer from the object's own vtable.
unsafe fn vtable_slot(object: usize, slot: usize) -> usize {
    let vtable = unsafe { *(object as *const *const usize) };
    unsafe { *vtable.add(slot / size_of::<usize>()) }
}

unsafe fn find_gui_element(name: &CStr) -> usize {
    let find: FindGuiElementFn = unsafe { std::mem::transmute(FIND_GUI_ELEMENT) };
    unsafe { find(name.as_ptr()) }
}

/// Destroys an active GUI element by identifier, the way the native builder clears stale sub-lists.
unsafe fn kill_gui(name: &CStr) {
    let element = unsafe { find_gui_element(name) };
    if element == 0 {
        return;
    }

    let kill_slot = unsafe { vtable_slot(element, NODE_KILL_SLOT) };
    let kill: NodeCallFn = unsafe { std::mem::transmute(kill_slot) };
    unsafe { kill(element) };
}

/// Returns the node the row's `ObjectList` links to (the city shop or player inventory node).
unsafe fn linked_target_of(parent: usize) -> usize {
    let master = unsafe { (*(parent as *const Node)).master.target as usize };
    if master == 0 {
        return 0;
    }

    let node = unsafe { &*(master as *const Node) };
    if node.base.base.code & CODE_OBJECTLIST != CODE_OBJECTLIST {
        return 0;
    }

    unsafe {
        *((master + OBJECT_LIST_LINKED_OBJECT_OFFSET + offset_of!(Link, target)) as *const usize)
    }
}

/// Copies the hovered bar's contamination value into every library part, as the native builder does.
unsafe fn copy_contamination(library: usize, bar: usize) {
    let contamination = unsafe { as_body(bar).contamination };
    let sentinel = unsafe { as_node(library).children.head };
    if sentinel.is_null() {
        return;
    }

    let mut current = unsafe { (*sentinel).next };
    while current != sentinel {
        let child = unsafe { (*current).value as usize };
        if child != 0 {
            let node = unsafe { &*(child as *const Node) };
            if node.base.base.code as u8 & 0x0f == CODE_BODY as u8 {
                unsafe { as_body(child).contamination = contamination };
            }
        }
        current = unsafe { (*current).next };
    }
}

/// Builds the native `ObjectList` flyout from a menu's private library node.
///
/// Mirrors the tail of `Gui_BuildBottomMenu` for a non-craft bar: same reuse check, identifier,
/// layout, links, stage and load call, without mutating the hovered bar's oid or any palette global.
unsafe fn build_flyout(parent: usize, bar: usize, library: usize) -> bool {
    // An active SUB_LIST already owned by this parent means the flyout is open.
    let existing = unsafe { find_gui_element(c"SUB_LIST") };
    if existing != 0 && unsafe { (*(existing as *const Gui)).gui_l1.target as usize } == parent {
        return false;
    }

    let linked_target = unsafe { linked_target_of(parent) };

    // The native builder clears stale loadout and unready-craft sub-lists before creating a new one.
    unsafe {
        kill_gui(c"LOADOUT_LIST");
        kill_gui(c"CRAFT_UNREADY_LIST");
    }

    unsafe { copy_contamination(library, bar) };

    let cells = unsafe { as_node(library).children.length as i32 };
    let layout = flyout_layout(cells);

    let mut position = Vec2 { x: 0.0, y: 0.0 };
    let get_position: NodeGetWorldPositionFn =
        unsafe { std::mem::transmute(NODE_GET_WORLD_POSITION) };
    unsafe { get_position(parent, &mut position) };

    let x = position.x - (50.0 - layout.width * 0.5);
    let y = position.y - (layout.height * 0.5 + 50.0);

    let raw = unsafe { allocator::alloc(OBJECT_LIST_SIZE) } as usize;
    if raw == 0 {
        return false;
    }

    let constructor: ObjectListConstructorFn =
        unsafe { std::mem::transmute(OBJECT_LIST_CONSTRUCTOR) };
    let child = unsafe { constructor(raw) };
    if child == 0 {
        unsafe { allocator::free(raw as *mut c_void) };
        return false;
    }

    let init_slot = unsafe { vtable_slot(child, OBJECT_LIST_INIT_SLOT) };
    let init: ObjectListInitFn = unsafe { std::mem::transmute(init_slot) };
    unsafe {
        init(
            child,
            c"SUB_LIST".as_ptr(),
            x,
            y,
            layout.width,
            layout.height,
            layout.columns,
            0.0,
            1,
            0,
            0,
            c"icon_back".as_ptr(),
        );
    }

    let world = unsafe { *(LEVEL_WORLD_PTR as *const usize) };
    let add_slot = unsafe { vtable_slot(world, NODE_ADD_CHILD_SLOT) };
    let add: AddChildFn = unsafe { std::mem::transmute(add_slot) };
    unsafe { add(world, child, 0, 0) };

    let copy_string: CopyStringFn = unsafe { std::mem::transmute(COPY_STRING) };
    unsafe {
        copy_string(
            (child + offset_of!(Node, name)) as *mut c_void,
            c"Ferma_sublist".as_ptr(),
            c"Ferma_sublist".to_bytes().len(),
        );
    }

    let set_library_slot = unsafe { vtable_slot(child, OBJECT_LIST_SET_LIBRARY_SLOT) };
    let set_library: NodeCall2Fn = unsafe { std::mem::transmute(set_library_slot) };
    unsafe { set_library(child, library) };

    let set_linked_slot = unsafe { vtable_slot(child, OBJECT_LIST_SET_LINKED_OBJECT_SLOT) };
    let set_linked: NodeCall2Fn = unsafe { std::mem::transmute(set_linked_slot) };
    unsafe { set_linked(child, linked_target) };

    unsafe { as_body(child).stage = 0x44 };

    let set_link: SetLinkFn = unsafe { std::mem::transmute(SET_LINK) };
    unsafe {
        set_link((child + offset_of!(Gui, gui_l1)) as *mut c_void, parent);
    }

    let count = unsafe { as_body(bar).count };
    unsafe { (*(child as *mut Gui)).gui_i1 = count };

    let load_slot = unsafe { vtable_slot(child, GUI_LOAD_SLOT) };
    let load: NodeCallFn = unsafe { std::mem::transmute(load_slot) };
    unsafe { load(child) };

    log::info!(
        "Part menus: built native flyout {child:#x} from library {library:#x} ({cells} cell(s), \
         target {linked_target:#x})"
    );
    true
}

/// True when `body` is a direct child of the city shop row or the player's inventory row.
unsafe fn bar_in_current_row(body: usize) -> bool {
    let city = *(CURRENT_LOCATION as *const usize);
    if city != 0 && contains_child(*((city + SHOP_NODE_OFFSET) as *const usize), body) {
        return true;
    }
    // A bar bought into the player's inventory is still a menu there.
    contains_child(player_inventory_node(), body)
}

unsafe fn player_inventory_node() -> usize {
    let player = *(PLAYER_ESCADRA as *const usize);
    if player == 0 {
        return 0;
    }
    *((player + PLAYER_INVENTORY_OFFSET) as *const usize)
}

unsafe fn contains_child(node_pointer: usize, body: usize) -> bool {
    if node_pointer == 0 || body == 0 {
        return false;
    }

    let sentinel = as_node(node_pointer).children.head;
    if sentinel.is_null() {
        return false;
    }

    let mut current = (*sentinel).next;
    while current != sentinel {
        if (*current).value as usize == body {
            return true;
        }
        current = (*current).next;
    }
    false
}

type GetStatsFn = unsafe extern "C" fn(i32) -> *mut PartStats;

unsafe fn get_stats_by_index(index: i32) -> *mut PartStats {
    let get: GetStatsFn = std::mem::transmute(GET_STATS);
    get(index)
}

unsafe fn get_stats(part: usize) -> *mut PartStats {
    get_stats_by_index(as_body(part).part_index)
}

/// Returns the part's money price (`Stats.m_price`).
unsafe fn bar_price(part: usize) -> i32 {
    let stats = get_stats(part);
    if stats.is_null() {
        return 0;
    }
    (*stats).price
}

fn find_menu(oid: &str) -> Option<usize> {
    menus().iter().position(|menu| menu.bar == oid)
}

fn pick_rule(rules: &[RuntimeRule], city_type: Option<u32>) -> Option<&RuntimeRule> {
    rules.iter().find(|rule| {
        rule.city_types.is_empty() || city_type.is_some_and(|city| rule.city_types.contains(&city))
    })
}

unsafe fn create_node(name: &str) -> usize {
    let raw = allocator::alloc(size_of::<Node>());
    if raw.is_null() {
        return 0;
    }

    let constructor: NodeConstructorFn = std::mem::transmute(NODE_CONSTRUCTOR);
    let node = constructor(raw as usize);
    if node == 0 {
        allocator::free(raw);
        return 0;
    }

    as_node(node).name.set_string(name);
    node
}

unsafe fn define_part(oid: &CString, node: usize, count: i32) -> usize {
    let all_parts = *(ALL_PARTS as *const usize);
    if all_parts == 0 || node == 0 {
        return 0;
    }

    let define: DefinePartFn = std::mem::transmute(DEFINE_PART);
    define(all_parts, oid.as_ptr(), node, count) as usize
}

unsafe fn body_oid(part: usize) -> Option<String> {
    if part == 0 {
        return None;
    }

    let body = as_body(part);
    if body.base.base.base.code != CODE_BODY {
        return None;
    }

    let oid = body.oid.get_string();
    if oid.is_empty() {
        None
    } else {
        Some(oid.to_owned())
    }
}

unsafe fn record_name(record: usize) -> Option<String> {
    let name = &*(record as *const EscadraString);
    let text = name.get_string();
    if text.is_empty() {
        None
    } else {
        Some(text.to_owned())
    }
}

unsafe fn write_resource_name(id: u32, name: &str) -> bool {
    let record = RESOURCE_TABLE + id as usize * 0x40;
    if let Some(existing) = record_name(record) {
        if existing == name {
            return true;
        }

        log::error!(
            "Part menus: resource id {id} is already named \"{existing}\", cannot use \"{name}\""
        );
        return false;
    }

    (*(record as *mut EscadraString)).set_string(name);
    true
}

/// Finds the direct child body with `oid` under `node`.
unsafe fn find_child(node_pointer: usize, oid: &str) -> Option<usize> {
    if node_pointer == 0 {
        return None;
    }

    let node = as_node(node_pointer);
    let sentinel = node.children.head;
    if sentinel.is_null() {
        return None;
    }

    let mut current = (*sentinel).next;
    while current != sentinel {
        let child = (*current).value;
        if !child.is_null() {
            let body = child as *mut Body;
            if (*body).base.base.base.code == CODE_BODY && (*body).oid.get_string() == oid {
                return Some(child as usize);
            }
        }
        current = (*current).next;
    }
    None
}

/// Marks the bar's prototype in `ALL_PARTS` as loot.
///
/// Vanilla resource bars (`ITEM_HULL`, ...) have `is_loot=true` in `parts.seria`.
/// A custom bar oid usually does not, and the game then treats a bought bar as a placeable body, which floats when dragged out of the inventory.
/// The bar clone gets the flag too, but the placement path looks the prototype up by oid.
unsafe fn mark_prototype_loot(oid: &str) {
    let all_parts = *(ALL_PARTS as *const usize);
    if all_parts == 0 {
        return;
    }

    match find_child(all_parts, oid) {
        Some(prototype) => {
            let body = as_body(prototype);
            if body.is_loot == 0 {
                body.is_loot = 1;
                log::debug!("Part menus: marked prototype \"{oid}\" as loot");
            }
        }
        None => log::warn!("Part menus: bar prototype \"{oid}\" was not found in ALL_PARTS"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu(bar: &str, resource: Option<PartMenuResource>, parts: &[&str]) -> PartMenuConfig {
        PartMenuConfig {
            bar: bar.to_string(),
            parts: parts.iter().map(|oid| (*oid).to_string()).collect(),
            resource,
            rules: Vec::new(),
        }
    }

    #[test]
    fn gating_ids_match_native_resource_ids() {
        assert_eq!(Resource::Vanilla(20).gating_id(), Some(20));
        assert_eq!(Resource::Custom(61).gating_id(), Some(61));
        assert_eq!(Resource::None.gating_id(), None);
    }

    #[test]
    fn the_preload_libraries_hook_is_the_init_game_call() {
        assert_eq!(PRELOAD_LIBRARIES, 0x140233710);
        assert_eq!(PRELOAD_CALL_SITE, 0x1401a9538);
    }

    #[test]
    fn vanilla_bar_oids_map_to_their_library_and_resource() {
        assert_eq!(vanilla_bar("ITEM_HULL"), Some((10, EDITOR_LIBRARY_HULL)));
        assert_eq!(vanilla_bar("item_armor"), Some((20, EDITOR_LIBRARY_ARMOR)));
        assert_eq!(vanilla_bar("ITEM_FUEL"), Some((30, EDITOR_LIBRARY_FUEL)));
        assert_eq!(vanilla_bar("ITEM_AMMO"), Some((40, EDITOR_LIBRARY_AMMO)));
        assert_eq!(vanilla_bar("ITEM_LEG"), Some((50, EDITOR_LIBRARY_LEG)));
        assert_eq!(vanilla_bar("ITEM_PAPERS"), None);
    }

    #[test]
    fn vanilla_bar_menus_use_the_bars_own_resource() {
        let configs = [
            menu("ITEM_HULL", None, &["MDL_ARMOR1X1_01"]),
            menu(
                "item_armor",
                Some(PartMenuResource::Custom),
                &["MDL_ARMOR1X1_01"],
            ),
            menu(
                "ITEM_FUEL",
                Some(PartMenuResource::None),
                &["MDL_ARMOR1X1_01"],
            ),
        ];
        let runtime = build_runtime(&configs);

        assert_eq!(runtime.len(), 3);
        assert_eq!(runtime[0].resource, Resource::Vanilla(10));
        assert_eq!(runtime[0].vanilla_library_slot, Some(EDITOR_LIBRARY_HULL));
        assert_eq!(runtime[1].resource, Resource::Vanilla(20));
        assert_eq!(runtime[1].vanilla_library_slot, Some(EDITOR_LIBRARY_ARMOR));
        assert_eq!(runtime[2].resource, Resource::None);
        assert_eq!(runtime[2].vanilla_library_slot, Some(EDITOR_LIBRARY_FUEL));
    }

    #[test]
    fn duplicate_explicit_resource_ids_keep_the_first_menu() {
        let configs = [
            menu("ITEM_PAPERS", Some(PartMenuResource::CustomId(65)), &["A"]),
            menu("ITEM_PARTS", Some(PartMenuResource::CustomId(65)), &["B"]),
        ];
        let runtime = build_runtime(&configs);

        assert_eq!(runtime.len(), 1);
        assert_eq!(runtime[0].bar, "ITEM_PAPERS");
        assert_eq!(runtime[0].resource, Resource::Custom(65));
    }

    #[test]
    fn automatic_resource_ids_skip_the_explicit_ones() {
        let configs = [
            menu("ITEM_PAPERS", Some(PartMenuResource::CustomId(61)), &["A"]),
            menu("ITEM_PARTS", None, &["B"]),
        ];
        let runtime = build_runtime(&configs);

        assert_eq!(runtime.len(), 2);
        assert_eq!(runtime[0].resource, Resource::Custom(61));
        assert_eq!(runtime[1].resource, Resource::Custom(62));
    }

    #[test]
    fn flyout_layout_uses_two_columns_above_eight_parts() {
        assert_eq!(
            flyout_layout(1),
            FlyoutLayout {
                columns: 1,
                rows: 1,
                width: 100.0,
                height: 100.0,
            }
        );
        assert_eq!(
            flyout_layout(8),
            FlyoutLayout {
                columns: 1,
                rows: 8,
                width: 100.0,
                height: 800.0,
            }
        );
        assert_eq!(
            flyout_layout(9),
            FlyoutLayout {
                columns: 2,
                rows: 5,
                width: 200.0,
                height: 500.0,
            }
        );
        assert_eq!(
            flyout_layout(21),
            FlyoutLayout {
                columns: 2,
                rows: 11,
                width: 200.0,
                height: 1100.0,
            }
        );
    }

    #[test]
    fn object_list_layout_matches_the_native_builder() {
        assert_eq!(size_of::<Gui>(), 0xe70);
        assert_eq!(OBJECT_LIST_LINKED_OBJECT_OFFSET, 0xe88);
        assert_eq!(OBJECT_LIST_SIZE, 0xf18);
    }

    #[test]
    fn native_flyout_addresses_match_the_steam_163_image() {
        assert_eq!(FIND_GUI_ELEMENT, 0x1401a9170);
        assert_eq!(NODE_GET_WORLD_POSITION, 0x140048b60);
        assert_eq!(OBJECT_LIST_CONSTRUCTOR, 0x14012b0d0);
        assert_eq!(COPY_STRING, 0x1400056e0);
        assert_eq!(SET_LINK, 0x140194de0);
        assert_eq!(LEVEL_WORLD_PTR, 0x147fc6f88);
        assert_eq!(EDITOR_LIBRARY_HULL, 0x1403bd400);
        assert_eq!(EDITOR_LIBRARY_ARMOR, 0x1403bd418);
        assert_eq!(EDITOR_LIBRARY_FUEL, 0x1403bd430);
        assert_eq!(EDITOR_LIBRARY_AMMO, 0x1403bd448);
        assert_eq!(EDITOR_LIBRARY_LEG, 0x1403bd460);
    }

    #[test]
    fn native_buy_part_addresses_match_the_steam_163_image() {
        assert_eq!(SHIPWORKS_BUY_PART, 0x140221700);
        assert_eq!(SHIPWORKS_BUY_PART_RESUME, 0x140221705);
        assert_eq!(SHIPWORKS_BUY_PART_STOLEN, [0x48, 0x89, 0x5c, 0x24, 0x08]);
    }

    #[test]
    fn buy_part_trampoline_passes_the_fifth_argument_and_replays_the_prologue() {
        let code = buy_part_trampoline_code();
        assert_eq!(&code[..4], &[0x48, 0x83, 0xEC, 0x28]);
        assert_eq!(&code[4..9], &[0x48, 0x8B, 0x44, 0x24, 0x50]);
        assert_eq!(&code[9..14], &[0x48, 0x89, 0x44, 0x24, 0x20]);
        assert_eq!(&code[14..16], &[0x48, 0xB8]);
        assert_eq!(
            u64::from_le_bytes(code[16..24].try_into().unwrap()),
            on_shipworks_buy_part as *const () as usize as u64
        );
        assert_eq!(&code[24..26], &[0xFF, 0xD0]);
        assert_eq!(&code[26..30], &[0x48, 0x83, 0xC4, 0x28]);
        assert_eq!(code[30], 0xC3);
        assert_eq!(SHIPWORKS_BUY_PART_THUNK_OFFSET, 31);
        assert_eq!(&code[31..36], &SHIPWORKS_BUY_PART_STOLEN);
        assert_eq!(&code[36..42], &[0xFF, 0x25, 0, 0, 0, 0]);
        assert_eq!(
            u64::from_le_bytes(code[42..50].try_into().unwrap()),
            SHIPWORKS_BUY_PART_RESUME as u64
        );
    }

    #[test]
    fn menu_libraries_are_searched_before_native_libraries() {
        assert_eq!(
            combine_libraries(&[10, 11], &[1, 2, 3]),
            vec![10, 11, 1, 2, 3]
        );
        assert_eq!(combine_libraries(&[], &[1, 2]), vec![1, 2]);
    }

    #[test]
    fn flyout_clones_are_blueprints_only_when_they_have_native_resources() {
        assert_eq!(flyout_clone_state(true), (1, 1));
        assert_eq!(flyout_clone_state(false), (UNLIMITED_COUNT, 0));
    }

    #[test]
    fn rules_use_the_first_matching_city_type() {
        let rules = [
            RuntimeRule {
                probability: 0.25,
                min: 1,
                max: 1,
                city_types: vec![7],
            },
            RuntimeRule {
                probability: 1.0,
                min: 2,
                max: 4,
                city_types: Vec::new(),
            },
        ];

        assert_eq!(pick_rule(&rules, Some(7)).map(|rule| rule.min), Some(1));
        assert_eq!(pick_rule(&rules, Some(3)).map(|rule| rule.min), Some(2));
        assert_eq!(pick_rule(&rules, None).map(|rule| rule.min), Some(2));
    }
}
