//! Fleet waypoint queues for the strategic map.
//!
//! `Ctrl+RMB` queues a multi-point path for the selected player ship escadra, matching the map
//! aircraft groups: plain `RMB` replaces the path with a single point, `Ctrl+RMB` appends, and
//! placing a new point near an earlier waypoint turns the tail of the queue into a loop.
//!
//! The engine's own `Escadra::waypoints` list (`+0x318`) is reused, so `UpdateStrategicFleet`
//! follows the queue, handles takeoff, fuel and landings exactly as it does for AI routes.
//! The feature only adds the click handling, the loop re-insert, and the map path lines.
//!
//! On Steam 1.163 the click callback is dispatched by QoL's own shared GUI host; when QoL skips
//! its host (or on Steam 1.151) the feature joins an existing shared GUI host v2, wraps
//! `HandleClick`'s call site, or installs its own `GUI_ClickFunc` entry detour.

mod gui_host;
mod hooks;
mod native;
mod queue;
mod targets;

#[cfg(not(feature = "1_151"))]
pub(crate) use hooks::on_click;

use std::sync::Mutex;

use patchy::{PatchSession, Trampoline};

use gui_host::HostRef;

const IMAGE_BASE: usize = 0x1_4000_0000;
const _: () = assert!(IMAGE_BASE == 0x140000000);

/// Waits for `bytes` to appear at `address` (the Steam build unpacks itself during loader start).
fn wait_for(address: usize, bytes: &[u8]) -> Result<(), String> {
    let mut problem = String::from("not readable");

    for attempt in 0..=20 {
        // SAFETY: the image is mapped while the game runs; the slice is only compared.
        let current = unsafe { std::slice::from_raw_parts(address as *const u8, bytes.len()) };
        if current == bytes {
            if attempt > 0 {
                log::info!("Fleet waypoints: {address:#x} matched after {attempt} retr(ies)");
            }
            return Ok(());
        }
        problem = format!(
            "bytes {current:02x?} differ from the {} build",
            targets::VERSION_LABEL
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }

    Err(format!("{address:#x}: {problem}; not patched"))
}

/// True when all bytes at `address` equal `expected`.
fn bytes_match(address: usize, expected: &[u8]) -> bool {
    // SAFETY: the .text section is mapped readable for the whole process.
    unsafe { std::slice::from_raw_parts(address as *const u8, expected.len()) == expected }
}

/// Waits briefly for the unpacker, then reports whether `ClickFunc`'s entry is still vanilla.
fn click_entry_is_vanilla() -> bool {
    for attempt in 0..=20 {
        if bytes_match(targets::CLICK_ENTRY, &targets::CLICK_STOLEN) {
            if attempt > 0 {
                log::info!("Fleet waypoints: ClickFunc entry matched after {attempt} retr(ies)");
            }
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

#[derive(Clone, Copy)]
enum ClickPlan {
    Hosted,
    Join(HostRef),
    LegacyEntry,
    LegacyCallSite,
}

static PENDING: Mutex<Option<ClickPlan>> = Mutex::new(None);

fn store_pending(plan: ClickPlan) -> Result<(), String> {
    let mut pending = PENDING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if pending.is_some() {
        return Err("fleet waypoint click hook is already prepared".into());
    }
    *pending = Some(plan);
    Ok(())
}

fn detour(
    session: &mut PatchSession,
    address: usize,
    stolen_len: usize,
    trampoline: Trampoline,
) -> Result<(), String> {
    // SAFETY: the stolen bytes were verified by `wait_for` in `prepare`.
    unsafe { session.detour_trampoline(address, stolen_len, |_| Ok(trampoline)) }
        .map_err(|error| format!("detour at {address:#x} not prepared: {error}"))?;
    Ok(())
}

/// Stages the strategic-map waypoint hooks in `session` while keeping the click plan pending
/// until [`activate`] runs after the patch session has installed.
pub(crate) unsafe fn prepare(session: &mut PatchSession) -> Result<(), String> {
    wait_for(targets::DISPLAY_SITE, &targets::DISPLAY_STOLEN)?;
    wait_for(targets::POP_COUNT_SITE, &targets::POP_COUNT_STOLEN)?;
    wait_for(targets::POP_REACH_SITE, &targets::POP_REACH_STOLEN)?;
    wait_for(targets::DESTRUCTOR_SITE, &targets::DESTRUCTOR_STOLEN)?;
    wait_for(targets::NO_DEST_SITE, &targets::NO_DEST_STOLEN)?;

    let existing_host = match gui_host::find_host() {
        Ok(host) => host,
        Err(error) => {
            log::warn!("Fleet waypoints: {error}; using a local click hook");
            None
        }
    };

    #[cfg(not(feature = "1_151"))]
    let qol_hosts_clicks = crate::gui_hooks::will_dispatch_clicks();
    #[cfg(feature = "1_151")]
    let qol_hosts_clicks = false;

    let click_plan = if qol_hosts_clicks {
        ClickPlan::Hosted
    } else {
        match existing_host {
            Some(host @ HostRef::V2(_)) => ClickPlan::Join(host),
            Some(HostRef::V1(_)) => {
                log::warn!(
                    "Fleet waypoints: a v1 shared GUI host owns ClickFunc; using the HandleClick \
                     call-site click wrapper"
                );
                ClickPlan::LegacyCallSite
            }
            None if click_entry_is_vanilla() => ClickPlan::LegacyEntry,
            None => {
                log::warn!(
                    "Fleet waypoints: ClickFunc entry is already hooked by another mod; using the \
                     HandleClick call-site click wrapper"
                );
                ClickPlan::LegacyCallSite
            }
        }
    };

    detour(
        session,
        targets::DISPLAY_SITE,
        targets::DISPLAY_STOLEN.len(),
        hooks::display_trampoline(),
    )?;
    detour(
        session,
        targets::POP_COUNT_SITE,
        targets::POP_COUNT_STOLEN.len(),
        hooks::pop_count_trampoline(),
    )?;
    detour(
        session,
        targets::POP_REACH_SITE,
        targets::POP_REACH_STOLEN.len(),
        hooks::pop_reach_trampoline(),
    )?;
    detour(
        session,
        targets::DESTRUCTOR_SITE,
        targets::DESTRUCTOR_STOLEN.len(),
        hooks::destructor_trampoline(),
    )?;
    detour(
        session,
        targets::NO_DEST_SITE,
        targets::NO_DEST_STOLEN.len(),
        hooks::no_destination_trampoline(),
    )?;

    match click_plan {
        ClickPlan::LegacyEntry => {
            detour(
                session,
                targets::CLICK_ENTRY,
                targets::CLICK_STOLEN.len(),
                hooks::click_entry_trampoline(),
            )?;
        }
        ClickPlan::LegacyCallSite => {
            wait_for(targets::CLICK_CALL_SITE, &targets::CLICK_CALL_STOLEN)?;
            // SAFETY: verified five-byte `CALL ClickFunc` in HandleClick.
            unsafe { hooks::prepare_callsite_fallback(session) }?;
        }
        ClickPlan::Join(_) | ClickPlan::Hosted => {}
    }

    store_pending(click_plan)?;
    Ok(())
}

/// Publishes the prepared click plan after the patch session has installed.
pub(crate) fn activate() -> Result<(), String> {
    let pending = PENDING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();

    let Some(plan) = pending else {
        return Ok(());
    };

    match plan {
        ClickPlan::Hosted => {
            log::info!("Fleet waypoints: click callback dispatched by QoL's shared GUI host");
        }
        ClickPlan::Join(host) => {
            gui_host::register_with(
                host,
                gui_host::FLEET_WAYPOINTS,
                gui_host::fleet_waypoint_callbacks(),
            )?;
            log::info!("Fleet waypoints: joined the existing shared GUI host (v2)");
        }
        ClickPlan::LegacyEntry => {
            log::info!("Fleet waypoints: ClickFunc entry click hook active (no shared GUI host)");
        }
        ClickPlan::LegacyCallSite => {
            log::info!("Fleet waypoints: HandleClick call-site click wrapper active");
        }
    }

    log::info!(
        "Fleet waypoints: installed (display {:#x}, pop {:#x}/{:#x}, destructor {:#x}, \
         no-destination guard {:#x})",
        targets::DISPLAY_SITE,
        targets::POP_COUNT_SITE,
        targets::POP_REACH_SITE,
        targets::DESTRUCTOR_SITE,
        targets::NO_DEST_SITE
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_image_base_is_the_shared_one() {
        assert_eq!(IMAGE_BASE, 0x140000000);
    }

    #[test]
    fn the_target_version_is_explicit() {
        assert!(targets::VERSION_LABEL == "Steam 1.163" || targets::VERSION_LABEL == "Steam 1.151");
        assert_eq!(targets::DISPLAY_ARGUMENT_SETUP.len(), 3);
        assert_eq!(targets::POP_COUNT_STOLEN.len(), 7);
        assert_eq!(targets::POP_REACH_STOLEN.len(), 8);
    }
}
