//! The length of one game frame, shared by the fixes that make behaviour frame-rate independent.
//!
//! The game stores `1 / CORE_FRAMERATE` in a float once per frame, which is the length of the frame in seconds.
//! It is `0.02` at the vanilla `CORE_FRAMERATE` of 50 (see [`VANILLA_FRAMERATE`]) and `0.0033` at the 300 a fast machine writes back to `Config.ini`.
//! The value is `0.0` while the game clock is frozen.

/// Makes the engine anti-tilt torque independent of the frame rate.
pub mod antitilt;
/// Makes the G-force blackout behave the same at any frame rate.
pub mod blackout;

/// `50.0`, the `CORE_FRAMERATE` the vanilla per-frame behaviour is defined for.
pub const VANILLA_FRAMERATE: f32 = 50.0;

#[cfg(not(feature = "1_151"))]
mod v1_163 {
    /// `time_related_global_`, the frame length in seconds.
    pub const FRAME_LENGTH: *const f32 = 0x1_403c_126c as *const f32;
}

#[cfg(feature = "1_151")]
mod v1_151 {
    /// `time_related_global_`, the frame length in seconds.
    pub const FRAME_LENGTH: *const f32 = 0x1_4039_1184 as *const f32;
}

#[cfg(feature = "1_151")]
use v1_151 as imp;
#[cfg(not(feature = "1_151"))]
use v1_163 as imp;

/// Reads the current frame length in seconds.
///
/// # Safety
///
/// The game must be running, because this reads one of its globals.
pub unsafe fn frame_length() -> f32 {
    // SAFETY: the running game owns this global, which holds the frame length in seconds.
    unsafe { imp::FRAME_LENGTH.read() }
}
