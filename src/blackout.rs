//! Makes the G-force blackout build up at the same speed at any frame rate.
//!
//! `combatEvents` raises the `PLAYER_BLACKOUT` overlay once per frame, from the distance the player's hull moved since the previous frame.
//! It divides that distance by the frame length to get the hull's speed, but then adds the resulting gain as a per-frame constant, so the overlay fills `fps / 50` times faster than the game intends at any frame rate above the vanilla 50.
//! The decay is not affected, because it is already multiplied by the frame length.
//!
//! The trampoline replaces the whole accumulation with a call to [`accumulate`], which turns the vanilla per-frame gain into a per-second rate and scales the step, decay included, by the frame length.
//! At the vanilla frame rate the arithmetic is unchanged: the `0.02` per frame is one unit per second and the decay is `0.5` per second.
//!
//! `enable_g_force_blackout: false` installs the same site with [`accumulate_without_gain`] instead, which multiplies the gain by `0.0`.
//! The level then only decays at the game's own rate, so the overlay never darkens and its breathing sounds stay at zero volume.
//!
//! Steam 1.163 keeps the hull speed in `XMM0`, which is already the callback's first argument.
//! Steam 1.151 keeps it in `XMM6`, so its bridge moves the speed out and the advanced level back.
//! Both sites resume at the game's own clamp, which writes the level to the accumulator the callback reads.

use patchy::{
    CallBridge, DetourSite, FlagPolicy, KeepReturn, PatchSession, Result, StackAlignment,
    Trampoline,
};

use crate::frame_time::{self, VANILLA_FRAMERATE};

/// `800000.0`, the vanilla divisor of the squared hull speed in the gain term (`0x140374AC0`).
const GAIN_DIVISOR: f32 = 800_000.0;

/// `0.02`, the vanilla gain added per frame (`0x140354674`).
const GAIN_PER_FRAME: f32 = 0.02;

/// `0.5`, the vanilla decay per second (`0x1403527A4`).
const DECAY_PER_SECOND: f32 = 0.5;

/// `1.0`, the scale of the vanilla gain.
const FULL_GAIN: f32 = 1.0;

/// `0.0`, the gain scale of `enable_g_force_blackout: false`, which leaves only the decay.
const NO_GAIN: f32 = 0.0;

#[cfg(not(feature = "1_151"))]
mod v1_163 {
    /// The accumulation block: `MULSS XMM0, XMM0` through `SUBSS XMM0, XMM8`.
    ///
    /// The span is 42 bytes of whole instructions.
    pub(super) const HOOK: usize = 0x1_4029_ab29;
    /// Size of that block, which the callback replaces instead of replaying.
    pub(super) const STOLEN_SIZE: usize = 42;
    /// `breathAcceleration_`, the blackout level the overlay and the breathing sounds use.
    pub(super) const ACCUMULATOR: usize = 0x1_43a1_1934;
    /// `XMM0` already holds the hull speed.
    pub(super) const BEFORE_CALL: &[u8] = &[];
    /// The callback's result already lands in the `XMM0` the resumed clamp reads.
    pub(super) const AFTER_CALL: &[u8] = &[];
}

#[cfg(feature = "1_151")]
mod v1_151 {
    /// The accumulation block: `MULSS XMM6, XMM6` through `SUBSS XMM6, XMM9`.
    ///
    /// The span is 42 bytes of whole instructions.
    pub(super) const HOOK: usize = 0x1_4027_7e17;
    /// Size of that block, which the callback replaces instead of replaying.
    pub(super) const STOLEN_SIZE: usize = 42;
    /// `breathAcceleration_`, the blackout level the overlay and the breathing sounds use.
    pub(super) const ACCUMULATOR: usize = 0x1_4392_20e4;

    /// `MOVAPS XMM0, XMM6`: moves the hull speed into the callback's first argument.
    const MOVE_SPEED_TO_ARGUMENT: [u8; 3] = [0x0F, 0x28, 0xC6];

    /// `MOVAPS XMM6, XMM0`: moves the advanced level into the register the resumed code reads.
    const MOVE_RESULT_TO_LEVEL: [u8; 3] = [0x0F, 0x28, 0xF0];

    /// `XMM6` holds the hull speed.
    pub(super) const BEFORE_CALL: &[u8] = &MOVE_SPEED_TO_ARGUMENT;
    /// The resumed clamp reads the level from `XMM6`.
    pub(super) const AFTER_CALL: &[u8] = &MOVE_RESULT_TO_LEVEL;
}

#[cfg(feature = "1_151")]
use v1_151 as imp;
#[cfg(not(feature = "1_151"))]
use v1_163 as imp;

/// The vanilla gain, which is added once per frame, expressed as a per-second rate.
fn gain_per_second(hull_speed: f32) -> f32 {
    (hull_speed * hull_speed / GAIN_DIVISOR).min(GAIN_PER_FRAME) * VANILLA_FRAMERATE
}

/// Advances the blackout level by one frame of `frame_length` seconds.
///
/// `gain_scale` multiplies the vanilla gain, so [`NO_GAIN`] leaves the game's own decay and turns the blackout off.
fn advance(level: f32, hull_speed: f32, frame_length: f32, gain_scale: f32) -> f32 {
    level + (gain_per_second(hull_speed) * gain_scale - DECAY_PER_SECOND) * frame_length
}

/// Reads the blackout level and the frame length, then returns the level after one frame with `gain_scale`.
///
/// # Safety
///
/// The game must be running, because this reads its globals.
unsafe fn advance_with(hull_speed: f32, gain_scale: f32) -> f32 {
    // SAFETY: the running game owns both globals: the level of the blackout overlay and the frame length in seconds.
    let (level, frame_length) = unsafe {
        (
            (imp::ACCUMULATOR as *const f32).read(),
            frame_time::frame_length(),
        )
    };

    advance(level, hull_speed, frame_length, gain_scale)
}

/// Advances the blackout level with the vanilla gain, in `XMM0`.
///
/// # Safety
///
/// The game must be running, because this reads its globals.
unsafe extern "C" fn accumulate(hull_speed: f32) -> f32 {
    // SAFETY: the caller is the game, which is running.
    unsafe { advance_with(hull_speed, FULL_GAIN) }
}

/// Advances the blackout level without any gain, so it can only decay, in `XMM0`.
///
/// # Safety
///
/// The game must be running, because this reads its globals.
unsafe extern "C" fn accumulate_without_gain(hull_speed: f32) -> f32 {
    // SAFETY: the caller is the game, which is running.
    unsafe { advance_with(hull_speed, NO_GAIN) }
}

/// Builds a trampoline that advances the blackout level with `callback` and resumes the game.
fn trampoline(site: DetourSite, callback: unsafe extern "C" fn(f32) -> f32) -> Result<Trampoline> {
    let mut trampoline = Trampoline::new();

    // SAFETY: the site runs inside the function body, where `RSP` is 16-byte aligned, and the bridge
    // keeps every volatile register except the `XMM0` that carries the result.
    unsafe {
        trampoline.call(CallBridge {
            callback: callback as *const (),
            incoming_stack: StackAlignment::Aligned16,
            flags: FlagPolicy::Preserve,
            keep_return: KeepReturn::Xmm0,
            before_call: imp::BEFORE_CALL,
            after_call: imp::AFTER_CALL,
        });
    }

    // The callback replaces the vanilla accumulation instead of replaying it.
    site.resume(&mut trampoline);

    Ok(trampoline)
}

/// Prepares a blackout patch that accumulates through `callback` and logs `message`.
///
/// # Safety
///
/// The hook address must belong to the running game image.
/// The caller must not install this patch while another thread is executing the patched code.
unsafe fn install(
    session: &mut PatchSession,
    callback: unsafe extern "C" fn(f32) -> f32,
    message: &str,
) -> Result {
    session.detour_trampoline(imp::HOOK, imp::STOLEN_SIZE, |site| {
        trampoline(site, callback)
    })?;
    log::info!("{message}");
    Ok(())
}

/// Prepares the frame-rate-independent G-force blackout.
///
/// # Safety
///
/// The hook address must belong to the running game image.
/// The caller must not install this patch while another thread is executing the patched code.
pub unsafe fn patch_blackout(session: &mut PatchSession) -> Result {
    // SAFETY: the caller guarantees the hook address and the quiet installation.
    unsafe {
        install(
            session,
            accumulate,
            "G-force blackout now builds up with the frame time (unchanged at 50 fps)",
        )
    }
}

/// Prepares the G-force blackout suppression behind `enable_g_force_blackout`.
///
/// # Safety
///
/// The hook address must belong to the running game image.
/// The caller must not install this patch while another thread is executing the patched code.
pub unsafe fn patch_blackout_off(session: &mut PatchSession) -> Result {
    // SAFETY: the caller guarantees the hook address and the quiet installation.
    unsafe {
        install(
            session,
            accumulate_without_gain,
            "G-force blackout disabled",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The vanilla accumulation, which adds the gain per frame before scaling the decay.
    fn vanilla_advance(level: f32, hull_speed: f32, frame_length: f32) -> f32 {
        let gain = (hull_speed * hull_speed / GAIN_DIVISOR).min(GAIN_PER_FRAME);

        level + gain - DECAY_PER_SECOND * frame_length
    }

    #[test]
    fn the_step_matches_vanilla_at_the_vanilla_frame_rate() {
        let frame_length = 1.0 / VANILLA_FRAMERATE;

        for hull_speed in [0.0, 50.0, 100.0, 300.0, 5000.0] {
            let scaled = advance(0.25, hull_speed, frame_length, FULL_GAIN);
            let vanilla = vanilla_advance(0.25, hull_speed, frame_length);

            // The two orders round differently, so compare with a tolerance instead of exactly.
            assert!((scaled - vanilla).abs() < 1e-7, "{hull_speed}");
        }
    }

    #[test]
    fn one_second_of_flying_builds_the_same_blackout_at_any_frame_rate() {
        let at_50fps: f32 = (0..50).fold(0.0, |level, _| {
            advance(level, 300.0, 1.0 / VANILLA_FRAMERATE, FULL_GAIN)
        });
        let at_100fps: f32 = (0..100).fold(0.0, |level, _| {
            advance(level, 300.0, 1.0 / 100.0, FULL_GAIN)
        });

        assert!((at_50fps - at_100fps).abs() < 1e-6);
        assert!(at_50fps > 0.0);
    }

    #[test]
    fn a_zero_gain_never_raises_the_blackout() {
        let frame_length = 1.0 / VANILLA_FRAMERATE;

        // Any speed leaves only the vanilla decay behind.
        let decayed = advance(0.5, 5000.0, frame_length, NO_GAIN);
        assert!((decayed - (0.5 - DECAY_PER_SECOND * frame_length)).abs() < 1e-7);

        // An empty level would clamp to the game's own zero instead of filling.
        assert!(advance(0.0, 5000.0, frame_length, NO_GAIN) < 0.0);
    }

    #[test]
    fn a_frozen_clock_freezes_the_blackout() {
        assert_eq!(advance(0.25, 5000.0, 0.0, FULL_GAIN), 0.25);
    }
}
