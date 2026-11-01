//! How often an order held for a node out of reach is sent again (MISSIONS_PLAN step 1, REWORK_PLAN
//! 3.6): soon at first, then less and less often while the silence lasts, and at once, from the start,
//! the moment that node is heard again.

/// The first wait, and the longest.
pub const FIRST_MS: i64 = 2_000;
pub const MOST_MS: i64 = 30_000;

/// One held order's resends.
#[derive(Debug, Clone, Copy)]
pub struct Backoff {
    /// Not sent again before this.
    next_ms: i64,
    /// The wait after the next send.
    gap_ms: i64,
    /// Whether its node was up when last looked at.
    up: bool,
}

impl Backoff {
    pub fn new(up: bool) -> Backoff {
        Backoff {
            next_ms: 0,
            gap_ms: FIRST_MS,
            up,
        }
    }

    /// Whether to send it again now, given whether its node is up; if so, the next send waits twice
    /// as long, up to `MOST_MS`. A node coming back up starts it over, at once.
    pub fn due(&mut self, now_ms: i64, up: bool) -> bool {
        if up && !self.up {
            self.next_ms = 0;
            self.gap_ms = FIRST_MS;
        }
        self.up = up;
        if now_ms < self.next_ms {
            return false;
        }
        self.next_ms = now_ms + self.gap_ms;
        self.gap_ms = (self.gap_ms * 2).min(MOST_MS);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The times it sends, ticking every `tick` ms for `for_ms`, its node down throughout.
    fn sends(b: &mut Backoff, from: i64, for_ms: i64, tick: i64, up: bool) -> Vec<i64> {
        (0..for_ms / tick)
            .map(|i| from + i * tick)
            .filter(|&t| b.due(t, up))
            .collect()
    }

    #[test]
    fn the_waits_grow_to_thirty_seconds_while_its_node_is_silent() {
        let mut b = Backoff::new(false);
        let at = sends(&mut b, 0, 120_000, 1_000, false);
        let gaps: Vec<i64> = at.windows(2).map(|w| w[1] - w[0]).collect();
        assert_eq!(gaps, vec![2_000, 4_000, 8_000, 16_000, 30_000, 30_000]);
    }

    #[test]
    fn its_node_heard_again_sends_at_once_and_starts_over() {
        let mut b = Backoff::new(false);
        sends(&mut b, 0, 60_000, 1_000, false);
        // Mid-wait, the node is back: sent there and then, and again 2 s on, not 30.
        assert!(b.due(61_000, true));
        assert!(!b.due(62_000, true));
        assert!(b.due(63_000, true));
    }
}
