//! Point-in-time local input evidence. The all-events clock can reset when
//! the active window changes even with no new keyboard or mouse event.
use crate::Point;
use std::time::{Duration, Instant};

unsafe extern "C" {
    fn skydive_motion_count() -> u32;
    fn skydive_motion_age() -> f64;
    fn skydive_discrete_age() -> f64;
}

#[derive(Clone)]
pub struct Gesture {
    start: Instant,
    moves: u32,
    pointer: Point,
}

pub struct InputChange {
    pub discrete: bool,
    pub movements: u32,
    pub distance: f64,
    pub last_move: Option<Duration>,
}

impl Gesture {
    pub fn capture() -> Option<Self> {
        let start = Instant::now();
        // SAFETY: Quartz exposes an aggregate motion count, never key data.
        let moves = unsafe { skydive_motion_count() };
        let pointer = crate::cursor_position()?;
        Some(Self {
            start,
            moves,
            pointer,
        })
    }

    pub fn change(&self) -> Option<InputChange> {
        if !crate::macos::event_access() {
            return None;
        }
        let after = crate::cursor_position()?;
        let raw_distance = (self.pointer.x - after.x).hypot(self.pointer.y - after.y);
        if !raw_distance.is_finite() {
            return None;
        }
        // SAFETY: the bridge reads only physical HID event counts and elapsed seconds.
        // Count catches movement away and back between two observations.
        let movements = unsafe { skydive_motion_count() }.wrapping_sub(self.moves);
        let distance = if crate::macos::matches_recent_agent_cursor(after) {
            0.0
        } else {
            raw_distance
        };
        let last_move = if movements == 0 {
            None
        } else {
            let age = Duration::try_from_secs_f64(unsafe { skydive_motion_age() }).ok()?;
            Some(self.start.elapsed().saturating_sub(age))
        };
        let elapsed = self.start.elapsed().as_secs_f64();
        let age = unsafe { skydive_discrete_age() };
        if !age.is_finite() || age < 0. {
            return None;
        }
        Some(InputChange {
            discrete: age < elapsed,
            movements,
            distance,
            last_move,
        })
    }

    // Any actual movement or discrete input interrupts ongoing work.
    pub fn check_input(&self) -> Option<bool> {
        let input = self.change()?;
        Some(input.quiet())
    }

    /// Active takeover check for bounded synthetic input windows: preempts on any
    /// physical discrete event (key press, mouse click, scroll) or intentional
    /// pointer travel (> 18pt away from baseline and not matching Skydive's own
    /// synthetic click target), while tolerating resting-finger sensor jitter.
    pub fn check_active_takeover(&self) -> Option<bool> {
        let input = self.change()?;
        Some(input.quiet_for_step())
    }
}

impl InputChange {
    fn quiet(&self) -> bool {
        !self.discrete && self.movements == 0 && self.distance == 0. && self.last_move.is_none()
    }

    fn quiet_for_step(&self) -> bool {
        !self.discrete && self.distance <= 18.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_stationary_input_is_quiet_during_dispatch() {
        let change = |discrete, movements, distance| InputChange {
            discrete,
            movements,
            distance,
            last_move: (movements > 0).then_some(Duration::ZERO),
        };
        assert!(change(false, 0, 0.).quiet());
        for input in [
            change(true, 0, 0.),
            change(false, 1, 0.),
            change(false, 2, 0.),
            change(false, 0, 0.1),
            change(false, 0, f64::NAN),
        ] {
            assert!(!input.quiet());
        }
        // Step-scoped active takeover tolerates sub-threshold micro-jitter while
        // preempting immediately on discrete events or intentional cursor travel.
        assert!(change(false, 2, 4.5).quiet_for_step());
        assert!(!change(true, 0, 0.).quiet_for_step());
        assert!(!change(false, 5, 24.0).quiet_for_step());
        assert!(!change(false, 0, f64::NAN).quiet_for_step());
    }
}
