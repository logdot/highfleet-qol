//! Shared GUI host v2 participation (the protocol owned by `highfleet-qol` / `highfleet-allies`).
//!
//! `GUI_ClickFunc` can have only one native entry detour. The first mod to own it exports
//! `hf_allies_gui_host_v2` with a callback table; other mods register a role. Role 6 is free in
//! the v2 protocol (0 ACES, 1 CCU, 2 ALLY, 3 CARGO, 4 SHIPWORKS, 5 QOL).
//!
//! When an existing v2 host is present (for example some other installed mod owns it), QoL's
//! fleet waypoint feature registers with it instead of installing a conflicting entry detour.

#![allow(dead_code)]

use std::mem::{size_of, size_of_val};

use windows_sys::Win32::{
    Foundation::HMODULE,
    System::{
        LibraryLoader::GetProcAddress, ProcessStatus::K32EnumProcessModules,
        Threading::GetCurrentProcess,
    },
};

pub(crate) const FLEET_WAYPOINTS: usize = 6;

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

pub(crate) type HoverFn = unsafe extern "C" fn(usize, usize) -> i32;

#[repr(C)]
pub(crate) struct GuiHostV2 {
    v1: GuiHostV1,
    register_hover: unsafe extern "C" fn(usize, Option<HoverFn>) -> bool,
    call_bottom_menu: unsafe extern "C" fn(usize, usize) -> u8,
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

/// Registers callbacks with an existing v2 host.
pub(crate) fn register_with(
    host: HostRef,
    role: usize,
    callbacks: Callbacks,
) -> Result<(), String> {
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
    Ok(())
}

unsafe extern "C" fn noop_tick() {}

pub(crate) fn fleet_waypoint_callbacks() -> Callbacks {
    Callbacks {
        tick: noop_tick,
        click: crate::fleet_waypoints::hooks::on_click,
        swap_mask: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_waypoint_role_is_free_in_the_v2_protocol() {
        assert_eq!(FLEET_WAYPOINTS, 6);
        assert!(FLEET_WAYPOINTS < 8);
    }
}
