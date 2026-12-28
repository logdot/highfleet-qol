//! Native startup logos: restore them on Steam 1.163, or skip them on Steam 1.151.
//! The title tail and state-machine evidence is documented in hf_intro/README.md.

#[cfg(not(feature = "1_151"))]
use std::ptr;

use patchy::{PatchSession, Result};

#[cfg(not(feature = "1_151"))]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(not(feature = "1_151"))]
use patchy::{CallBridge, FlagPolicy, KeepReturn, StackAlignment, Trampoline};

#[cfg(not(feature = "1_151"))]
use windows_sys::Win32::{
    System::Threading::GetCurrentProcessId,
    UI::{
        Input::KeyboardAndMouse::GetAsyncKeyState,
        WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
    },
};

#[cfg(not(feature = "1_151"))]
const SKIP_BLOCK: usize = 0x1402ade6e;
#[cfg(not(feature = "1_151"))]
const SKIP_BRANCH: usize = SKIP_BLOCK + 15;
#[cfg(not(feature = "1_151"))]
const EPILOGUE: usize = 0x1402c7562;
#[cfg(not(feature = "1_151"))]
const SCENE_STATE: usize = 0x147fc6fc4;
#[cfg(not(feature = "1_151"))]
const MENU_STATE: i32 = 8;
#[cfg(not(feature = "1_151"))]
const KEY_DOWN_MASK: u16 = 0x8000;
#[cfg(not(feature = "1_151"))]
const VIRTUAL_KEY_COUNT: usize = 256;

#[cfg(not(feature = "1_151"))]
static PREVIOUS_KEYS: [AtomicBool; VIRTUAL_KEY_COUNT] =
    [const { AtomicBool::new(false) }; VIRTUAL_KEY_COUNT];
#[cfg(not(feature = "1_151"))]
static WAS_FOREGROUND: AtomicBool = AtomicBool::new(false);

#[cfg(not(feature = "1_151"))]
fn game_window_is_foreground() -> bool {
    // SAFETY: The foreground window handle is owned by the window manager and
    // may be null; the process id is written to a valid local variable.
    let window = unsafe { GetForegroundWindow() };
    if window.is_null() {
        return false;
    }

    let mut process_id = 0u32;
    // SAFETY: `window` is a live handle and `process_id` points to writable
    // storage for the process identifier.
    unsafe { GetWindowThreadProcessId(window, &mut process_id) };

    // SAFETY: GetCurrentProcessId takes no arguments and always succeeds.
    process_id == unsafe { GetCurrentProcessId() }
}

#[cfg(not(feature = "1_151"))]
fn poll_keys(detect_press: bool) -> bool {
    let mut pressed = false;

    // Track every key even while unfocused, so a held key does not count as a
    // fresh press when the window regains focus. Mouse buttons are virtual keys too.
    for (code, previous) in PREVIOUS_KEYS.iter().enumerate().skip(1) {
        // SAFETY: GetAsyncKeyState accepts virtual-key codes without pointer arguments.
        // Its high bit indicates whether the key is currently down.
        let down = unsafe { GetAsyncKeyState(code as i32) } as u16 & KEY_DOWN_MASK != 0;
        let was_down = previous.swap(down, Ordering::Relaxed);
        if detect_press && down && !was_down {
            pressed = true;
        }
    }

    pressed
}

#[cfg(not(feature = "1_151"))]
unsafe extern "C" fn skip_title_on_input() {
    // SAFETY: The verified 1.163 title block addresses this global; the hook runs
    // on the same title thread as the original state clamp.
    let state = unsafe { ptr::read_volatile(SCENE_STATE as *const i32) };
    if state >= MENU_STATE {
        return;
    }

    let foreground = game_window_is_foreground();
    let was_foreground = WAS_FOREGROUND.swap(foreground, Ordering::Relaxed);

    // Input outside the game window belongs to another application. The frame
    // that gains focus also samples the activation click as a baseline instead
    // of treating it as a skip request, so no timed grace period is needed.
    let pressed = poll_keys(foreground && was_foreground);
    if !pressed {
        return;
    }

    // SAFETY: This is the same title-thread global and value used by the
    // verified native clamp.
    unsafe { ptr::write_volatile(SCENE_STATE as *mut i32, MENU_STATE) };
    log::info!("Intro skip pressed");
}

/// Restore the native 1.163 logos and let a fresh input skip them.
#[cfg(not(feature = "1_151"))]
pub unsafe fn prepare(session: &mut PatchSession) -> Result {
    // SAFETY: This hook assumes Steam 1.163's documented six-byte branch and
    // epilogue. RSP is 16-byte aligned at the branch and the callback takes no arguments.
    unsafe {
        session.detour_trampoline(SKIP_BRANCH, 6, |_| {
            let mut trampoline = Trampoline::new();
            trampoline.call(CallBridge {
                callback: skip_title_on_input as *const (),
                incoming_stack: StackAlignment::Aligned16,
                flags: FlagPolicy::Preserve,
                keep_return: KeepReturn::Neither,
                before_call: &[],
                after_call: &[],
            });
            trampoline.relative_jump(EPILOGUE);
            Ok(trampoline)
        })?;
    }

    log::info!("Prepared keyboard-skippable native intro");
    Ok(())
}

/// Six-byte `JZ` that skips the title tail clamp when the HIDS entity list is empty.
#[cfg(feature = "1_151")]
const INTRO_TAIL_BRANCH: usize = 0x14028aca6;

/// Skip the native 1.151 logos by running the stock clamp on every title frame.
#[cfg(feature = "1_151")]
pub unsafe fn prepare_disable(session: &mut PatchSession) -> Result {
    // SAFETY: The instruction is one complete six-byte branch. With the branch
    // removed, the following clamp raises the title state to the menu state (8),
    // using the dispatch's own EBX value, exactly like the native entity-list path.
    unsafe { session.overwrite(INTRO_TAIL_BRANCH, &[0x90; 6])? };

    log::info!("Prepared native intro skip");
    Ok(())
}
