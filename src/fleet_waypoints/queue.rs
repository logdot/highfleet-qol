//! Fleet waypoint queue orchestration and the pure loop-closure rule.
//!
//! The native `Escadra::waypoints` list is the queue (`Vec2` nodes at `Escadra + 0x318`).
//! This module only appends/clears its nodes, maintains the per-fleet loop cycle, and mirrors the
//! aircraft-group panel drawing.

use std::{
    collections::HashMap,
    sync::{Mutex, OnceLock},
};

use crate::fleet_waypoints::native::{self, Vec2};

/// The aircraft-group loop radius: a point within 20 world units of an earlier waypoint closes
/// the loop (`distanceSq < 400.0` in `GUI_ClickFunc`, `MapCraft` branch).
pub(crate) const LOOP_DISTANCE_SQ: f32 = 400.0;

/// Upper bounds so a corrupted list can never cause an unbounded walk.
const MAX_READ_POINTS: usize = 4096;
const MAX_DRAW_POINTS: usize = 512;

fn cycles() -> &'static Mutex<HashMap<usize, i32>> {
    static CYCLES: OnceLock<Mutex<HashMap<usize, i32>>> = OnceLock::new();
    CYCLES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn lock_cycles() -> std::sync::MutexGuard<'static, HashMap<usize, i32>> {
    cycles()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn cycle_of(fleet: usize) -> i32 {
    lock_cycles().get(&fleet).copied().unwrap_or(0)
}

fn set_cycle(fleet: usize, cycle: i32) {
    let mut map = lock_cycles();
    if cycle > 0 {
        map.insert(fleet, cycle);
    } else {
        map.remove(&fleet);
    }
}

pub(crate) fn remove_fleet(fleet: usize) {
    lock_cycles().remove(&fleet);
}

/// Finds the arm of a loop-closing click in a queue that already includes the new point last.
///
/// Matches the aircraft-group rule: scan older waypoints from `len - 3` down to `0` (the
/// immediately preceding waypoint is skipped), comparing against the new point at `len - 1`.
/// On a hit the new point is dropped and the loop length is `(len - 1) - i`, i.e. the number of
/// retained waypoints starting at `i`.
pub(crate) fn loop_cycle(points: &[Vec2]) -> Option<i32> {
    let len = points.len();
    if len < 3 {
        return None;
    }

    let new_point = points[len - 1];
    let mut i = len - 3;
    loop {
        if points[i].distance_sq(new_point) < LOOP_DISTANCE_SQ {
            return Some((len - 1 - i) as i32);
        }
        if i == 0 {
            return None;
        }
        i -= 1;
    }
}

/// Handles a `Ctrl+RMB` order for the selected ship escadra: append, close a loop if the click
/// is near an older waypoint, and activate the fleet like a vanilla map order.
pub(crate) unsafe fn append_waypoint(fleet: usize, point: Vec2) -> bool {
    let count_before = unsafe { native::waypoint_count(fleet) };
    if !unsafe { native::push_waypoint(fleet, point) } {
        log::error!("Fleet waypoints: could not allocate a waypoint cell");
        return false;
    }

    // Every RMB map click resets the aircraft-group cycle; only a loop-closing click sets it again.
    set_cycle(fleet, 0);

    let capacity = count_before.saturating_add(1).min(MAX_READ_POINTS);
    let mut points = vec![Vec2::ZERO; capacity];
    let read = unsafe { native::read_waypoints_into(fleet, &mut points) };
    points.truncate(read);

    let mut cycle = 0i32;
    if read == count_before.saturating_add(1) {
        if let Some(found) = loop_cycle(&points) {
            // Drop the just-appended point; the loop closes from the old tail back to waypoint i.
            unsafe { native::pop_tail_waypoint(fleet) };
            cycle = found;
            set_cycle(fleet, cycle);
        }
    }

    unsafe { native::activate_fleet_order(fleet) };

    let count_after = unsafe { native::waypoint_count(fleet) };
    log::info!(
        "Fleet waypoints: ctrl+rmb waypoint at ({:.1}, {:.1}): queue {}, cycle {}",
        point.x,
        point.y,
        count_after,
        cycle
    );
    true
}

/// Plain `RMB` replaces any queued path with a single-point queue holding `point`, then vanilla
/// runs the normal move order (target link, tutorial checks, takeoff flags).
pub(crate) unsafe fn reset_queue_to_point(fleet: usize, point: Option<Vec2>) {
    let old_count = unsafe { native::waypoint_count(fleet) };
    unsafe { native::clear_waypoints(fleet) };
    remove_fleet(fleet);

    let Some(point) = point else {
        if old_count > 0 {
            log::info!("Fleet waypoints: rmb cleared a queue of {old_count} waypoint(s)");
        }
        return;
    };

    if !unsafe { native::push_waypoint(fleet, point) } {
        log::error!("Fleet waypoints: could not allocate the first waypoint cell");
        return;
    }

    log::info!(
        "Fleet waypoints: rmb first waypoint at ({:.1}, {:.1}): queue 1, cycle 0 (cleared {})",
        point.x,
        point.y,
        old_count
    );
}

/// Called immediately before `UpdateStrategicFleet` pops a waypoint. When the looping queue is
/// down to its cycle window, copies the head point to the tail so the loop repeats forever.
pub(crate) unsafe fn reinsert_loop_head(fleet: usize) {
    let cycle = cycle_of(fleet);
    if cycle <= 0 {
        return;
    }

    let count = unsafe { native::waypoint_count(fleet) };
    if count != cycle as usize {
        return;
    }

    let head = unsafe { native::waypoint_list_head(fleet) };
    if head == 0 {
        return;
    }
    // SAFETY: head is the sentinel; its next cell payload is the point about to be popped.
    unsafe {
        let first = *(head as *const usize);
        if first == head || first == 0 {
            return;
        }
        let point = *((first + 0x10) as *const Vec2);
        let _ = native::push_waypoint(fleet, point);
    }
}

/// Draws the queued ship path and its loop-closing segment like `displayAircraftStrategicMap`.
pub(crate) unsafe fn draw_fleet_queue(fleet: usize) {
    let cycle = cycle_of(fleet);
    if unsafe { native::waypoint_count(fleet) } > MAX_DRAW_POINTS {
        return;
    }
    let mut points = [Vec2::ZERO; MAX_DRAW_POINTS];
    let count = unsafe { native::read_waypoints_into(fleet, &mut points) };
    if count < 2 {
        return;
    }

    let zoom = native::zoom_factor();
    for point in &mut points[..count] {
        *point = unsafe { native::project_world_point(*point, zoom) };
    }

    let selected = native::player_escadra() == fleet;
    let width = if selected { 2.0 } else { 1.0 };
    let colour = if selected { 0xffff_ffff } else { 0xffa8_fc00 };

    for pair in points[..count].windows(2) {
        unsafe { native::draw_map_line(pair[0], pair[1], width, colour) };
    }

    if cycle > 0 && count >= cycle as usize {
        let loop_start = count - cycle as usize;
        unsafe { native::draw_map_line(points[count - 1], points[loop_start], width, colour) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f32, y: f32) -> Vec2 {
        Vec2::new(x, y)
    }

    #[test]
    fn short_queues_cannot_loop() {
        assert_eq!(loop_cycle(&[]), None);
        assert_eq!(loop_cycle(&[point(0.0, 0.0)]), None);
        assert_eq!(loop_cycle(&[point(0.0, 0.0), point(50.0, 0.0)]), None);
    }

    #[test]
    fn returning_to_the_first_point_closes_the_whole_queue() {
        let points = [
            point(0.0, 0.0),
            point(100.0, 0.0),
            point(100.0, 100.0),
            point(5.0, 5.0),
        ];
        assert_eq!(loop_cycle(&points), Some(3));
    }

    #[test]
    fn loop_scan_skips_only_the_immediately_preceding_point() {
        // len = 3: i = 0 compares with waypoint 0, not waypoint 1.
        let points = [point(0.0, 0.0), point(100.0, 0.0), point(100.0, 10.0)];
        assert_eq!(loop_cycle(&points), None);

        // A click near waypoint 2 (the immediately preceding point, index len - 2) is skipped.
        let points = [
            point(0.0, 0.0),
            point(100.0, 0.0),
            point(200.0, 0.0),
            point(200.0, 5.0),
        ];
        assert_eq!(loop_cycle(&points), None);

        // A click near waypoint 1 (index len - 3) closes the loop over waypoints 1..2.
        let points = [
            point(0.0, 0.0),
            point(100.0, 0.0),
            point(200.0, 0.0),
            point(102.0, 1.0),
        ];
        assert_eq!(loop_cycle(&points), Some(2));
    }

    #[test]
    fn approach_points_stay_outside_the_loop_window() {
        let points = [
            point(-100.0, 0.0),
            point(0.0, 0.0),
            point(100.0, 0.0),
            point(100.0, 100.0),
            point(3.0, -3.0),
        ];
        assert_eq!(loop_cycle(&points), Some(4 - 1));
    }
}
