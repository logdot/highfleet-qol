//! Native detours for the strategic-map fleet waypoint feature.

use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    sync::atomic::{AtomicBool, Ordering},
};

use patchy::{
    CallBridge, Condition, FlagPolicy, KeepReturn, PatchSession, StackAlignment, Trampoline,
};

use crate::fleet_waypoints::{native, queue, targets::*};

static PANICKED: AtomicBool = AtomicBool::new(false);

fn note_panic() {
    if !PANICKED.swap(true, Ordering::Relaxed) {
        log::error!("Fleet waypoints: a hook callback panicked; the feature is disabled");
    }
}

/// Shared GUI host click callback and legacy `GUI_ClickFunc` hook callback.
///
/// Arguments are the game's: `ctx`, `gui`, `button` (1 left, 2 right), and an unused fourth
/// register. Returns `true` when the click is swallowed.
pub(crate) unsafe extern "C" fn on_click(
    _ctx: usize,
    gui: usize,
    button: usize,
    _fourth: usize,
) -> bool {
    match catch_unwind(AssertUnwindSafe(|| unsafe { handle_click(gui, button) })) {
        Ok(handled) => handled,
        Err(_) => {
            note_panic();
            false
        }
    }
}

unsafe fn handle_click(gui: usize, button: usize) -> bool {
    if button != 2 || gui == 0 {
        return false;
    }

    let fleet = native::player_escadra();
    if fleet == 0 || native::map_mode_blocks_orders() {
        return false;
    }

    let Some(element) = native::map_element(gui) else {
        return false;
    };

    let world_point = unsafe { native::click_world_point(gui, element) };

    if native::ctrl_held() {
        let Some(point) = world_point else {
            return false;
        };
        unsafe { queue::append_waypoint(fleet, point) }
    } else {
        unsafe { queue::reset_queue_to_point(fleet, world_point) };
        false
    }
}

/// Legacy `GUI_ClickFunc` entry detour when no shared GUI host is installed.
pub(crate) fn click_entry_trampoline() -> Trampoline {
    let mut trampoline = Trampoline::new();

    // SAFETY: `ClickFunc` is entered with `RSP` 8 more than a multiple of 16, and the callback
    // takes the game's own argument registers unchanged.
    unsafe {
        trampoline.call(CallBridge {
            callback: on_click as *const (),
            incoming_stack: StackAlignment::Offset8,
            flags: FlagPolicy::KeepProduced,
            keep_return: KeepReturn::Rax,
            before_call: &[],
            after_call: &[0x84, 0xc0], // TEST AL,AL
        });
    }

    let handled = trampoline.new_label();
    trampoline.jump_if(Condition::NotEqual, handled);
    trampoline.bytes(&CLICK_STOLEN);
    trampoline.relative_jump(CLICK_CONTINUATION);

    trampoline
        .bind(handled)
        .expect("the handled label is bound once");
    trampoline.bytes(&[0xc3]); // RET - swallow ClickFunc
    trampoline
}

/// Fallback when another mod owns `ClickFunc`'s entry: wrap `HandleClick`'s `CALL ClickFunc`.
pub(crate) unsafe fn prepare_callsite_fallback(session: &mut PatchSession) -> Result<(), String> {
    // SAFETY: `CLICK_CALL_SITE` is the five-byte call ClickFunc in HandleClick.
    unsafe {
        session.patch_call(
            CLICK_CALL_SITE,
            5,
            CallBridge {
                callback: on_handle_click_call as *const (),
                incoming_stack: StackAlignment::Aligned16,
                flags: FlagPolicy::Preserve,
                keep_return: KeepReturn::Neither,
                before_call: &[],
                after_call: &[],
            },
        )
    }
    .map_err(|error| format!("HandleClick call-site wrapper not prepared: {error}"))?;
    Ok(())
}

unsafe extern "C" fn on_handle_click_call(context: usize, gui: usize, button: u32, value: f32) {
    if unsafe { on_click(context, gui, button as usize, value.to_bits() as usize) } {
        return;
    }
    let original: unsafe extern "C" fn(usize, usize, u32, f32) =
        unsafe { std::mem::transmute(CLICK_ENTRY) };
    // SAFETY: same arguments the original `CALL ClickFunc` at `CLICK_CALL_SITE` passes.
    unsafe { original(context, gui, button, value) };
}

unsafe extern "C" fn on_display_fleet(fleet: usize) {
    if catch_unwind(AssertUnwindSafe(|| unsafe {
        queue::draw_fleet_queue(fleet)
    }))
    .is_err()
    {
        note_panic();
    }
}

/// Mid-function detour in `displayLables`: draw the queued path, then replay the stolen load.
pub(crate) fn display_trampoline() -> Trampoline {
    let mut trampoline = Trampoline::new();
    // SAFETY: mid-function site: `RSP` is 16-byte aligned; `MOV RCX,fleet` sets the argument.
    unsafe {
        trampoline.call(CallBridge {
            callback: on_display_fleet as *const (),
            incoming_stack: StackAlignment::Aligned16,
            flags: FlagPolicy::Preserve,
            keep_return: KeepReturn::Neither,
            before_call: &DISPLAY_ARGUMENT_SETUP,
            after_call: &[],
        });
    }
    trampoline.bytes(&DISPLAY_STOLEN);
    trampoline.relative_jump(DISPLAY_CONTINUATION);
    trampoline
}

unsafe extern "C" fn on_waypoint_pop(fleet: usize) {
    if catch_unwind(AssertUnwindSafe(|| unsafe {
        queue::reinsert_loop_head(fleet)
    }))
    .is_err()
    {
        note_panic();
    }
}

fn pop_trampoline(stolen: &[u8], continuation: usize) -> Trampoline {
    let mut trampoline = Trampoline::new();
    // SAFETY: mid-function site: `RSP` is 16-byte aligned; `RSI` is the Escadra pointer.
    unsafe {
        trampoline.call(CallBridge {
            callback: on_waypoint_pop as *const (),
            incoming_stack: StackAlignment::Aligned16,
            flags: FlagPolicy::Preserve,
            keep_return: KeepReturn::Neither,
            before_call: &[0x48, 0x89, 0xf1], // MOV RCX,RSI
            after_call: &[],
        });
    }
    trampoline.bytes(stolen);
    trampoline.relative_jump(continuation);
    trampoline
}

pub(crate) fn pop_count_trampoline() -> Trampoline {
    pop_trampoline(&POP_COUNT_STOLEN, POP_COUNT_CONTINUATION)
}

pub(crate) fn pop_reach_trampoline() -> Trampoline {
    pop_trampoline(&POP_REACH_STOLEN, POP_REACH_CONTINUATION)
}

unsafe extern "C" fn on_escadra_destroyed(fleet: usize) {
    if catch_unwind(AssertUnwindSafe(|| queue::remove_fleet(fleet))).is_err() {
        note_panic();
    }
}

/// `Escadra_Destructor` entry detour: drop the per-fleet loop state, then replay the prologue.
pub(crate) fn destructor_trampoline() -> Trampoline {
    let mut trampoline = Trampoline::new();
    // SAFETY: function entry has `RSP` 8 more than a multiple of 16; `RCX` is the fleet pointer.
    unsafe {
        trampoline.call(CallBridge {
            callback: on_escadra_destroyed as *const (),
            incoming_stack: StackAlignment::Offset8,
            flags: FlagPolicy::Preserve,
            keep_return: KeepReturn::Neither,
            before_call: &[],
            after_call: &[],
        });
    }
    trampoline.bytes(&DESTRUCTOR_STOLEN);
    trampoline.relative_jump(DESTRUCTOR_CONTINUATION);
    trampoline
}

unsafe extern "C" fn on_check_skip_notification(fleet: usize) -> bool {
    catch_unwind(AssertUnwindSafe(|| unsafe {
        native::waypoint_count(fleet) > 0
    }))
    .unwrap_or(false)
}

/// Mid-function detour before `NO DESTINATION`: if the fleet still has queued waypoints after
/// popping the arrived point, jump past the `Gui_QueueCreatureText` call that freezes game time.
pub(crate) fn no_destination_trampoline() -> Trampoline {
    let mut trampoline = Trampoline::new();
    // SAFETY: mid-function site: `RSP` is 16-byte aligned; `RSI` is the Escadra pointer.
    unsafe {
        trampoline.call(CallBridge {
            callback: on_check_skip_notification as *const (),
            incoming_stack: StackAlignment::Aligned16,
            flags: FlagPolicy::KeepProduced,
            keep_return: KeepReturn::Neither,
            before_call: &[0x48, 0x89, 0xf1], // MOV RCX,RSI
            after_call: &[0x84, 0xc0],        // TEST AL,AL
        });
    }

    let skip = trampoline.new_label();
    trampoline.jump_if(Condition::NotEqual, skip);
    trampoline.bytes(&NO_DEST_STOLEN);
    trampoline.relative_jump(NO_DEST_CONTINUATION);

    trampoline.bind(skip).expect("the skip label is bound once");
    trampoline.relative_jump(NO_DEST_SKIP);
    trampoline
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_stolen_bytes_have_the_expected_lengths() {
        assert_eq!(CLICK_STOLEN.len(), 26);
        assert_eq!(DISPLAY_STOLEN.len(), 9);
        assert_eq!(POP_COUNT_STOLEN.len(), 7);
        assert_eq!(POP_REACH_STOLEN.len(), 8);
        assert_eq!(DESTRUCTOR_STOLEN.len(), 5);
        assert_eq!(NO_DEST_STOLEN.len(), 8);
    }

    #[test]
    fn all_trampolines_resolve_their_jumps() {
        let base = 0x1_4011_0000usize;
        for (name, trampoline) in [
            ("click", click_entry_trampoline()),
            ("display", display_trampoline()),
            ("pop-count", pop_count_trampoline()),
            ("pop-reach", pop_reach_trampoline()),
            ("destructor", destructor_trampoline()),
            ("no-destination", no_destination_trampoline()),
        ] {
            assert!(
                trampoline.build(base).is_ok(),
                "{name} trampoline did not build"
            );
        }
    }
}
