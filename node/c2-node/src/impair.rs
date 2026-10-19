//! What a node sends to the mesh waits here, and leaves in priority order (ARCHITECTURE.md §5.3).
//!
//! On a good link the queue is empty: everything goes out as it arrives. Under a byte-rate cap it
//! fills, and drains commands first and positions last, keeping only the latest position per
//! entity, so a slow link costs freshness and never an order. The same place applies the test
//! harness's impairment (loss, latency, a hard cut), so the whole picture can be watched degrading.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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

/// One message waiting: its key expression and encoded bytes.
pub type Outgoing = (String, Vec<u8>);

#[derive(Default)]
struct Queue {
    ordered: [VecDeque<Outgoing>; 3],
    /// Ephemeral messages by key, latest only, in the order the keys first queued.
    latest: HashMap<String, Vec<u8>>,
    keys: VecDeque<String>,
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
                return Some((false, m));
            }
        }
        let key = q.keys.pop_front()?;
        let bytes = q.latest.remove(&key)?;
        Some((true, (key, bytes)))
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
