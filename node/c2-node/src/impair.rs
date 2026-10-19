//! What a node sends to the mesh waits here, and leaves in priority order (ARCHITECTURE.md §5.3).
//!
//! On a good link the queue is empty: everything goes out as it arrives. Under a byte-rate cap it
//! fills, and drains commands first and positions last, keeping only the latest position per
//! entity, so a slow link costs freshness and never an order. The same place applies the test
//! harness's impairment (loss, latency, a hard cut), so the whole picture can be watched degrading.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::pb::LinkImpairment;

/// Sending priority, highest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    /// Presence, task records: small and never starved.
    Command = 0,
    /// Alerts.
    Alert = 1,
    /// Zones, corrections, deletes.
    Durable = 2,
    /// Positions and health: only the latest per entity is kept.
    Ephemeral = 3,
}

/// The widest the position interval gets: an entity's position goes out at least this often.
pub const MAX_INTERVAL: Duration = Duration::from_secs(30);
/// A position waiting this much longer than the interval means the link is falling behind.
const LATE: Duration = Duration::from_secs(1);

/// One message waiting: its key expression and encoded bytes.
pub type Outgoing = (String, Vec<u8>);

#[derive(Default)]
struct Queue {
    ordered: [VecDeque<Outgoing>; 3],
    /// Ephemeral messages by key, latest only, in the order the keys first queued.
    latest: HashMap<String, Vec<u8>>,
    keys: VecDeque<String>,
    /// When each waiting position was first queued.
    since: HashMap<String, Instant>,
    /// When each entity's position last went out.
    sent: HashMap<String, Instant>,
    /// The least time between two sends of one entity's position; zero for every update.
    interval: Duration,
    /// Bytes sent since the last `adapt`, to tell how busy the link is.
    sent_bytes: usize,
}

#[derive(Default)]
pub struct Outbox {
    queue: Mutex<Queue>,
    impairment: Mutex<LinkImpairment>,
    seed: AtomicU64,
}

impl Outbox {
    pub fn new() -> Outbox {
        let seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1)
            | 1;
        Outbox {
            seed: AtomicU64::new(seed),
            ..Default::default()
        }
    }

    pub fn push(&self, tier: Tier, key: String, bytes: Vec<u8>) {
        let mut q = self.queue.lock().expect("queue lock");
        match tier {
            Tier::Ephemeral => {
                if q.latest.insert(key.clone(), bytes).is_none() {
                    q.since.insert(key.clone(), Instant::now());
                    q.keys.push_back(key);
                }
            }
            t => q.ordered[t as usize].push_back((key, bytes)),
        }
    }

    /// The next message to send, highest tier first, and whether it is a position (which the
    /// impairment may lose; everything else is delivered reliably, as Zenoh's reliable channel).
    pub fn pop(&self) -> Option<(bool, Outgoing)> {
        let mut q = self.queue.lock().expect("queue lock");
        for tier in 0..3 {
            if let Some(m) = q.ordered[tier].pop_front() {
                q.sent_bytes += m.1.len();
                return Some((false, m));
            }
        }
        // The first position whose entity hasn't been sent within the interval. The others wait,
        // and are overwritten by newer positions meanwhile: that is the down-sampling.
        let interval = q.interval;
        let ready = q
            .keys
            .iter()
            .position(|k| q.sent.get(k).is_none_or(|last| last.elapsed() >= interval))?;
        let key = q.keys.remove(ready)?;
        let bytes = q.latest.remove(&key)?;
        q.since.remove(&key);
        q.sent_bytes += bytes.len();
        q.sent.insert(key.clone(), Instant::now());
        Some((true, (key, bytes)))
    }

    /// Widens the position interval while positions wait longer than it allows (the link can't
    /// carry them that often), and narrows it again while the link is less than half used.
    /// Called once a second.
    pub fn adapt(&self) {
        let rate = self.impairment().rate_bytes_per_s;
        let mut q = self.queue.lock().expect("queue lock");
        let oldest = q
            .since
            .values()
            .map(Instant::elapsed)
            .max()
            .unwrap_or_default();
        let late = oldest.saturating_sub(q.interval) > LATE;
        let busy = rate > 0 && q.sent_bytes * 2 > rate as usize;
        q.sent_bytes = 0;
        q.interval = if rate == 0 {
            Duration::ZERO
        } else if late {
            (q.interval * 2).clamp(Duration::from_secs(1), MAX_INTERVAL)
        } else if !busy {
            match q.interval / 2 {
                half if half < Duration::from_secs(1) => Duration::ZERO,
                half => half,
            }
        } else {
            q.interval
        };
        // Forget entities not sent for a long while, so the table doesn't grow without end.
        q.sent.retain(|_, last| last.elapsed() < MAX_INTERVAL * 2);
    }

    /// The position interval now.
    pub fn interval(&self) -> Duration {
        self.queue.lock().expect("queue lock").interval
    }

    /// How long the oldest waiting position has waited.
    pub fn oldest(&self) -> Duration {
        let q = self.queue.lock().expect("queue lock");
        q.since
            .values()
            .map(Instant::elapsed)
            .max()
            .unwrap_or_default()
    }

    pub fn len(&self) -> usize {
        let q = self.queue.lock().expect("queue lock");
        q.ordered.iter().map(VecDeque::len).sum::<usize>() + q.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn impairment(&self) -> LinkImpairment {
        *self.impairment.lock().expect("impairment lock")
    }

    pub fn set_impairment(&self, i: LinkImpairment) {
        *self.impairment.lock().expect("impairment lock") = i;
    }

    /// Whether this message is lost, by the impairment's loss rate.
    pub fn lost(&self) -> bool {
        let loss = self.impairment().loss;
        loss > 0.0 && self.uniform() < f64::from(loss)
    }

    /// How long sending `bytes` takes at the capped rate; zero without a cap.
    pub fn airtime(&self, bytes: usize) -> Duration {
        let rate = self.impairment().rate_bytes_per_s;
        if rate == 0 {
            return Duration::ZERO;
        }
        Duration::from_secs_f64(bytes as f64 / f64::from(rate))
    }

    /// A uniform number in [0, 1) from a xorshift generator: enough for a test harness.
    fn uniform(&self) -> f64 {
        let mut x = self.seed.load(Ordering::Relaxed);
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.seed.store(x, Ordering::Relaxed);
        (x >> 11) as f64 / (1u64 << 53) as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn out(o: &Outbox) -> Vec<String> {
        std::iter::from_fn(|| o.pop())
            .map(|(_, (k, b))| format!("{k}:{}", b[0]))
            .collect()
    }

    #[test]
    fn commands_leave_first_and_positions_keep_only_the_latest() {
        let o = Outbox::new();
        o.push(Tier::Ephemeral, "eph/a".into(), vec![1]);
        o.push(Tier::Ephemeral, "eph/b".into(), vec![1]);
        o.push(Tier::Durable, "dur/z".into(), vec![1]);
        o.push(Tier::Ephemeral, "eph/a".into(), vec![2]);
        o.push(Tier::Command, "dur/task".into(), vec![1]);
        o.push(Tier::Alert, "dur/alert".into(), vec![1]);
        assert_eq!(o.len(), 5);
        assert_eq!(
            out(&o),
            ["dur/task:1", "dur/alert:1", "dur/z:1", "eph/a:2", "eph/b:1"]
        );
        assert!(o.is_empty());
    }

    /// Backdates when a position was queued, as if it had been waiting `by`.
    fn waited(o: &Outbox, key: &str, by: Duration) {
        let mut q = o.queue.lock().unwrap();
        q.since.insert(key.into(), Instant::now() - by);
    }

    #[test]
    fn a_backed_up_link_spaces_positions_out_and_recovers() {
        let o = Outbox::new();
        o.set_impairment(LinkImpairment {
            rate_bytes_per_s: 100,
            ..Default::default()
        });
        // A position that has waited 2 s past the interval: the link is behind, so the interval
        // widens, doubling each time it stays behind.
        o.push(Tier::Ephemeral, "eph/a".into(), vec![0; 80]);
        waited(&o, "eph/a", Duration::from_secs(2));
        o.adapt();
        assert_eq!(o.interval(), Duration::from_secs(1));
        waited(&o, "eph/a", Duration::from_millis(3500));
        o.adapt();
        assert_eq!(o.interval(), Duration::from_secs(2));

        // A position just sent waits out the interval; another entity's goes first.
        assert!(o.pop().is_some());
        o.push(Tier::Ephemeral, "eph/a".into(), vec![1]);
        o.push(Tier::Ephemeral, "eph/b".into(), vec![1]);
        assert_eq!(o.pop().unwrap().1.0, "eph/b");
        assert!(o.pop().is_none());
        assert_eq!(o.len(), 1);

        // Busy (81 of 100 bytes sent) and on time: it holds.
        o.adapt();
        assert_eq!(o.interval(), Duration::from_secs(2));

        // Idle: it narrows back to every update.
        o.adapt();
        assert_eq!(o.interval(), Duration::from_secs(1));
        o.adapt();
        assert_eq!(o.interval(), Duration::ZERO);
        assert!(o.pop().is_some());
    }

    #[test]
    fn loss_and_airtime_follow_the_setting() {
        let o = Outbox::new();
        assert!(!o.lost());
        assert_eq!(o.airtime(1200), Duration::ZERO);
        o.set_impairment(LinkImpairment {
            loss: 0.5,
            rate_bytes_per_s: 1200,
            ..Default::default()
        });
        assert_eq!(o.airtime(1200), Duration::from_secs(1));
        let lost = (0..2000).filter(|_| o.lost()).count();
        assert!((800..1200).contains(&lost), "{lost} of 2000 lost");
    }
}
