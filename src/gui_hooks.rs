//! Shared GUI hook host protocol (adapted from mxtrnhf's `shared/gui_hooks.rs`).
//!
//! `ClickFunc`, `SomethingInputTask` and `Gui_BuildBottomMenu` can each have only one native
//! detour. The first enabled participant to commit owns all three and exports
//! `hf_allies_gui_host_v2` (plus the v1 view for older participants). Other DLLs register their
//! callbacks through this versioned, filename-independent C ABI.
//!
//! v2 keeps the three v1 fields first and adds:
//! - `register_hover(role, callback)`: a `Gui_BuildBottomMenu(parent, body)` interceptor.
//!   Returning `-1` means "not handled"; `0`/`1` is the menu result and stops the chain.
//! - `call_bottom_menu(parent, body)`: calls the game's original `Gui_BuildBottomMenu` body, so a
//!   hover callback can rename the hovered body, call the game, and restore it.
//!
//! Roles `ACES`, `CCU` and `ALLY` keep their v1 meanings; `CARGO`, `SHIPWORKS` and `QOL` are new.

#![allow(dead_code)]

use std::{
    mem::{size_of, size_of_val},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Mutex, OnceLock,
    },
};

use patchy::{Patch, PatchSession, Trampoline};
use windows_sys::Win32::{
    Foundation::HMODULE,
    System::{
        LibraryLoader::GetProcAddress, ProcessStatus::K32EnumProcessModules,
        Threading::GetCurrentProcess,
    },
};

pub(crate) const ACES: usize = 0;
pub(crate) const CCU: usize = 1;
pub(crate) const ALLY: usize = 2;
pub(crate) const CARGO: usize = 3;
pub(crate) const SHIPWORKS: usize = 4;
pub(crate) const QOL: usize = 5;
const ROLE_COUNT: usize = 8;

const CLICK_ENTRY: usize = 0x1_4012_f120;
const CLICK_STOLEN: [u8; 26] = [
    0x40, 0x55, 0x53, 0x56, 0x57, 0x41, 0x54, 0x41, 0x55, 0x41, 0x56, 0x41, 0x57, 0x48, 0x8d, 0xac,
    0x24, 0xf8, 0xd3, 0xff, 0xff, 0xb8, 0x08, 0x2d, 0x00, 0x00,
];
const INPUT_TASK: usize = 0x1_4018_dbf0;
const INPUT_TASK_PROLOGUE: [u8; 11] = [
    0x48, 0x8b, 0xc4, 0x48, 0x89, 0x58, 0x08, 0x48, 0x89, 0x70, 0x10,
];
const BOTTOM_MENU_ENTRY: usize = 0x1_4020_d820;
const BOTTOM_MENU_STOLEN: [u8; 7] = [0x48, 0x8b, 0xc4, 0x48, 0x89, 0x58, 0x18];
const BOTTOM_MENU_THUNK_OFFSET: usize = 25;

pub(crate) type HoverFn = unsafe extern "C" fn(usize, usize) -> i32;

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Callbacks {
    pub tick: unsafe extern "C" fn(),
    pub click: unsafe extern "C" fn(usize, usize, usize, usize) -> bool,
    pub swap_mask: Option<extern "C" fn(u32) -> u32>,
}

#[repr(C)]
pub(crate) struct GuiHostV1 {
    available: extern "C" fn(usize) -> bool,
    register: unsafe extern "C" fn(usize, *const Callbacks) -> bool,
    swap_mask: unsafe extern "C" fn(u32, *mut u32) -> bool,
}

#[repr(C)]
pub(crate) struct GuiHostV2 {
    v1: GuiHostV1,
    register_hover: unsafe extern "C" fn(usize, Option<HoverFn>) -> bool,
    call_bottom_menu: unsafe extern "C" fn(usize, usize) -> u8,
}

static CALLBACKS: [OnceLock<Callbacks>; ROLE_COUNT] = [const { OnceLock::new() }; ROLE_COUNT];
static HOVERS: [OnceLock<HoverFn>; ROLE_COUNT] = [const { OnceLock::new() }; ROLE_COUNT];
static OWNER: AtomicBool = AtomicBool::new(false);
static ORIGINAL_BOTTOM_MENU: AtomicUsize = AtomicUsize::new(0);
static CALL_BOTTOM_MENU: AtomicUsize = AtomicUsize::new(0);
static LOCAL_HOST: GuiHostV2 = GuiHostV2 {
    v1: GuiHostV1 {
        available,
        register,
        swap_mask,
    },
    register_hover,
    call_bottom_menu,
};

#[no_mangle]
extern "C" fn hf_allies_gui_host_v1() -> *const GuiHostV1 {
    if OWNER.load(Ordering::Acquire) {
        &LOCAL_HOST as *const GuiHostV2 as *const GuiHostV1
    } else {
        std::ptr::null()
    }
}

#[no_mangle]
extern "C" fn hf_allies_gui_host_v2() -> *const GuiHostV2 {
    if OWNER.load(Ordering::Acquire) {
        &LOCAL_HOST
    } else {
        std::ptr::null()
    }
}

extern "C" fn available(role: usize) -> bool {
    CALLBACKS.get(role).is_some_and(|slot| slot.get().is_none())
}

unsafe extern "C" fn register(role: usize, callbacks: *const Callbacks) -> bool {
    // SAFETY: a v1/v2 participant passes its initialized C table for this call.
    CALLBACKS
        .get(role)
        .is_some_and(|slot| !callbacks.is_null() && slot.set(unsafe { callbacks.read() }).is_ok())
}

unsafe extern "C" fn register_hover(role: usize, callback: Option<HoverFn>) -> bool {
    let Some(callback) = callback else {
        return false;
    };
    HOVERS
        .get(role)
        .is_some_and(|slot| slot.set(callback).is_ok())
}

extern "C" fn swap_mask(mask: u32, previous: *mut u32) -> bool {
    let Some(swap) = CALLBACKS[ALLY]
        .get()
        .and_then(|callbacks| callbacks.swap_mask)
    else {
        return false;
    };
    // SAFETY: a v1/v2 participant passes a writable u32 on its own stack.
    unsafe { previous.write(swap(mask)) };
    true
}

/// The v2 `call_bottom_menu` entry: calls the original `Gui_BuildBottomMenu` body.
unsafe extern "C" fn call_bottom_menu(parent: usize, body: usize) -> u8 {
    unsafe { call_original_bottom_menu(parent, body) }
}

unsafe fn call_original_bottom_menu(parent: usize, body: usize) -> u8 {
    let thunk = ORIGINAL_BOTTOM_MENU.load(Ordering::Acquire);
    if thunk == 0 {
        return 0;
    }
    // SAFETY: the thunk replays the stolen `Gui_BuildBottomMenu` prologue and resumes the body.
    let function: unsafe extern "C" fn(usize, usize) -> u8 = unsafe { std::mem::transmute(thunk) };
    unsafe { function(parent, body) }
}

/// Calls the original `Gui_BuildBottomMenu` body through the owning host (or this mod's thunk).
pub(crate) unsafe fn call_original(parent: usize, body: usize) -> u8 {
    let callback = CALL_BOTTOM_MENU.load(Ordering::Acquire);
    if callback == 0 {
        return 0;
    }
    // SAFETY: stored from the host's `call_bottom_menu` pointer or our own thunk address.
    let function: unsafe extern "C" fn(usize, usize) -> u8 =
        unsafe { std::mem::transmute(callback) };
    unsafe { function(parent, body) }
}

unsafe extern "C" fn on_click(ctx: usize, gui: usize, button: usize, id: usize) -> bool {
    if gui == 0 {
        return false;
    }
    for callbacks in CALLBACKS.iter().filter_map(OnceLock::get) {
        // SAFETY: the participant keeps its callback code alive for the process lifetime.
        if unsafe { (callbacks.click)(ctx, gui, button, id) } {
            return true;
        }
    }
    false
}

unsafe extern "C" fn on_input_frame() {
    for callbacks in CALLBACKS.iter().filter_map(OnceLock::get) {
        // SAFETY: the participant keeps its callback code alive for the process lifetime.
        unsafe { (callbacks.tick)() };
    }
}

unsafe extern "C" fn on_bottom_menu(parent: usize, body: usize) -> u8 {
    for callback in HOVERS.iter().filter_map(OnceLock::get) {
        // SAFETY: the participant keeps its callback code alive for the process lifetime.
        let result = unsafe { callback(parent, body) };
        if result >= 0 {
            return result as u8;
        }
    }
    unsafe { call_original_bottom_menu(parent, body) }
}

#[derive(Clone, Copy)]
pub(crate) enum HostRef {
    V2(&'static GuiHostV2),
    V1(&'static GuiHostV1),
}

impl HostRef {
    fn v1(self) -> &'static GuiHostV1 {
        match self {
            Self::V2(host) => &host.v1,
            Self::V1(host) => host,
        }
    }

    pub(crate) fn available(self, role: usize) -> bool {
        (self.v1().available)(role)
    }

    pub(crate) fn register(self, role: usize, callbacks: &Callbacks) -> bool {
        // SAFETY: the host table stays live for the process lifetime.
        unsafe { (self.v1().register)(role, callbacks) }
    }

    pub(crate) fn register_hover(self, role: usize, callback: HoverFn) -> bool {
        match self {
            Self::V2(host) => {
                // SAFETY: the host table stays live for the process lifetime.
                unsafe { (host.register_hover)(role, Some(callback)) }
            }
            Self::V1(_) => false,
        }
    }

    fn bottom_menu_pointer(self) -> Option<usize> {
        match self {
            Self::V2(host) => Some(host.call_bottom_menu as usize),
            Self::V1(_) => None,
        }
    }
}

fn loaded_modules() -> Result<Vec<HMODULE>, String> {
    let mut modules: Vec<HMODULE> = vec![std::ptr::null_mut(); 256];
    let mut needed = 0;
    loop {
        let bytes = size_of_val(modules.as_slice()) as u32;
        // SAFETY: the buffer is sized for `bytes` HMODULE entries and `needed` is writable.
        if unsafe {
            K32EnumProcessModules(
                GetCurrentProcess(),
                modules.as_mut_ptr(),
                bytes,
                &mut needed,
            )
        } == 0
        {
            return Err(format!(
                "cannot enumerate GUI hook participants: {}",
                std::io::Error::last_os_error()
            ));
        }
        if needed <= bytes {
            modules.truncate(needed as usize / size_of::<HMODULE>());
            return Ok(modules);
        }
        let count = needed as usize / size_of::<HMODULE>();
        if count > 4096 {
            return Err("too many loaded modules to locate the GUI hook owner".into());
        }
        modules.resize(count, std::ptr::null_mut());
    }
}

/// Finds an existing v2 host first, then a v1-only host.
pub(crate) fn find_host() -> Result<Option<HostRef>, String> {
    let modules = loaded_modules()?;

    for module in &modules {
        // SAFETY: `module` is one of the current process's loaded modules.
        if let Some(address) =
            unsafe { GetProcAddress(*module, c"hf_allies_gui_host_v2".as_ptr().cast()) }
        {
            // SAFETY: only protocol participants export this exact versioned name.
            let get_host: extern "C" fn() -> *const GuiHostV2 =
                unsafe { std::mem::transmute(address) };
            // SAFETY: the owner keeps its host table alive for the process lifetime.
            if let Some(host) = unsafe { get_host().as_ref() } {
                return Ok(Some(HostRef::V2(host)));
            }
        }
    }

    for module in &modules {
        // SAFETY: `module` is one of the current process's loaded modules.
        if let Some(address) =
            unsafe { GetProcAddress(*module, c"hf_allies_gui_host_v1".as_ptr().cast()) }
        {
            // SAFETY: only protocol participants export this exact versioned name.
            let get_host: extern "C" fn() -> *const GuiHostV1 =
                unsafe { std::mem::transmute(address) };
            // SAFETY: the owner keeps its host table alive for the process lifetime.
            if let Some(host) = unsafe { get_host().as_ref() } {
                return Ok(Some(HostRef::V1(host)));
            }
        }
    }

    Ok(None)
}

fn bytes_match(address: usize, expected: &[u8]) -> bool {
    // SAFETY: the .text section is always mapped readable while the game runs.
    let found = unsafe { std::slice::from_raw_parts(address as *const u8, expected.len()) };
    found == expected
}

/// True when all three shared seams still hold the vanilla prologues.
pub(crate) fn seams_are_pristine() -> bool {
    bytes_match(CLICK_ENTRY, &CLICK_STOLEN)
        && bytes_match(INPUT_TASK, &INPUT_TASK_PROLOGUE)
        && bytes_match(BOTTOM_MENU_ENTRY, &BOTTOM_MENU_STOLEN)
}

/// True when the shared hover seam (`Gui_BuildBottomMenu` entry) is still vanilla.
pub(crate) fn bottom_menu_ready() -> bool {
    bytes_match(BOTTOM_MENU_ENTRY, &BOTTOM_MENU_STOLEN)
}

fn push_absolute_call(code: &mut Vec<u8>, function: usize) {
    // CALL [RIP+2]; JMP +8; <8-byte function pointer>.
    code.extend_from_slice(&[0xFF, 0x15, 0x02, 0x00, 0x00, 0x00, 0xEB, 0x08]);
    code.extend_from_slice(&(function as u64).to_le_bytes());
}

fn push_absolute_jump(code: &mut Vec<u8>, destination: usize) {
    // JMP [RIP+0]; <8-byte destination>.
    code.extend_from_slice(&[0xFF, 0x25, 0x00, 0x00, 0x00, 0x00]);
    code.extend_from_slice(&(destination as u64).to_le_bytes());
}

fn click_trampoline_code() -> Vec<u8> {
    let mut code = Vec::new();
    code.extend_from_slice(&[0x51, 0x52, 0x41, 0x50, 0x41, 0x51]);
    code.extend_from_slice(&[0x48, 0x83, 0xEC, 0x28]);
    code.extend_from_slice(&[0x48, 0xB8]);
    code.extend_from_slice(&(on_click as *const () as usize as u64).to_le_bytes());
    code.extend_from_slice(&[0xFF, 0xD0, 0x48, 0x83, 0xC4, 0x28, 0x84, 0xC0]);
    code.extend_from_slice(&[0x41, 0x59, 0x41, 0x58, 0x5A, 0x59]);
    code.extend_from_slice(&[0x75, (CLICK_STOLEN.len() + 14) as u8]);
    code.extend_from_slice(&CLICK_STOLEN);
    push_absolute_jump(&mut code, CLICK_ENTRY + CLICK_STOLEN.len());
    code.push(0xC3);
    code
}

fn input_trampoline_code() -> Vec<u8> {
    let mut code = Vec::new();
    code.extend_from_slice(&[0x48, 0x83, 0xEC, 0x28]);
    push_absolute_call(&mut code, on_input_frame as *const () as usize);
    code.extend_from_slice(&[0x48, 0x83, 0xC4, 0x28]);
    code.extend_from_slice(&INPUT_TASK_PROLOGUE);
    push_absolute_jump(&mut code, INPUT_TASK + INPUT_TASK_PROLOGUE.len());
    code
}

fn bottom_menu_trampoline_code() -> Vec<u8> {
    let mut code = Vec::new();
    code.extend_from_slice(&[0x48, 0x83, 0xEC, 0x28]);
    push_absolute_call(&mut code, on_bottom_menu as *const () as usize);
    code.extend_from_slice(&[0x48, 0x83, 0xC4, 0x28]);
    code.push(0xC3);
    debug_assert_eq!(code.len(), BOTTOM_MENU_THUNK_OFFSET);
    code.extend_from_slice(&BOTTOM_MENU_STOLEN);
    push_absolute_jump(&mut code, BOTTOM_MENU_ENTRY + BOTTOM_MENU_STOLEN.len());
    code
}

unsafe fn stage_detour(
    session: &mut PatchSession,
    address: usize,
    size: usize,
    code: Vec<u8>,
) -> Result<Patch, String> {
    // SAFETY: every caller passes a verified entry prologue with complete instructions.
    unsafe {
        session.detour_trampoline(address, size, move |_| {
            let mut trampoline = Trampoline::new();
            trampoline.bytes(&code);
            Ok(trampoline)
        })
    }
    .map_err(|error| format!("GUI detour at {address:#x} not prepared: {error}"))
}

/// Stages the shared `ClickFunc` and `SomethingInputTask` detours.
pub(crate) unsafe fn stage_click_and_input(session: &mut PatchSession) -> Result<(), String> {
    // SAFETY: verified pristine before staging.
    unsafe {
        stage_detour(
            session,
            CLICK_ENTRY,
            CLICK_STOLEN.len(),
            click_trampoline_code(),
        )
    }?;
    // SAFETY: same, for the input task entry.
    unsafe {
        stage_detour(
            session,
            INPUT_TASK,
            INPUT_TASK_PROLOGUE.len(),
            input_trampoline_code(),
        )
    }?;
    Ok(())
}

/// Stages the `Gui_BuildBottomMenu` entry detour and records the original-body thunk.
pub(crate) unsafe fn stage_bottom_menu(session: &mut PatchSession) -> Result<(), String> {
    // SAFETY: verified pristine before staging.
    let patch = unsafe {
        stage_detour(
            session,
            BOTTOM_MENU_ENTRY,
            BOTTOM_MENU_STOLEN.len(),
            bottom_menu_trampoline_code(),
        )
    }?;
    let base = patch
        .trampoline_address()
        .ok_or_else(|| "the GUI hover detour has no trampoline".to_owned())?;
    let thunk = base + BOTTOM_MENU_THUNK_OFFSET;
    ORIGINAL_BOTTOM_MENU.store(thunk, Ordering::Release);
    CALL_BOTTOM_MENU.store(thunk, Ordering::Release);
    Ok(())
}

/// Stages every seam this DLL owns as the host.
pub(crate) unsafe fn stage_owner(session: &mut PatchSession) -> Result<(), String> {
    unsafe { stage_click_and_input(session) }?;
    unsafe { stage_bottom_menu(session) }
}

/// Stages only the hover entry detour, for a fallback when another mod owns `ClickFunc`.
pub(crate) unsafe fn stage_hover_only(session: &mut PatchSession) -> Result<(), String> {
    unsafe { stage_bottom_menu(session) }
}

/// Publishes this DLL as the shared GUI host after its patch session installed.
pub(crate) fn mark_owner() {
    OWNER.store(true, Ordering::Release);
}

/// Registers callbacks in this DLL's own host or hover-only table.
pub(crate) fn register_local(
    role: usize,
    callbacks: Callbacks,
    hover: Option<HoverFn>,
) -> Result<(), String> {
    let Some(slot) = CALLBACKS.get(role) else {
        return Err(format!("GUI role {role} is out of range"));
    };
    if slot.set(callbacks).is_err() {
        return Err(format!("GUI role {role} is already registered"));
    }
    if let Some(callback) = hover {
        if HOVERS[role].set(callback).is_err() {
            return Err(format!("GUI hover role {role} is already registered"));
        }
    }
    Ok(())
}

/// Registers callbacks with an existing host.
pub(crate) fn register_with(
    host: HostRef,
    role: usize,
    callbacks: Callbacks,
    hover: Option<HoverFn>,
) -> Result<(), String> {
    if hover.is_some() && host.bottom_menu_pointer().is_none() {
        return Err("the existing shared GUI host is v1 and cannot dispatch hover".to_owned());
    }
    if !host.available(role) {
        return Err(format!(
            "shared GUI role {role} is already registered; remove the duplicate DLL"
        ));
    }
    if !host.register(role, &callbacks) {
        return Err(format!(
            "shared GUI callback registration failed for role {role}"
        ));
    }
    if let Some(callback) = hover {
        if !host.register_hover(role, callback) {
            return Err(format!(
                "shared GUI hover registration failed for role {role}"
            ));
        }
    }
    if let Some(pointer) = host.bottom_menu_pointer() {
        CALL_BOTTOM_MENU.store(pointer, Ordering::Release);
    }
    Ok(())
}

unsafe extern "C" fn noop_tick() {}

unsafe extern "C" fn never_click(_ctx: usize, _gui: usize, _button: usize, _id: usize) -> bool {
    false
}

enum PendingAction {
    Owner {
        callbacks: Callbacks,
        hover: Option<HoverFn>,
    },
    HoverOnly {
        callbacks: Callbacks,
        hover: HoverFn,
    },
}

static PENDING: Mutex<Option<PendingAction>> = Mutex::new(None);
/// True when QoL's hover callback is wired to `Gui_BuildBottomMenu` for part menus.
static HOVER_AVAILABLE: AtomicBool = AtomicBool::new(false);
/// True when an existing host or an incompatible hook made QoL skip the shared GUI host.
static SKIPPED: AtomicBool = AtomicBool::new(false);
/// True when QoL's own host dispatch will invoke the registered click callback.
static WILL_DISPATCH_CLICKS: AtomicBool = AtomicBool::new(false);

fn store_pending(action: PendingAction) -> Result<(), String> {
    let mut pending = PENDING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if pending.is_some() {
        return Err("a shared GUI action is already pending".to_owned());
    }
    *pending = Some(action);
    Ok(())
}

/// Checks for an existing shared GUI host, otherwise stages QoL's v2 host or a hover-only
/// fallback. An existing host (for example mxtrnhf's split highfleet-allies mods) makes QoL skip
/// its own shared GUI installation.
///
/// # Safety
///
/// Must run during init before the game's own first shop or shipworks screen opens.
pub(crate) unsafe fn prepare(
    session: &mut PatchSession,
    hover: Option<HoverFn>,
    click: Option<unsafe extern "C" fn(usize, usize, usize, usize) -> bool>,
) -> Result<(), String> {
    HOVER_AVAILABLE.store(false, Ordering::Release);
    SKIPPED.store(false, Ordering::Release);
    WILL_DISPATCH_CLICKS.store(false, Ordering::Release);

    if let Some(host) = find_host()? {
        let version = match host {
            HostRef::V2(_) => "v2",
            HostRef::V1(_) => "v1",
        };
        SKIPPED.store(true, Ordering::Release);
        log::info!(
            "Shared GUI: an existing {version} host is installed (for example mxtrnhf's \
             highfleet-allies split mods); skipping QoL's shared GUI installation"
        );
        return Ok(());
    }

    let callbacks = Callbacks {
        tick: noop_tick,
        click: click.unwrap_or(never_click),
        swap_mask: None,
    };

    if seams_are_pristine() {
        // SAFETY: the three shared seams were verified pristine above.
        unsafe { stage_owner(session) }?;
        store_pending(PendingAction::Owner { callbacks, hover })?;
        HOVER_AVAILABLE.store(hover.is_some(), Ordering::Release);
        WILL_DISPATCH_CLICKS.store(true, Ordering::Release);
        log::info!(
            "Shared GUI: QoL staged the shared GUI host v2 (ClickFunc entry, SomethingInputTask, \
             hover entry)"
        );
        return Ok(());
    }

    if let Some(hover) = hover {
        if !bottom_menu_ready() {
            return Err(
                "the shared GUI seams and the game's hover entry are already hooked by a mod \
                 that does not export the shared GUI host; part menus cannot open"
                    .to_owned(),
            );
        }
        // SAFETY: the hover entry prologue was verified pristine above.
        unsafe { stage_hover_only(session) }?;
        store_pending(PendingAction::HoverOnly { callbacks, hover })?;
        HOVER_AVAILABLE.store(true, Ordering::Release);
        log::warn!(
            "Shared GUI: shared seams are partly occupied by another mod; QoL installed only the \
             hover entry"
        );
        return Ok(());
    }

    SKIPPED.store(true, Ordering::Release);
    log::warn!(
        "Shared GUI: shared seams are occupied and no QoL part menus need hover; QoL skipped \
         the shared GUI host"
    );
    Ok(())
}

/// True when QoL's part menus have a working hover interceptor.
pub(crate) fn hover_available() -> bool {
    HOVER_AVAILABLE.load(Ordering::Acquire)
}

/// True when QoL's own shared GUI host will dispatch the click callback registered for [`QOL`].
pub(crate) fn will_dispatch_clicks() -> bool {
    WILL_DISPATCH_CLICKS.load(Ordering::Acquire)
}

/// True when QoL did not install its own shared GUI host.
#[allow(dead_code)]
pub(crate) fn skipped() -> bool {
    SKIPPED.load(Ordering::Acquire)
}

/// Pulls deferred participants (for example `hf_cargo` and `hf_shipworks_extended`, which load
/// before QoL and export `hf_shared_gui_participant_v1`) into this host.
fn pull_participants() {
    let modules = match loaded_modules() {
        Ok(modules) => modules,
        Err(error) => {
            log::warn!("Shared GUI: {error}; deferred participants were not registered");
            return;
        }
    };

    let host = &LOCAL_HOST as *const GuiHostV2;
    let mut registered = 0usize;
    let mut refused = 0usize;

    for module in modules {
        // SAFETY: `module` is one of the current process's loaded modules.
        let Some(address) =
            (unsafe { GetProcAddress(module, c"hf_shared_gui_participant_v1".as_ptr().cast()) })
        else {
            continue;
        };
        // SAFETY: only protocol participants export this exact versioned name.
        let register: extern "C" fn(*const GuiHostV2) -> bool =
            unsafe { std::mem::transmute(address) };
        let accepted = register(host);
        if accepted {
            registered += 1;
        } else {
            refused += 1;
        }
    }

    if refused == 0 {
        log::info!("Shared GUI: QoL host pulled {registered} deferred participant(s)");
    } else {
        log::warn!(
            "Shared GUI: QoL host pulled {registered} deferred participant(s); {refused} refused \
             registration"
        );
    }
}

/// Publishes the QoL host and registers callbacks chosen by [`prepare`] after the patch session
/// has installed.
pub(crate) fn activate() -> Result<(), String> {
    let pending = PENDING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    match pending {
        Some(PendingAction::Owner { callbacks, hover }) => {
            mark_owner();
            register_local(QOL, callbacks, hover)?;
            pull_participants();
            log::info!("Shared GUI: QoL shared GUI host v2 is active");
            Ok(())
        }
        Some(PendingAction::HoverOnly { callbacks, hover }) => {
            register_local(QOL, callbacks, Some(hover))
        }
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_roles_match_the_shared_protocol() {
        assert_eq!(ACES, 0);
        assert_eq!(CCU, 1);
        assert_eq!(ALLY, 2);
        assert_eq!(CARGO, 3);
        assert_eq!(SHIPWORKS, 4);
        assert_eq!(QOL, 5);
    }

    #[test]
    fn the_v2_host_extends_the_v1_layout_in_place() {
        assert_eq!(std::mem::offset_of!(GuiHostV2, v1), 0);
        assert_eq!(
            size_of::<GuiHostV1>(),
            3 * size_of::<usize>(),
            "three function pointers"
        );
        assert_eq!(
            std::mem::offset_of!(GuiHostV2, register_hover),
            3 * size_of::<usize>()
        );
        assert_eq!(
            std::mem::offset_of!(GuiHostV2, call_bottom_menu),
            4 * size_of::<usize>()
        );
    }

    #[test]
    fn the_bottom_menu_trampoline_has_the_original_thunk_at_offset_25() {
        let code = bottom_menu_trampoline_code();
        assert_eq!(&code[..4], &[0x48, 0x83, 0xEC, 0x28]);
        assert_eq!(&code[20..25], &[0x48, 0x83, 0xC4, 0x28, 0xC3]);
        assert_eq!(&code[25..32], &BOTTOM_MENU_STOLEN);
        assert_eq!(&code[32..38], &[0xFF, 0x25, 0, 0, 0, 0]);
        assert_eq!(
            u64::from_le_bytes(code[38..46].try_into().unwrap()),
            (BOTTOM_MENU_ENTRY + BOTTOM_MENU_STOLEN.len()) as u64
        );
        assert_eq!(BOTTOM_MENU_THUNK_OFFSET, 25);
    }

    #[test]
    fn the_click_hook_is_the_click_dispatcher_entry() {
        assert_eq!(CLICK_ENTRY, 0x14012f120);
        assert_eq!(
            CLICK_ENTRY + CLICK_STOLEN.len(),
            0x14012f13a,
            "continuation after the stolen prologue"
        );
        assert_eq!(
            &CLICK_STOLEN[..5],
            [0x40, 0x55, 0x53, 0x56, 0x57],
            "PUSH RBP; PUSH RBX; PUSH RSI; PUSH RDI"
        );
    }

    #[test]
    fn the_click_trampoline_jumps_past_the_replay_when_handled() {
        let code = click_trampoline_code();
        let jump_offset = code
            .windows(2)
            .position(|pair| pair[0] == 0x75)
            .expect("conditional jump");
        assert_eq!(code[jump_offset + 1] as usize, CLICK_STOLEN.len() + 14);
        assert_eq!(
            &code[jump_offset + 2..jump_offset + 2 + CLICK_STOLEN.len()],
            &CLICK_STOLEN
        );
        assert_eq!(*code.last().unwrap(), 0xC3);
    }
}
