//! Hybrid logical clocks (ARCHITECTURE.md §4.3).
//!
//! A stamp is wall-clock milliseconds, a logical counter and the node id. Stamps from one clock
//! always increase, even if the wall clock steps back; observing a stamp from another node moves
//! this clock past it, so anything stamped afterwards orders after what it has seen.

use std::cmp::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::pb::Hlc;

/// The order of two stamps: physical time, then the counter, then the node id as the last
/// tie-break, so two different stamps are never equal.
pub fn compare(a: &Hlc, b: &Hlc) -> Ordering {
    (a.physical_ms, a.logical, a.node_id.as_str()).cmp(&(
        b.physical_ms,
        b.logical,
        b.node_id.as_str(),
    ))
}

pub struct Clock {
    node_id: String,
    physical_ms: u64,
    logical: u32,
    /// Where the wall time comes from: the system clock, or a fixed source in tests.
    wall: fn() -> u64,
}

fn system_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl Clock {
    pub fn new(node_id: impl Into<String>) -> Self {
        Self::with_wall(node_id, system_ms)
    }

    pub fn with_wall(node_id: impl Into<String>, wall: fn() -> u64) -> Self {
        Self {
            node_id: node_id.into(),
            physical_ms: 0,
            logical: 0,
            wall,
        }
    }

    pub fn node_id(&self) -> &str {
        &self.node_id
    }

    /// A new stamp, later than every stamp this clock has made or observed.
    pub fn now(&mut self) -> Hlc {
        let wall = (self.wall)();
        if wall > self.physical_ms {
            self.physical_ms = wall;
            self.logical = 0;
        } else {
            self.logical += 1;
        }
        self.stamp()
    }

    /// Moves the clock past a stamp received from elsewhere.
    pub fn observe(&mut self, remote: &Hlc) {
        let wall = (self.wall)();
        let top = wall.max(self.physical_ms).max(remote.physical_ms);
        self.logical = match (top == self.physical_ms, top == remote.physical_ms) {
            (true, true) => self.logical.max(remote.logical) + 1,
            (true, false) => self.logical + 1,
            (false, true) => remote.logical + 1,
            (false, false) => 0,
        };
        self.physical_ms = top;
    }

    /// Puts the clock back at a stamp it made before a restart: the next stamp orders after
    /// it, even if the wall clock is behind. Like `observe`, without moving past it yet.
    pub fn restore(&mut self, last: &Hlc) {
        if (last.physical_ms, last.logical) > (self.physical_ms, self.logical) {
            self.physical_ms = last.physical_ms;
            self.logical = last.logical;
        }
    }

    /// The latest stamp made or observed, without advancing the clock.
    pub fn last(&self) -> Hlc {
        self.stamp()
    }

    fn stamp(&self) -> Hlc {
        Hlc {
            physical_ms: self.physical_ms,
            logical: self.logical,
            node_id: self.node_id.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_increase_even_when_the_wall_clock_stands_still() {
        let mut c = Clock::with_wall("n1", || 1_000);
        let a = c.now();
        let b = c.now();
        assert_eq!(compare(&a, &b), Ordering::Less);
        assert_eq!((b.physical_ms, b.logical), (1_000, 1));
    }

    #[test]
    fn observing_a_stamp_from_the_future_moves_past_it() {
        let mut c = Clock::with_wall("n1", || 1_000);
        let remote = Hlc {
            physical_ms: 5_000,
            logical: 3,
            node_id: "n2".into(),
        };
        c.observe(&remote);
        let next = c.now();
        assert_eq!(compare(&remote, &next), Ordering::Less);
    }

    #[test]
    fn a_restored_clock_stamps_after_the_stored_stamp() {
        let stored = Hlc {
            physical_ms: 5_000,
            logical: 3,
            node_id: "n1".into(),
        };
        // Wall clock behind the stored stamp.
        let mut behind = Clock::with_wall("n1", || 1_000);
        behind.restore(&stored);
        assert_eq!(compare(&stored, &behind.now()), Ordering::Less);
        // Wall clock ahead of it.
        let mut ahead = Clock::with_wall("n1", || 9_000);
        ahead.restore(&stored);
        assert_eq!(compare(&stored, &ahead.now()), Ordering::Less);
    }

    #[test]
    fn node_id_breaks_ties() {
        let a = Hlc {
            physical_ms: 1,
            logical: 0,
            node_id: "a".into(),
        };
        let b = Hlc {
            physical_ms: 1,
            logical: 0,
            node_id: "b".into(),
        };
        assert_eq!(compare(&a, &b), Ordering::Less);
    }
}
