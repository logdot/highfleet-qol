//! Overrides each aircraft's maneuverability with a configured maximum turn rate.
//!
//! The game computes the turning force inside `Aircraft_ApplyFlightForces`
//! (`0x140009DB0` on 1.163, `0x140009800` on 1.151).
//! At the linear-impulse call the perpendicular component of the impulse is rescaled so the
//! plane's maximum turn rate equals its configured `agility` in radians per second, independent
//! of linear speed.
//! The parallel component, speed bleed, dive bonus and speed ramp stay vanilla.
//! The hook also runs inside the AI's two-second trajectory rollouts, so avoidance sees the same
//! handling.
//! Planes without `agility` keep the vanilla calculation, and the hook is only installed when at
//! least one plane has a configured value.

use std::{collections::HashMap, sync::OnceLock};

use highfleet::general::CVec;
#[cfg(feature = "1_151")]
use highfleet::general::EscadraString;
#[cfg(feature = "1_151")]
use highfleet::v1_151::Body;
#[cfg(not(feature = "1_151"))]
use highfleet::v1_163::{Body, PartStats};
use patchy::{
    CallBridge, DetourSite, FlagPolicy, KeepReturn, PatchSession, Result, StackAlignment,
    Trampoline,
};

use crate::{frame_time, structs::aircraft_logic::AircraftLogic};

/// `CALL qword ptr [RAX+0x190]` to the body's linear-impulse method inside
/// `Aircraft_ApplyFlightForces`.
#[cfg(not(feature = "1_151"))]
const HOOK_ADDRESS: usize = 0x14000a2a3;
/// `CALL qword ptr [RAX+0x188]` to the body's linear-impulse method inside
/// `Aircraft_ApplyFlightForces`.
#[cfg(feature = "1_151")]
const HOOK_ADDRESS: usize = 0x140009cf3;

/// The overwritten call instruction, six bytes with no RIP-relative operand.
const HOOK_SIZE: usize = 6;

/// `StatListBase`, the live `CVec<*mut PartStats>` indexed by `Body::part_index`.
#[cfg(not(feature = "1_151"))]
const STAT_LIST_BASE: usize = 0x143a33bf0;
/// `ShipParts`, the live `CVec<*mut ShipPart>` indexed by `Body::part_index`.
#[cfg(feature = "1_151")]
const STAT_LIST_BASE: usize = 0x14395a700;

/// The 1.151 `ShipPart` record at the `m_oid` field offset.
#[cfg(feature = "1_151")]
#[repr(C)]
struct PartStats {
    _prefix: [u8; 0x48],
    oid: EscadraString,
}

#[cfg(feature = "1_151")]
const _: () = assert!(std::mem::offset_of!(PartStats, oid) == 0x48);

/// `Aircraft_ApplyFlightForces` clamps the steering lead to 10 degrees in active flight.
#[cfg(test)]
const MAX_STEER_LEAD: f32 = 0.17453294;

/// `0.5 * (1 + MAX_STEER_LEAD)^2 * sin(MAX_STEER_LEAD)`, the vanilla perpendicular `dv` factor
/// at the maximum steering lead.
const MAX_VANILLA_TURN_FACTOR: f32 = 0.11977624;

/// Lowest speed at which the velocity direction is defined; vanilla also ignores speeds at or
/// below 5 units per second.
const MIN_DIRECTION_SPEED_SQUARED: f32 = 25.0;

/// `Aircraft_UpdateSpeed` never returns a speed command below this value.
const MIN_SPEED_COMMAND: f32 = 100.0;

/// Per-stats value meaning that the plane has no configured override.
const NO_AGILITY: f32 = -1.0;

/// `LEA R8, [RSP+0xF0]`, the address of the `dv_vec * mass` impulse on the caller's stack.
const LEA_R8_IMPULSE: [u8; 8] = [0x4c, 0x8d, 0x84, 0x24, 0xf0, 0x00, 0x00, 0x00];

/// `MOV RCX, RDI; MOV RDX, RBX`: forward the Body and AircraftLogic to the callback.
const PASS_BODY_AND_LOGIC: [u8; 6] = [
    0x48, 0x89, 0xf9, // MOV RCX, RDI
    0x48, 0x89, 0xda, // MOV RDX, RBX
];

/// The two floats written through the impulse pointer before the original call.
#[repr(C)]
#[derive(Clone, Copy)]
struct Impulse {
    x: f32,
    y: f32,
}

static PLANE_AGILITY: OnceLock<Box<[f32]>> = OnceLock::new();

/// Records the configured per-plane agility values and maps them to live stats indices.
///
/// # Safety
///
/// The live stats table must be initialized, which is true when QoL's `init` runs.
pub(crate) unsafe fn install_plane_agility(configured: HashMap<String, f32>) {
    let mut overrides = HashMap::new();
    for (plane_name, agility) in configured {
        if !is_valid_agility(agility) {
            log::warn!(
                "plane_agility: ignoring invalid agility {agility} for plane '{plane_name}'; using vanilla"
            );
            continue;
        }
        overrides.insert(plane_name, agility);
    }

    if overrides.is_empty() {
        if PLANE_AGILITY.set(Box::new([])).is_err() {
            log::error!("plane_agility: aircraft agility definitions were already initialized");
        }
        return;
    }

    // SAFETY: the running game owns the stats table, and `init` runs after the game loaded it.
    let stats_list = unsafe { &*(STAT_LIST_BASE as *const CVec<*mut PartStats>) };
    let stats = stats_list.as_slice();
    let mut table = vec![NO_AGILITY; stats.len()];
    let mut matched = HashMap::new();

    for (index, &stats_ptr) in stats.iter().enumerate() {
        if stats_ptr.is_null() {
            continue;
        }

        // SAFETY: a non-null stats entry belongs to the game and stays alive for the session.
        let oid = unsafe { (*stats_ptr).oid.get_string() };
        let Some(&agility) = overrides.get(oid) else {
            continue;
        };

        table[index] = agility;
        matched.insert(oid.to_owned(), ());
    }

    for plane_name in overrides.keys() {
        if !matched.contains_key(plane_name) {
            log::warn!(
                "plane_agility: plane '{plane_name}' was not found in the live stats table; its agility is ignored"
            );
        }
    }

    let matched_count = table
        .iter()
        .filter(|&&agility| agility != NO_AGILITY)
        .count();
    log::info!(
        "plane_agility: mapped {matched_count} aircraft stats record(s) to configured agility values"
    );

    if PLANE_AGILITY.set(table.into_boxed_slice()).is_err() {
        log::error!("plane_agility: aircraft agility definitions were already initialized");
    }
}

/// Prepares the flight-impulse hook when at least one aircraft has a configured agility.
///
/// # Safety
///
/// The hook address must belong to the running game image.
/// The caller must not install this patch while another thread is executing the patched code.
pub(crate) unsafe fn patch_plane_agility(session: &mut PatchSession) -> Result {
    let Some(table) = PLANE_AGILITY.get() else {
        log::error!("plane_agility: aircraft agility definitions were not initialized");
        return Ok(());
    };

    if !table.iter().any(|&agility| agility != NO_AGILITY) {
        log::info!("No custom aircraft agility configured, skipping patch.");
        return Ok(());
    }

    // SAFETY: the site is a complete six-byte call inside `Aircraft_ApplyFlightForces`.
    unsafe { session.detour_trampoline(HOOK_ADDRESS, HOOK_SIZE, trampoline)? };

    log::info!("Prepared custom aircraft-agility hook at {HOOK_ADDRESS:#x}");
    Ok(())
}

/// Builds the mid-function trampoline around the original linear-impulse call.
fn trampoline(site: DetourSite) -> Result<Trampoline> {
    let mut code = Trampoline::new();
    code.bytes(&LEA_R8_IMPULSE);

    // SAFETY: the site is in a function body with RSP 16-byte aligned, and the bridge preserves the
    // original registers before replaying the call.
    unsafe {
        code.call(CallBridge {
            callback: apply_plane_agility as *const (),
            incoming_stack: StackAlignment::Aligned16,
            flags: FlagPolicy::Preserve,
            keep_return: KeepReturn::Neither,
            before_call: &PASS_BODY_AND_LOGIC,
            after_call: &[],
        });
    }

    // SAFETY: the original indirect call has no position-dependent operand.
    unsafe { site.replay_verbatim(&mut code) };
    site.resume(&mut code);
    Ok(code)
}

unsafe extern "C" fn apply_plane_agility(
    body: *mut Body,
    logic: *mut AircraftLogic,
    impulse: *mut Impulse,
) {
    if body.is_null() || logic.is_null() || impulse.is_null() {
        return;
    }

    let Some(table) = PLANE_AGILITY.get() else {
        return;
    };

    // SAFETY: the game owns the live Body, AircraftLogic and its stack impulse slot.
    let body = unsafe { &*body };
    let part_index = body.part_index;
    if part_index < 0 {
        return;
    }

    let Some(&agility) = table.get(part_index as usize) else {
        return;
    };
    if agility == NO_AGILITY {
        return;
    }

    // SAFETY: the game owns the live AircraftLogic and the caller's impulse slot.
    let speed = unsafe { (*logic).ramped_speed };
    // SAFETY: the caller's stack frame holds the two impulse floats at the pointer.
    let current = unsafe {
        Impulse {
            x: (*impulse).x,
            y: (*impulse).y,
        }
    };
    // SAFETY: the running game owns the frame-length global.
    let dt = unsafe { frame_time::frame_length() };

    let scaled = scale_impulse(
        current,
        body.velocity_x,
        body.velocity_y,
        body.mass,
        speed,
        dt,
        agility,
    );

    // SAFETY: the pointer was checked above and belongs to the current stack frame.
    unsafe {
        (*impulse).x = scaled.x;
        (*impulse).y = scaled.y;
    }
}

/// Scales only the perpendicular part of a flight impulse to give `agility` radians per second.
///
/// `impulse` is `dv_vec * mass` in game velocity units; the parallel component is returned
/// unchanged. Invalid inputs and non-positive forward speeds return the vanilla impulse.
fn scale_impulse(
    impulse: Impulse,
    velocity_x: f32,
    velocity_y: f32,
    mass: f32,
    ramped_speed: f32,
    dt: f32,
    agility: f32,
) -> Impulse {
    let v2 = velocity_x * velocity_x + velocity_y * velocity_y;
    if !(v2 > MIN_DIRECTION_SPEED_SQUARED)
        || !mass.is_finite()
        || mass <= 0.0
        || !ramped_speed.is_finite()
        || ramped_speed <= 0.0
        || !dt.is_finite()
        || dt <= 0.0
        || !agility.is_finite()
        || agility < 0.0
    {
        return impulse;
    }

    let v = v2.sqrt();
    let ux = velocity_x / v;
    let uy = velocity_y / v;

    let parallel = impulse.x * ux + impulse.y * uy;
    let perpendicular_x = impulse.x - parallel * ux;
    let perpendicular_y = impulse.y - parallel * uy;

    let parallel_velocity_after = v + parallel / mass;
    if !(parallel_velocity_after > 0.0) || !parallel_velocity_after.is_finite() {
        return impulse;
    }

    let turn_step = agility * dt;
    if !(turn_step < std::f32::consts::FRAC_PI_2) {
        return impulse;
    }

    // `Aircraft_UpdateSpeed` returns at least 100 units per second.
    let speed = ramped_speed.max(MIN_SPEED_COMMAND);

    // For a maximum-lead vanilla turn this is the perpendicular `dv` the game produces.
    let vanilla_max_perpendicular_dv = speed * speed * dt * dt * MAX_VANILLA_TURN_FACTOR;
    if !(vanilla_max_perpendicular_dv > 0.0) || !vanilla_max_perpendicular_dv.is_finite() {
        return impulse;
    }

    // The perpendicular `dv` that rotates the post-parallel velocity by `agility * dt`.
    let wanted_max_perpendicular_dv = parallel_velocity_after * turn_step.tan();
    let scale = wanted_max_perpendicular_dv / vanilla_max_perpendicular_dv;
    if !scale.is_finite() || scale < 0.0 {
        return impulse;
    }

    let mut perpendicular_x = perpendicular_x * scale;
    let mut perpendicular_y = perpendicular_y * scale;

    // In takeoff state 0 the vanilla 10-degree clamp is skipped; cap the result at the configured
    // maximum so a larger lead still cannot turn faster than `agility`.
    let scaled_magnitude = perpendicular_x.hypot(perpendicular_y);
    let max_scaled_magnitude = wanted_max_perpendicular_dv * mass;
    if scaled_magnitude > max_scaled_magnitude && scaled_magnitude > 0.0 {
        let cap = max_scaled_magnitude / scaled_magnitude;
        perpendicular_x *= cap;
        perpendicular_y *= cap;
    }

    Impulse {
        x: parallel * ux + perpendicular_x,
        y: parallel * uy + perpendicular_y,
    }
}

fn is_valid_agility(agility: f32) -> bool {
    agility.is_finite() && agility >= 0.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn max_lead_impulse(
        velocity_x: f32,
        velocity_y: f32,
        mass: f32,
        speed: f32,
        dt: f32,
    ) -> Impulse {
        let v = velocity_x.hypot(velocity_y);
        let ux = velocity_x / v;
        let uy = velocity_y / v;
        let max_perp = speed * speed * dt * dt * MAX_VANILLA_TURN_FACTOR;
        let parallel = 0.5
            * dt
            * dt
            * (speed * speed * (1.0 + MAX_STEER_LEAD).powi(2) * MAX_STEER_LEAD.cos()
                - v * v * (2.0 * MAX_STEER_LEAD + 1.0).powi(3));
        Impulse {
            x: (parallel * ux + max_perp * -uy) * mass,
            y: (parallel * uy + max_perp * ux) * mass,
        }
    }

    fn heading_after_impulse(impulse: Impulse, velocity_x: f32, velocity_y: f32, mass: f32) -> f32 {
        let vx = velocity_x + impulse.x / mass;
        let vy = velocity_y + impulse.y / mass;
        vy.atan2(vx) - velocity_y.atan2(velocity_x)
    }

    #[test]
    fn the_maximum_turn_factor_matches_the_game_formula() {
        let expected = 0.5 * (1.0 + MAX_STEER_LEAD).powi(2) * MAX_STEER_LEAD.sin();
        assert!((MAX_VANILLA_TURN_FACTOR - expected).abs() < 1e-7);
    }

    #[test]
    fn maximum_lead_turns_at_the_configured_rate_at_any_speed() {
        let dt = 0.02;
        let agility = 0.8;
        for (speed, vx, vy) in [
            (220.0, 0.0, -220.0),
            (350.0, 0.0, -350.0),
            (220.0, 150.0, -160.0),
        ] {
            let mass = 3.5;
            let vanilla = max_lead_impulse(vx, vy, mass, speed, dt);
            let scaled = scale_impulse(vanilla, vx, vy, mass, speed, dt, agility);
            let turned = heading_after_impulse(scaled, vx, vy, mass);

            assert!(
                (turned.abs() - agility * dt).abs() < 1e-4,
                "speed {speed}: turned {turned} instead of {}",
                agility * dt
            );
        }
    }

    #[test]
    fn straight_flight_keeps_the_parallel_impulse_unchanged() {
        let impulse = Impulse { x: 0.0, y: -40.0 };
        let result = scale_impulse(impulse, 0.0, -220.0, 2.0, 220.0, 0.02, 2.0);

        assert!((result.x - impulse.x).abs() < 1e-4);
        assert!((result.y - impulse.y).abs() < 1e-4);
    }

    #[test]
    fn zero_agility_removes_only_the_perpendicular_impulse() {
        let vanilla = max_lead_impulse(0.0, -220.0, 2.0, 220.0, 0.02);
        let result = scale_impulse(vanilla, 0.0, -220.0, 2.0, 220.0, 0.02, 0.0);

        assert!(result.x.abs() < 1e-4);
    }

    #[test]
    fn invalid_inputs_keep_the_vanilla_impulse() {
        let impulse = Impulse { x: 1.0, y: 2.0 };
        for agility in [-1.0, f32::NAN, f32::INFINITY] {
            let result = scale_impulse(impulse, 0.0, -220.0, 2.0, 220.0, 0.02, agility);
            assert_eq!((result.x, result.y), (impulse.x, impulse.y));
        }
    }

    #[test]
    fn agility_validation_accepts_zero_and_positive_finite_values() {
        assert!(is_valid_agility(0.0));
        assert!(is_valid_agility(0.8));
        assert!(!is_valid_agility(-0.1));
        assert!(!is_valid_agility(f32::NAN));
        assert!(!is_valid_agility(f32::INFINITY));
    }
}
