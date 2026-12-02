//! Optional suppression of the defence-arc overlay.
//!
//! `BattleHud_DrawCombatMarkers` splits a full turn into forty bins of nine degrees and adds every ready weapon's loaded rounds to the bins its cone covers.
//! It then draws one annulus segment per non-empty bin, and the segment thickness is that bin's round count.
//! That is the yellow-green band drawn around ships: a Palash (KAZ) arc shrinks as the module spends charges, and it appears for friend and foe alike.
//! On Steam 1.163 the pass (`0x14029c5c0`) calls `Gfx_DrawArcRing` (`0x14024af20`) inside that per-bin loop, at `0x14029d2ea`.
//! On Steam 1.151 the same call sits in `afterBattleStars??` (`0x140279700`) at `0x140279941` and reaches `Gfx_DrawArcRing` at `0x140229cc0`, using the fixed thickness that version draws.
//! NOPping that single call removes the whole overlay and leaves the rest of the pass untouched.

use patchy::{PatchSession, Result};

/// Five-byte `CALL Gfx_DrawArcRing` in the Steam 1.151 battle HUD pass.
#[cfg(feature = "1_151")]
const ARC_RING_CALL: usize = 0x140279941;

/// Five-byte `CALL Gfx_DrawArcRing` in the Steam 1.163 battle HUD pass.
#[cfg(not(feature = "1_151"))]
const ARC_RING_CALL: usize = 0x14029d2ea;

/// Stops the defence arcs from being drawn around ships.
pub unsafe fn prepare(session: &mut PatchSession) -> Result {
    // SAFETY: The instruction is a complete five-byte call whose return value is unused.
    unsafe { session.overwrite(ARC_RING_CALL, &[0x90; 5])? };

    log::info!("Prepared defence-arc overlay suppression at {ARC_RING_CALL:#x}");
    Ok(())
}
