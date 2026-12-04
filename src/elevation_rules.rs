//! Ports the Steam 1.151 part-floor rules and KAZ intercept cone to Steam 1.163.
//!
//! `ElevationRules` resolves to four switches and this module patches only what they ask for.
//! The 1.151 rules are the `classic` preset:
//!
//! 1. `World_RaycastBodies` (`0x140239f30`) adds one to the height level of some candidate bodies.
//!    These are bodies whose master is missing or of type 7 (free-standing parts: swivel guns, engines, legs).
//!    Steam 1.151 does not, so there such a part never blocks a gun on the same level.
//!    The computation becomes a detour that adds the level per part category.
//! 2. `Ship_UpdatePartElevation` (`0x140256a90`) lifts a part that carries a gun by one level.
//!    It does so when something next to the part is higher, but tests only the gun category bit `0x20`.
//!    Steam 1.151 also accepted the engine bit `0x100`.
//!    The `GetPartFlagsWord` call in that test is detoured so the engine bit produces the same result.
//! 3. The KAZ intercept half-angle is pi/4 in 1.163 and 1.2 rad in 1.151.
//!    The two `movss` loads in `Weapon_FlakInterceptScan` are pointed at an existing 1.2f.
//!
//! The KAZ covered cone, threshold and sector ray start are `OL.seria` data and are not patched.
//! They are `m_mdl_sectors_type`, `m_mdl_sectors_threshold` and `m_mdl_sectors_shift`.

use std::sync::OnceLock;

use highfleet::v1_163::Body;
use patchy::{
    CallBridge, Condition, DetourSite, FlagPolicy, KeepReturn, PatchSession, Result,
    StackAlignment, Trampoline,
};

use crate::config::{ElevationRules, ResolvedElevationRules};

/// `TEST CL,CL; LEA EDX,[RAX+1]; CMOVZ EDX,EAX` in `World_RaycastBodies`.
const CANDIDATE_SITE: usize = 0x14023a0fe;
/// Size of those three instructions, which the detour replaces.
const CANDIDATE_SIZE: usize = 8;

/// `MOV RCX,RBX`: the candidate body the loop keeps in `RBX`.
const CANDIDATE_ARGUMENT: [u8; 3] = [0x48, 0x89, 0xd9];
/// `MOV EDX,EAX`: moves the floor the detour returned where the game expects it.
const MOVE_FLOOR: [u8; 2] = [0x89, 0xc2];
/// `TEST CL,CL`: reproduces the flags the replaced instructions left for the code after the site.
const FREE_STANDING_TEST: [u8; 2] = [0x84, 0xc9];

/// `call GetPartFlagsWord` in `Ship_UpdatePartElevation`, before `test al,0x20`.
const ELEVATION_FLAGS_CALL: usize = 0x140256d3e;
const ELEVATION_FLAGS_CALL_SIZE: usize = 5;
/// `GetPartFlagsWord(Body*)`, which returns the part's category word or 0 without a stats record.
const GET_PART_FLAGS_WORD: usize = 0x1400457d0;

/// The master code of `GlobalNode_`, which heads every free-standing part.
const GLOBAL_NODE_CODE: u64 = 7;

/// `movss xmm1,[rip+disp]` loading pi/4, in the two target loops of `Weapon_FlakInterceptScan`.
const CONE_SITES: [usize; 2] = [0x14002f864, 0x14002faf8];
/// An existing `1.2f` in `.rdata`.
const CONE_1151_ADDRESS: usize = 0x140354758;

type GetPartFlagsWordFn = unsafe extern "C" fn(*const Body) -> u32;

/// The resolved rules the candidate-floor detour reads.
///
/// It is set before the detour is prepared and never changes while the game runs.
static RULES: OnceLock<ResolvedElevationRules> = OnceLock::new();

/// `movss xmm1,[rip+disp32]` for an instruction at `at` reading `target`.
fn movss_xmm1(at: usize, target: usize) -> [u8; 8] {
    let disp = (target as i64 - (at as i64 + 8)) as i32;
    let mut bytes = [0xf3, 0x0f, 0x10, 0x0d, 0, 0, 0, 0];
    bytes[4..].copy_from_slice(&disp.to_le_bytes());
    bytes
}

/// Prepares the patches the resolved rules ask for.
///
/// Does nothing when they are the game's own 1.163 rules.
pub unsafe fn patch_elevation_rules(session: &mut PatchSession, rules: ElevationRules) -> Result {
    let rules = rules.resolve();
    let _ = RULES.set(rules);

    if rules.is_game_rules() {
        log::info!("Elevation rules are the game's own, leaving them alone");
        return Ok(());
    }

    log::info!(
        "Elevation rules: guns_block_arcs={} (legs and debris follow guns), engines_block_arcs={}, \
         engines_get_elevation={}, wide_kaz_cone={}",
        rules.guns_block_arcs,
        rules.engines_block_arcs,
        rules.engines_get_elevation,
        rules.wide_kaz_cone
    );

    if rules.needs_floor_detour() {
        patch_candidate_floors(session)?;
    }
    if rules.engines_get_elevation {
        patch_engine_elevation(session)?;
    }
    if rules.wide_kaz_cone {
        patch_kaz_cone(session)?;
    }

    Ok(())
}

unsafe fn patch_candidate_floors(session: &mut PatchSession) -> Result {
    session.detour_trampoline(CANDIDATE_SITE, CANDIDATE_SIZE, build_candidate_detour)?;
    log::info!("Elevation rules: free-standing parts add a height level per category");
    Ok(())
}

/// Builds the candidate-floor detour around [`candidate_floor`].
fn build_candidate_detour(site: DetourSite) -> Result<Trampoline> {
    let mut trampoline = Trampoline::new();

    // SAFETY: RSP is 16-byte aligned inside `World_RaycastBodies`, the hook takes the candidate
    // body in RBX, and both byte slices are straight-line and position-independent.
    unsafe {
        trampoline.call(CallBridge {
            callback: candidate_floor as *const (),
            incoming_stack: StackAlignment::Aligned16,
            flags: FlagPolicy::Preserve,
            keep_return: KeepReturn::Rax,
            before_call: &CANDIDATE_ARGUMENT,
            after_call: &[],
        });
    }

    trampoline.bytes(&MOVE_FLOOR);
    trampoline.bytes(&FREE_STANDING_TEST);
    site.resume(&mut trampoline);
    Ok(trampoline)
}

unsafe fn patch_engine_elevation(session: &mut PatchSession) -> Result {
    session.detour_trampoline(ELEVATION_FLAGS_CALL, ELEVATION_FLAGS_CALL_SIZE, |site| {
        let mut trampoline = Trampoline::new();
        let done = trampoline.new_label();
        trampoline.absolute_call(GET_PART_FLAGS_WORD as *const ());
        trampoline.bytes(&[0xa9, 0x00, 0x01, 0x00, 0x00]); // test eax, 0x100
        trampoline.jump_if(Condition::Equal, done);
        trampoline.bytes(&[0x83, 0xc8, 0x20]); // or eax, 0x20
        trampoline.bind(done)?;
        site.resume(&mut trampoline);
        Ok(trampoline)
    })?;
    log::info!("Elevation rules: engines receive adjacency elevation like 1.151");
    Ok(())
}

unsafe fn patch_kaz_cone(session: &mut PatchSession) -> Result {
    for at in CONE_SITES {
        session.overwrite(at, &movss_xmm1(at, CONE_1151_ADDRESS))?;
    }
    log::info!("Elevation rules: KAZ target cone widened to 1.2 rad");
    Ok(())
}

/// Returns the height level `World_RaycastBodies` compares for a candidate body.
unsafe extern "C" fn candidate_floor(candidate: *const Body) -> i32 {
    let get_flags: GetPartFlagsWordFn = unsafe { std::mem::transmute(GET_PART_FLAGS_WORD) };
    unsafe {
        candidate_floor_with(
            candidate,
            RULES.get().copied().unwrap_or_default(),
            get_flags,
        )
    }
}

/// The body of [`candidate_floor`], with the category lookup passed in so it can be tested.
///
/// A welded part keeps its own level.
/// A free-standing part adds one only when the rules keep that for its category, which is the
/// 1.163 vanilla instruction; in 1.151 no free-standing part adds anything.
unsafe fn candidate_floor_with(
    candidate: *const Body,
    rules: ResolvedElevationRules,
    get_flags: GetPartFlagsWordFn,
) -> i32 {
    if candidate.is_null() {
        return 0;
    }

    // SAFETY: the caller passes a live candidate body from the game's own ray scan.
    let floor = unsafe { (*candidate).floor };

    // SAFETY: same live body; an empty master link is the free-standing case.
    let master = unsafe { (*candidate).base.master.target };
    // SAFETY: a live master node; `GlobalNode_` carries code 7.
    let free_standing = master.is_null() || unsafe { (*master).base.base.code } == GLOBAL_NODE_CODE;
    if !free_standing {
        return floor;
    }

    // SAFETY: the game's own category lookup, which accepts any live body.
    let flags = unsafe { get_flags(candidate) };
    floor + i32::from(rules.free_standing_blocks(flags))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ElevationPreset;
    use highfleet::general::{CVec, EscadraString};
    use std::{mem::MaybeUninit, ptr};

    const CAVE: usize = 0x140010000;
    /// The three replaced instructions, used as the replay source in the plan tests.
    const ORIGINAL: [u8; CANDIDATE_SIZE] = [0x84, 0xc9, 0x8d, 0x50, 0x01, 0x0f, 0x44, 0xd0];

    fn candidate_trampoline() -> Vec<u8> {
        build_candidate_detour(DetourSite::new(CANDIDATE_SIZE))
            .unwrap()
            .into_plan()
            .unwrap()
            .build_for_site(CAVE, &ORIGINAL, CANDIDATE_SITE + CANDIDATE_SIZE)
            .unwrap()
    }

    #[test]
    fn the_candidate_detour_passes_rbx_saves_flags_and_keeps_the_result_in_rax() {
        let code = candidate_trampoline();

        // `PUSHFQ` first: the flags after the site must be the ones the replaced instructions left.
        assert_eq!(code[0], 0x9c);
        assert!(
            code.windows(CANDIDATE_ARGUMENT.len())
                .any(|window| window == CANDIDATE_ARGUMENT),
            "the trampoline passes the candidate body from RBX"
        );
        assert!(
            code.windows(MOVE_FLOOR.len())
                .any(|window| window == MOVE_FLOOR),
            "the trampoline moves the returned floor to EDX"
        );
        assert!(
            code.windows(FREE_STANDING_TEST.len())
                .any(|window| window == FREE_STANDING_TEST),
            "the trampoline reproduces the replaced TEST CL,CL flags"
        );

        // KeepReturn::Rax discards the saved RAX with `LEA RSP,[RSP+8]` instead of a `POP RAX`.
        assert!(code
            .windows(5)
            .any(|window| window == [0x48, 0x8d, 0x64, 0x24, 0x08]));

        let resume = code.len() - 5;
        assert_eq!(code[resume], 0xe9);
        let displacement = i32::from_le_bytes(code[resume + 1..].try_into().unwrap()) as isize;
        assert_eq!(
            (CAVE + code.len()).wrapping_add_signed(displacement),
            CANDIDATE_SITE + CANDIDATE_SIZE
        );
    }

    /// A `Body` with every owned field initialized, like the game's own records.
    fn body() -> Body {
        let mut storage = MaybeUninit::<Body>::zeroed();
        let raw = storage.as_mut_ptr();
        unsafe {
            ptr::addr_of_mut!((*raw).base.base.base.class_name).write(EscadraString::new());
            ptr::addr_of_mut!((*raw).base.name).write(EscadraString::new());
            ptr::addr_of_mut!((*raw).oid).write(EscadraString::new());
            ptr::addr_of_mut!((*raw).ship_convertion_error).write(EscadraString::new());
            ptr::addr_of_mut!((*raw).logic_s1).write(EscadraString::new());
            ptr::addr_of_mut!((*raw).routs).write(CVec::empty());
            ptr::addr_of_mut!((*raw).slots).write(CVec::empty());
            ptr::addr_of_mut!((*raw).spasmcode).write(CVec::empty());
            ptr::addr_of_mut!((*raw).logic_editor).write(CVec::empty());
            ptr::addr_of_mut!((*raw).sectors).write(CVec::empty());
            ptr::addr_of_mut!((*raw).sprites).write(CVec::empty());
            let mut body = storage.assume_init();
            body.base.base.base.code = 0x123f;
            body
        }
    }

    unsafe extern "C" fn gun_flags(_: *const Body) -> u32 {
        0x20
    }

    unsafe extern "C" fn engine_flags(_: *const Body) -> u32 {
        0x100
    }

    unsafe extern "C" fn leg_flags(_: *const Body) -> u32 {
        0
    }

    fn rules(preset: ElevationPreset) -> ResolvedElevationRules {
        ElevationRules {
            preset,
            ..ElevationRules::default()
        }
        .resolve()
    }

    #[test]
    fn a_welded_part_keeps_its_own_level() {
        let mut candidate = body();
        candidate.floor = 4;
        let mut master = Box::new(body());
        candidate.base.master.target = &mut master.base;

        for rules in [
            rules(ElevationPreset::Vanilla),
            rules(ElevationPreset::Classic),
        ] {
            unsafe {
                assert_eq!(candidate_floor_with(&candidate, rules, gun_flags), 4);
                assert_eq!(candidate_floor_with(&candidate, rules, engine_flags), 4);
            }
        }
    }

    #[test]
    fn a_free_standing_part_adds_one_level_only_where_the_rules_keep_it() {
        let mut candidate = body();
        candidate.floor = 4;

        unsafe {
            let vanilla = rules(ElevationPreset::Vanilla);
            assert_eq!(candidate_floor_with(&candidate, vanilla, gun_flags), 5);
            assert_eq!(candidate_floor_with(&candidate, vanilla, engine_flags), 5);

            let classic = rules(ElevationPreset::Classic);
            assert_eq!(candidate_floor_with(&candidate, classic, gun_flags), 4);
            assert_eq!(candidate_floor_with(&candidate, classic, engine_flags), 4);
        }
    }

    #[test]
    fn each_category_follows_its_own_flag_and_legs_follow_guns() {
        let mut candidate = body();
        candidate.floor = 2;
        let mixed = ResolvedElevationRules {
            guns_block_arcs: false,
            engines_block_arcs: true,
            ..ResolvedElevationRules::default()
        };

        unsafe {
            assert_eq!(candidate_floor_with(&candidate, mixed, gun_flags), 2);
            assert_eq!(candidate_floor_with(&candidate, mixed, engine_flags), 3);
            // Legs and debris carry neither category bit.
            assert_eq!(candidate_floor_with(&candidate, mixed, leg_flags), 2);

            let mirrored = ResolvedElevationRules {
                guns_block_arcs: true,
                engines_block_arcs: false,
                ..ResolvedElevationRules::default()
            };
            assert_eq!(candidate_floor_with(&candidate, mirrored, gun_flags), 3);
            assert_eq!(candidate_floor_with(&candidate, mirrored, engine_flags), 2);
            assert_eq!(candidate_floor_with(&candidate, mirrored, leg_flags), 3);
        }
    }

    #[test]
    fn a_global_node_master_also_counts_as_free_standing() {
        let mut candidate = body();
        candidate.floor = 1;
        let mut global = Box::new(body());
        global.base.base.base.code = GLOBAL_NODE_CODE;
        candidate.base.master.target = &mut global.base;

        unsafe {
            assert_eq!(
                candidate_floor_with(&candidate, rules(ElevationPreset::Vanilla), gun_flags),
                2
            );
        }
    }

    #[test]
    fn a_null_candidate_has_no_level() {
        unsafe {
            assert_eq!(
                candidate_floor_with(ptr::null(), rules(ElevationPreset::Vanilla), gun_flags),
                0
            );
        }
    }
}
