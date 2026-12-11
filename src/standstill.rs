//! Optional standstill controller for Steam 1.163.
//!
//! Pressing the configured toggle key replaces the player's thrust commands with a PI hover.
//! `W/A/S/D` remain additive as a target velocity, so the ship nudges while a key is held and
//! stops when it is released.
//!
//! One function-entry detour at `Player_SendThrustCommands` (`0x1402A9300`) does the work.
//! The callback returns `true` when the controller produced its own commands; the trampoline then
//! returns from the game function, so vanilla's key-to-command code never runs.
//! When it returns `false` (feature off, not a player ship, no engines, or a new ship with
//! `stay_on_across_ships: false`) the stolen store is replayed and the game continues.
//!
//! The controller reads the live `Profile` and `Creature` through `highfleet-rs` where the layout
//! is modeled.
//! The player-ship list at `Profile + 0x50` and the thruster vector at `Creature + 0x1390` are
//! inside the unmodeled regions, so those two addresses remain explicit offsets.
//! `Body + 0x178` (b2 body), `+0x2EC` (temperature), `+0x810` (lockout) and `+0x818` (power) are
//! unmodeled runtime fields; every other body field uses the `highfleet-rs` view.

use std::{
    panic::{catch_unwind, AssertUnwindSafe},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, OnceLock,
    },
};

use highfleet::{
    general::{CVec, Link, Node},
    v1_163::{Body, Creature, PartStats, Profile},
};
use patchy::{
    CallBridge, Condition, DetourSite, FlagPolicy, KeepReturn, PatchSession, Result,
    StackAlignment, Trampoline,
};
use windows_sys::Win32::{
    System::Threading::GetCurrentProcessId,
    UI::{
        Input::KeyboardAndMouse::GetAsyncKeyState,
        WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
    },
};

use crate::config::{parse_standstill_key, StandstillConfig, StandstillSettings};

/// `Player_SendThrustCommands` entry: `MOV [RSP+8],RCX`.
const HOOK: usize = 0x1402a9300;
/// The single five-byte store that is overwritten and replayed on the vanilla path.
const STOLEN_SIZE: usize = 5;

/// `Profile + 0x50`: the player-ship list, inside the unmodeled `0x48..0xA8` region.
/// The entries are `0x18` bytes; the ship pointer is at `+0`.
const PROFILE_PLAYER_SHIPS: usize = 0x50;
/// `Creature + 0x1390`: the thruster `CVec<Link>`, inside the unmodeled `0x1378..0x13A8` region.
const CREATURE_THRUSTERS: usize = 0x1390;
/// `Body + 0x178`: the part's own b2 body, or null when it is a fixture on the Frame.
const BODY_B2_BODY: usize = 0x178;
/// `Body + 0x2EC`: the engine temperature.
const BODY_TEMPERATURE: usize = 0x2EC;
/// `Body + 0x810`: the engine lockout timer.
const BODY_LOCKOUT: usize = 0x810;
/// `Body + 0x818`: the engine power.
const BODY_POWER: usize = 0x818;

/// `Engine_ApplyThrustForce` locks an engine at this temperature.
const OVERHEAT_TEMPERATURE: f32 = 500.0;
/// The engine list is a small vector; never walk an arbitrary length.
const MAX_ENGINES: usize = 128;

/// `Input_GetMoveVector(Vec2* out, int player)`.
const INPUT_GET_MOVE_VECTOR: usize = 0x1401888e0;
/// `Part_HandleCommand(part, command)`.
const PART_HANDLE_COMMAND: usize = 0x1400533f0;
/// `GetStats(part_index)`.
const GET_STATS: usize = 0x140281e00;

const CODE_BODY: u64 = 0x0f;
const CODE_CREATURE: u64 = 0x2f;

static SETTINGS: OnceLock<StandstillSettings> = OnceLock::new();
static TOGGLE_KEY: OnceLock<u16> = OnceLock::new();
static STATE: Mutex<State> = Mutex::new(State::new());
static PANICKED: AtomicBool = AtomicBool::new(false);

/// Prepares the standstill hook.
///
/// # Safety
///
/// The hook address must belong to the running game image.
/// The caller must not install this patch while another thread is executing the patched code.
pub(crate) unsafe fn prepare(session: &mut PatchSession, config: &StandstillConfig) -> Result {
    if !config.enabled {
        log::info!("Standstill disabled");
        return Ok(());
    }

    if parse_standstill_key(&config.toggle_key).is_none() {
        log::warn!(
            "Standstill: invalid toggle key '{}', using H",
            config.toggle_key
        );
    }

    let settings = config.settings();
    let key = config.toggle_key_code();
    let _ = SETTINGS.set(settings);
    let _ = TOGGLE_KEY.set(key);

    session.detour_trampoline(HOOK, STOLEN_SIZE, trampoline)?;

    log::info!(
        "Standstill prepared at {HOOK:#x} (toggle {}, input speed {:.1}, horizontal {}, tilt {:.0} deg, kp {:.2}, ki {:.2})",
        config.toggle_key,
        settings.input_speed,
        settings.hold_horizontal,
        settings.max_tilt_radians.to_degrees(),
        settings.kp,
        settings.ki
    );
    Ok(())
}

/// Builds the function-entry trampoline.
fn trampoline(site: DetourSite) -> Result<Trampoline> {
    let mut code = Trampoline::new();
    let handled = code.new_label();

    // SAFETY: the callback takes the profile from RCX, the site is a function entry, and the
    // callback's Boolean is tested before the volatile registers are restored.
    unsafe {
        code.call(CallBridge {
            callback: on_player_thrust_commands as *const (),
            incoming_stack: StackAlignment::Offset8,
            flags: FlagPolicy::KeepProduced,
            keep_return: KeepReturn::Neither,
            before_call: &[],
            after_call: &[0x84, 0xc0], // TEST AL,AL
        });
    }
    code.jump_if(Condition::NotEqual, handled);

    // SAFETY: the stolen instruction is a whole five-byte store without a relative operand.
    unsafe { site.replay_verbatim(&mut code) };
    site.resume(&mut code);

    code.bind(handled)?;
    code.bytes(&[0xc3]); // RET: the controller handled this frame
    Ok(code)
}

unsafe extern "C" fn on_player_thrust_commands(profile: *mut Profile) -> bool {
    match catch_unwind(AssertUnwindSafe(|| unsafe { run(profile) })) {
        Ok(handled) => handled,
        Err(_) => {
            if !PANICKED.swap(true, Ordering::Relaxed) {
                log::error!("Standstill: the controller panicked; vanilla flight controls resume");
            }
            false
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Vec2 {
    x: f32,
    y: f32,
}

impl Vec2 {
    const ZERO: Self = Self { x: 0.0, y: 0.0 };

    const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    fn length(self) -> f32 {
        (self.x * self.x + self.y * self.y).sqrt()
    }

    fn clamp_length(self, max: f32) -> Self {
        let length = self.length();
        if length > max && length > 0.0 {
            self.scaled(max / length)
        } else {
            self
        }
    }

    fn scaled(self, factor: f32) -> Self {
        Self::new(self.x * factor, self.y * factor)
    }
}

#[derive(Clone, Copy)]
struct State {
    active: bool,
    key_down: bool,
    ship: usize,
    integral: Vec2,
    previous_velocity: Vec2,
    log_timer: f32,
    warned_no_gimbal: bool,
    warned_no_thrust: bool,
}

impl State {
    const fn new() -> Self {
        Self {
            active: false,
            key_down: false,
            ship: 0,
            integral: Vec2::ZERO,
            previous_velocity: Vec2::ZERO,
            log_timer: 0.0,
            warned_no_gimbal: false,
            warned_no_thrust: false,
        }
    }

    fn reset_for_ship(&mut self, ship: usize) {
        self.ship = ship;
        self.integral = Vec2::ZERO;
        self.previous_velocity = Vec2::ZERO;
        self.log_timer = 0.0;
        self.warned_no_gimbal = false;
        self.warned_no_thrust = false;
    }
}

/// The command record `Part_HandleCommand` takes.
#[repr(C)]
#[derive(Clone, Copy)]
struct Command {
    code: i32,
    value: f32,
    zero: i32,
    count: i32,
    angle: f32,
    pad: i32,
    zero2: i32,
    pad2: i32,
}

const _: () = assert!(std::mem::size_of::<Command>() == 0x20);

impl Command {
    fn servo(code: i32, angle: f32) -> Self {
        Self {
            code,
            value: angle,
            zero: 0,
            count: 999_999,
            angle: 0.0,
            pad: 0,
            zero2: 0,
            pad2: 0,
        }
    }

    fn force(code: i32, strength: f32, angle: f32) -> Self {
        Self {
            code,
            value: strength,
            zero: 0,
            count: 999,
            angle,
            pad: 0,
            zero2: 0,
            pad2: 0,
        }
    }
}

/// The player's W/S/A/D move vector, world-frame with `+y` down.
unsafe fn input_move_vector(player: i32) -> Vec2 {
    type GetMoveVector = unsafe extern "C" fn(*mut f32, i32);
    let get: GetMoveVector = unsafe { std::mem::transmute(INPUT_GET_MOVE_VECTOR) };

    let mut vector = [0.0_f32; 2];
    // SAFETY: the game's own input getter writes exactly two floats to the output pointer.
    unsafe { get(vector.as_mut_ptr(), player) };

    Vec2::new(vector[0], vector[1])
}

unsafe fn get_stats(part_index: i32) -> *const PartStats {
    type GetStats = unsafe extern "C" fn(i32) -> *const PartStats;
    let get: GetStats = unsafe { std::mem::transmute(GET_STATS) };
    // SAFETY: the game's own bounds-checked stats lookup.
    unsafe { get(part_index) }
}

/// The topmost Body in a part's master chain.
unsafe fn root_body(mut node: *mut Node) -> *mut Body {
    loop {
        let parent = unsafe { (*node).master.target };
        if parent.is_null() || (unsafe { (*parent).base.base.code } & 0x0f) != CODE_BODY {
            break;
        }
        node = parent;
    }

    node.cast::<Body>()
}

/// The part's world angle, the value `Engine_ApplyThrustForce` compares its command against.
unsafe fn world_angle(part: *const Body) -> f32 {
    let mut angle = unsafe { (*part).angle };
    let mut parent = unsafe { (*part).base.master.target };

    while !parent.is_null() && (unsafe { (*parent).base.base.code } & 0x0f) == CODE_BODY {
        // SAFETY: the class check proved this node is a Body.
        angle += unsafe { (*parent.cast::<Body>()).angle };
        parent = unsafe { (*parent).master.target };
    }

    angle
}

unsafe fn part_has_own_body(part: *const Body) -> bool {
    // SAFETY: the pointer is a live Body; this field is outside the modeled region.
    unsafe { *((part as *const u8).add(BODY_B2_BODY) as *const usize) != 0 }
}

unsafe fn field_f32(part: *const Body, offset: usize) -> f32 {
    // SAFETY: the caller passes a live Body and one of its unmodeled float fields.
    unsafe { *((part as *const u8).add(offset) as *const f32) }
}

struct EngineList {
    parts: [*const Body; MAX_ENGINES],
    count: usize,
}

/// Borrows the creature's thruster vector and keeps its part pointers.
unsafe fn collect_engines(creature: *const Creature) -> Option<EngineList> {
    // SAFETY: the vector header is live inside the Creature.
    let thrusters =
        unsafe { &*((creature as *const u8).add(CREATURE_THRUSTERS) as *const CVec<Link>) };
    let links = thrusters.as_slice();
    if links.is_empty() || links.len() > MAX_ENGINES {
        return None;
    }

    let mut list = EngineList {
        parts: [std::ptr::null(); MAX_ENGINES],
        count: 0,
    };

    for link in links {
        let node = link.target;
        if node.is_null() || (unsafe { (*node).base.base.code } & 0x0f) != CODE_BODY {
            continue;
        }
        list.parts[list.count] = node.cast::<Body>();
        list.count += 1;
    }

    (list.count > 0).then_some(list)
}

/// # Safety
///
/// `profile` is the live `Player_SendThrustCommands` argument.
unsafe fn run(profile: *mut Profile) -> bool {
    let Some(settings) = SETTINGS.get().copied() else {
        return false;
    };
    let Some(&toggle_key) = TOGGLE_KEY.get() else {
        return false;
    };

    let mut state = match STATE.lock() {
        Ok(state) => state,
        Err(poisoned) => poisoned.into_inner(),
    };

    poll_toggle(&mut state, toggle_key);
    if !state.active {
        return false;
    }

    if profile.is_null() || unsafe { (*profile).n_players } < 1 {
        return false;
    }

    // SAFETY: `Profile + 0x50` is the live player-ship list.
    let ship = unsafe { *((profile as *const u8).add(PROFILE_PLAYER_SHIPS) as *const *mut Node) };
    if ship.is_null() {
        return false;
    }
    if (unsafe { (*ship).base.base.code } & CODE_CREATURE) != CODE_CREATURE {
        return false;
    }
    let creature = ship.cast::<Creature>();
    if unsafe { (*creature).ai_flag } != 0 {
        return false;
    }

    let root = unsafe { root_body(ship) };
    if root.is_null() {
        return false;
    }
    if unsafe { *((root as *const u8).add(BODY_B2_BODY) as *const usize) } == 0 {
        return false;
    }

    let Some(engines) = (unsafe { collect_engines(creature) }) else {
        return false;
    };
    let parts = &engines.parts[..engines.count];

    let mut any_engine = false;
    let mut gimballed = false;
    for &part in parts {
        // SAFETY: `collect_engines` proved every entry is a Body.
        let stats = unsafe { get_stats((*part).part_index) };
        let thrust = if stats.is_null() {
            0.0
        } else {
            unsafe { (*stats).thrust }
        };

        if thrust > 0.0 && thrust.is_finite() {
            any_engine = true;
            if unsafe { part_has_own_body(part) } {
                gimballed = true;
            }
        }
    }
    if !any_engine {
        return false;
    }

    // SAFETY: both fields are modeled on the live root Body.
    let velocity = unsafe { Vec2::new((*root).velocity_x, (*root).velocity_y) };
    if !velocity.x.is_finite() || !velocity.y.is_finite() {
        return false;
    }

    // SAFETY: mass is modeled on the live Creature.
    let mass = unsafe { (*creature).mass };
    if !(mass > 0.0) || !mass.is_finite() {
        return false;
    }

    // SAFETY: the running game owns the frame-length global.
    let dt = unsafe { crate::frame_time::frame_length() };
    if !(dt > 0.0) || !dt.is_finite() {
        return false;
    }

    let ship_address = ship as usize;
    if state.ship == 0 {
        state.reset_for_ship(ship_address);
        state.previous_velocity = velocity;
        log::info!(
            "Standstill: player ship {ship_address:#x}, mass {mass:.0}, {} thruster(s), gimballed={}",
            engines.count,
            gimballed
        );
    } else if state.ship != ship_address {
        if !settings.stay_on_across_ships {
            state.active = false;
            state.ship = ship_address;
            log::info!(
                "Standstill: the player ship changed; standstill is off until the toggle is pressed again"
            );
            return false;
        }

        state.reset_for_ship(ship_address);
        state.previous_velocity = velocity;
        log::info!(
            "Standstill: player ship {ship_address:#x}, mass {mass:.0}, {} thruster(s), gimballed={}",
            engines.count,
            gimballed
        );
    }

    let hold_horizontal = settings.hold_horizontal && gimballed;
    if settings.hold_horizontal && !gimballed && !state.warned_no_gimbal {
        state.warned_no_gimbal = true;
        log::warn!(
            "Standstill: the ship has no gimballed engine, so horizontal hold is disabled; vertical hover still works"
        );
    }

    let target = target_velocity(unsafe { input_move_vector(0) }, settings.input_speed);
    let inputting = target.length() > 0.0;

    let integral = integrate(
        &mut state,
        velocity,
        dt,
        settings.integral_limit,
        hold_horizontal,
        inputting,
    );
    let acceleration = desired_acceleration(
        &settings,
        velocity,
        target,
        integral,
        state.previous_velocity,
        dt,
        hold_horizontal,
    );
    state.previous_velocity = velocity;
    if !acceleration.x.is_finite() || !acceleration.y.is_finite() {
        return false;
    }

    let command_angle = if acceleration.length() > 1e-4 {
        acceleration.x.atan2(-acceleration.y)
    } else {
        0.0
    };

    let mut effective_thrust = 0.0;
    for &part in parts {
        // SAFETY: `collect_engines` proved every entry is a Body.
        let usable = unsafe {
            field_f32(part, BODY_POWER) > 0.0
                && (*part).mdl_covered == 0.0
                && field_f32(part, BODY_LOCKOUT) == 0.0
                && field_f32(part, BODY_TEMPERATURE) < OVERHEAT_TEMPERATURE
        };
        if !usable {
            continue;
        }

        // SAFETY: the stats record belongs to the live part.
        let stats = unsafe { get_stats((*part).part_index) };
        let thrust = if stats.is_null() {
            0.0
        } else {
            unsafe { (*stats).thrust }
        };
        if !(thrust > 0.0) || !thrust.is_finite() {
            continue;
        }

        if unsafe { part_has_own_body(part) } {
            // The swivel servo will put this engine on the command angle.
            effective_thrust += thrust;
        } else {
            // A static engine can only fire along its fixed world angle.
            let world_angle = unsafe { world_angle(part) };
            effective_thrust += thrust * (command_angle - world_angle).cos().max(0.0);
        }
    }

    if !effective_thrust.is_finite() {
        effective_thrust = 0.0;
    }
    if effective_thrust <= 0.0 && !state.warned_no_thrust {
        state.warned_no_thrust = true;
        log::warn!(
            "Standstill: no engine is producing usable thrust right now (overheat, lockout, covered or no power); the ship is falling, controls stay ignored"
        );
    }

    let strength = if effective_thrust > 0.0 {
        (mass * acceleration.length() / effective_thrust).clamp(0.0, settings.max_thrust_fraction)
    } else {
        0.0
    };

    send_commands(parts, command_angle, strength);

    if settings.verbose_logging {
        state.log_timer += dt;
        if state.log_timer >= 0.5 {
            state.log_timer = 0.0;
            log::info!(
                "STANDSTILL v=({:.2},{:.2}) target=({:.2},{:.2}) |v|={:.2} a=({:.2},{:.2}) cmd={:.1}deg strength={:.3} thr={:.3e} gimbal={} i=({:.2},{:.2})",
                velocity.x,
                velocity.y,
                target.x,
                target.y,
                velocity.length(),
                acceleration.x,
                acceleration.y,
                command_angle.to_degrees(),
                strength,
                effective_thrust,
                u8::from(gimballed),
                integral.x,
                integral.y
            );
        }
    }

    true
}

fn poll_toggle(state: &mut State, key: u16) {
    let focused = unsafe { game_has_focus() };
    let down = focused && unsafe { GetAsyncKeyState(key as i32) as u16 & 0x8000 != 0 };

    if down && !state.key_down {
        state.active = !state.active;
        state.ship = 0;
        state.integral = Vec2::ZERO;
        state.previous_velocity = Vec2::ZERO;
        state.log_timer = 0.0;
        state.warned_no_gimbal = false;
        state.warned_no_thrust = false;
        if state.active {
            log::info!("Standstill ON; flight inputs are additive");
        } else {
            log::info!("Standstill OFF; flight inputs are back");
        }
    }
    state.key_down = down;
}

/// True when the game's window has the keyboard focus. `GetAsyncKeyState` sees keys typed into
/// any program, so keys are ignored while another window is active.
unsafe fn game_has_focus() -> bool {
    let mut process = 0u32;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut process) };
    process == unsafe { GetCurrentProcessId() }
}

/// A full W/A/S/D input becomes this world-frame target velocity.
/// A diagonal is normalised, so W+D is the same speed as W alone.
fn target_velocity(move_vector: Vec2, speed: f32) -> Vec2 {
    let length = move_vector.length();
    if length > 0.0 && length.is_finite() && speed != 0.0 && speed.is_finite() {
        Vec2::new(
            move_vector.x / length * speed,
            move_vector.y / length * speed,
        )
    } else {
        Vec2::ZERO
    }
}

fn integrate(
    state: &mut State,
    velocity: Vec2,
    dt: f32,
    limit: f32,
    hold_horizontal: bool,
    inputting: bool,
) -> Vec2 {
    let mut integral = state.integral;

    // While the player is adding a target velocity the P term does the flying. Freezing the
    // integral here keeps a long burn or a recoil train from winding it up.
    if !inputting {
        integral.x += velocity.x * dt;
        integral.y += velocity.y * dt;
    }

    if !hold_horizontal {
        integral.x = 0.0;
    }
    if !integral.x.is_finite() || !integral.y.is_finite() {
        integral = Vec2::ZERO;
    }
    integral = integral.clamp_length(limit);
    state.integral = integral;
    integral
}

fn desired_acceleration(
    settings: &StandstillSettings,
    velocity: Vec2,
    target: Vec2,
    integral: Vec2,
    previous: Vec2,
    dt: f32,
    hold_horizontal: bool,
) -> Vec2 {
    let derivative = if dt > 0.0 {
        Vec2::new(
            (velocity.x - previous.x) / dt,
            (velocity.y - previous.y) / dt,
        )
    } else {
        Vec2::ZERO
    };

    let mut acceleration = Vec2::new(
        settings.kp * (target.x - velocity.x)
            - settings.ki * integral.x
            - settings.kd * derivative.x,
        -settings.gravity + settings.kp * (target.y - velocity.y)
            - settings.ki * integral.y
            - settings.kd * derivative.y,
    );

    if !hold_horizontal {
        // No automatic drift correction, but the player's A/D target is still allowed as a raw
        // nudge (a static-only ship must not lose its translation keys).
        acceleration.x = settings.kp * target.x;
    }

    // Never command downward thrust: gravity already provides every downward correction.
    if acceleration.y > 0.0 {
        acceleration.y = 0.0;
    }

    // Without lift there is no meaningful horizontal command; also cap the tilt so the command
    // stays a hover with a lean instead of a sideways-only burn.
    let lift = -acceleration.y;
    if lift <= 0.01 {
        acceleration.x = 0.0;
    } else {
        let max_horizontal = lift * settings.max_tilt_radians.tan();
        acceleration.x = acceleration.x.clamp(-max_horizontal, max_horizontal);
    }

    acceleration
}

fn send_commands(parts: &[*const Body], command_angle: f32, strength: f32) {
    // Vanilla sends every servo of every part first, then all bank-1 forces, then all bank-2
    // forces. The swivel engines therefore start turning before their force handler runs.
    for &part in parts {
        let mut command = Command::servo(100, command_angle);
        call(part, &mut command);
        let mut command = Command::servo(101, command_angle);
        call(part, &mut command);
    }

    for &part in parts {
        let mut command = Command::force(102, strength, command_angle);
        call(part, &mut command);
    }

    for &part in parts {
        let mut command = Command::force(103, strength, command_angle);
        call(part, &mut command);
    }
}

fn call(part: *const Body, command: &mut Command) {
    type HandleCommand = unsafe extern "C" fn(*mut Body, *mut i32) -> bool;
    let handle: HandleCommand = unsafe { std::mem::transmute(PART_HANDLE_COMMAND) };
    // SAFETY: `part` came from the live thruster list; the record is the game's own layout.
    unsafe {
        handle(part as *mut Body, command as *mut Command as *mut i32);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> StandstillSettings {
        StandstillConfig::default().settings()
    }

    #[test]
    fn the_hook_is_the_player_thrust_command_store() {
        assert_eq!(HOOK, 0x1402a9300);
        assert_eq!(STOLEN_SIZE, 5);
    }

    #[test]
    fn the_trampoline_returns_from_the_entry_when_handled() {
        const CAVE: usize = 0x150000000;
        let code = trampoline(DetourSite::new(STOLEN_SIZE))
            .unwrap()
            .into_plan()
            .unwrap()
            .build_for_site(CAVE, &[0x48, 0x89, 0x4c, 0x24, 0x08], HOOK + STOLEN_SIZE)
            .unwrap();

        assert_eq!(code.last(), Some(&0xc3), "the handled path returns");

        let resume_at = code.len() - 6;
        assert_eq!(code[resume_at], 0xe9);
        let displacement = i32::from_le_bytes(code[resume_at + 1..][..4].try_into().unwrap());
        assert_eq!(
            (CAVE + resume_at + 5).wrapping_add_signed(displacement as isize),
            HOOK + STOLEN_SIZE
        );
    }

    #[test]
    fn the_command_record_is_the_game_layout() {
        assert_eq!(std::mem::size_of::<Command>(), 0x20);
        assert_eq!(std::mem::offset_of!(Command, code), 0x00);
        assert_eq!(std::mem::offset_of!(Command, value), 0x04);
        assert_eq!(std::mem::offset_of!(Command, count), 0x0c);
        assert_eq!(std::mem::offset_of!(Command, angle), 0x10);
    }

    #[test]
    fn a_resting_ship_commands_straight_up() {
        let acceleration = desired_acceleration(
            &settings(),
            Vec2::ZERO,
            Vec2::ZERO,
            Vec2::ZERO,
            Vec2::ZERO,
            0.02,
            true,
        );

        assert_eq!(acceleration, Vec2::new(0.0, -9.82));
        assert_eq!(acceleration.x.atan2(-acceleration.y), 0.0);
    }

    #[test]
    fn a_forward_target_commands_lift() {
        let acceleration = desired_acceleration(
            &settings(),
            Vec2::ZERO,
            Vec2::new(0.0, -50.0),
            Vec2::ZERO,
            Vec2::ZERO,
            0.02,
            true,
        );

        assert!(acceleration.y < -50.0);
    }

    #[test]
    fn a_right_target_commands_a_lean() {
        let acceleration = desired_acceleration(
            &settings(),
            Vec2::ZERO,
            Vec2::new(50.0, 0.0),
            Vec2::ZERO,
            Vec2::ZERO,
            0.02,
            true,
        );

        assert!(acceleration.x > 0.0);
        assert!(acceleration.x <= 9.82 + 1e-4);
    }

    #[test]
    fn a_rising_ship_never_commands_downward_thrust() {
        let acceleration = desired_acceleration(
            &settings(),
            Vec2::new(0.0, -40.0),
            Vec2::ZERO,
            Vec2::ZERO,
            Vec2::new(0.0, -40.0),
            0.02,
            true,
        );

        assert_eq!(acceleration.y, 0.0);
        assert_eq!(acceleration.x, 0.0);
    }

    #[test]
    fn horizontal_hold_can_be_turned_off_but_keeps_the_target() {
        let drift = desired_acceleration(
            &settings(),
            Vec2::new(10.0, 0.0),
            Vec2::ZERO,
            Vec2::ZERO,
            Vec2::new(10.0, 0.0),
            0.02,
            false,
        );
        assert_eq!(drift.x, 0.0, "a drift is left alone");

        let nudge = desired_acceleration(
            &settings(),
            Vec2::ZERO,
            Vec2::new(50.0, 0.0),
            Vec2::ZERO,
            Vec2::ZERO,
            0.02,
            false,
        );
        assert!(nudge.x > 0.0);
    }

    #[test]
    fn the_target_is_normalised() {
        let target = target_velocity(Vec2::new(1.0, -1.0), 50.0);

        assert!((target.length() - 50.0).abs() < 1e-3);
        assert!((target.x - 35.355).abs() < 1e-2);
        assert!((target.y + 35.355).abs() < 1e-2);
        assert_eq!(target_velocity(Vec2::ZERO, 50.0), Vec2::ZERO);
        assert_eq!(target_velocity(Vec2::new(1.0, 0.0), 0.0), Vec2::ZERO);
    }

    #[test]
    fn the_integral_is_limited_and_frozen_while_inputting() {
        let mut state = State::new();
        for _ in 0..100 {
            integrate(&mut state, Vec2::new(100.0, -100.0), 0.1, 20.0, true, false);
        }
        assert!((state.integral.length() - 20.0).abs() < 1e-3);

        let before = state.integral;
        integrate(&mut state, Vec2::new(100.0, -100.0), 0.1, 20.0, true, true);
        assert!((state.integral.x - before.x).abs() < 1e-5);
        assert!((state.integral.y - before.y).abs() < 1e-5);
    }
}
