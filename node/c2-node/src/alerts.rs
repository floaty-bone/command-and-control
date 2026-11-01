//! The alert table: plain data like the store, no I/O.
//!
//! The sim evaluates alerts and republishes them every tick; operators acknowledge them through
//! the node. Acknowledging is the operator's write, so it is sticky against a republish.

use std::collections::HashMap;

use crate::pb::Alert;

/// How many cleared alerts are kept; every active one is kept.
pub const MAX_CLEARED: usize = 500;

pub struct Alerts {
    by_id: HashMap<String, Alert>,
    order: Vec<String>,
    /// Ids dropped by the history bound since the last `drain_dropped`.
    dropped: Vec<String>,
    max_cleared: usize,
}

impl Default for Alerts {
    fn default() -> Self {
        Self::with_max_cleared(MAX_CLEARED)
    }
}

impl Alerts {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_max_cleared(max_cleared: usize) -> Self {
        Alerts {
            by_id: HashMap::new(),
            order: Vec::new(),
            dropped: Vec::new(),
            max_cleared,
        }
    }

    /// Puts back alerts read from storage, oldest first.
    pub fn restore(alerts: Vec<Alert>) -> Self {
        let mut a = Alerts::default();
        for alert in alerts {
            a.order.push(alert.alert_id.clone());
            a.by_id.insert(alert.alert_id.clone(), alert);
        }
        a
    }

    pub fn get(&self, id: &str) -> Option<&Alert> {
        self.by_id.get(id)
    }

    /// Upserts by `alert_id`. Returns the stored alert and whether it is new.
    pub fn publish(&mut self, mut alert: Alert) -> (Alert, bool) {
        let held = self.by_id.get(&alert.alert_id);
        let created = held.is_none();
        if let Some(held) = held {
            alert.acknowledged = alert.acknowledged || held.acknowledged;
        } else {
            self.order.push(alert.alert_id.clone());
        }
        self.by_id.insert(alert.alert_id.clone(), alert.clone());
        self.bound_history();
        (alert, created)
    }

    /// Keeps every active alert and the `max_cleared` most recently cleared; drops the rest.
    fn bound_history(&mut self) {
        let mut cleared: Vec<(i64, usize)> = self
            .order
            .iter()
            .enumerate()
            .filter_map(|(i, id)| {
                let t = self.by_id.get(id)?.cleared_time.as_ref()?;
                Some((t.seconds, i))
            })
            .collect();
        if cleared.len() <= self.max_cleared {
            return;
        }
        // Oldest cleared first; the position breaks ties.
        cleared.sort();
        let excess = cleared.len() - self.max_cleared;
        let gone: Vec<String> = cleared[..excess]
            .iter()
            .map(|(_, i)| self.order[*i].clone())
            .collect();
        for id in &gone {
            self.by_id.remove(id);
        }
        self.order.retain(|id| !gone.contains(id));
        self.dropped.extend(gone);
    }

    /// The ids dropped by the history bound since the last call, so the database can follow.
    pub fn drain_dropped(&mut self) -> Vec<String> {
        std::mem::take(&mut self.dropped)
    }

    pub fn acknowledge(&mut self, id: &str) -> Result<Alert, String> {
        let alert = self.by_id.get_mut(id).ok_or("no such alert")?;
        alert.acknowledged = true;
        Ok(alert.clone())
    }

    /// In the order they were first published.
    pub fn all(&self) -> Vec<Alert> {
        self.order
            .iter()
            .filter_map(|id| self.by_id.get(id).cloned())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alert(id: &str, acknowledged: bool) -> Alert {
        Alert {
            alert_id: id.into(),
            acknowledged,
            ..Default::default()
        }
    }

    #[test]
    fn publish_creates_then_updates() {
        let mut a = Alerts::new();
        assert!(a.publish(alert("a1", false)).1);
        assert!(!a.publish(alert("a1", false)).1);
        a.publish(alert("a2", false));
        let ids: Vec<_> = a.all().into_iter().map(|x| x.alert_id).collect();
        assert_eq!(ids, ["a1", "a2"]);
    }

    #[test]
    fn acknowledgement_survives_a_republish() {
        let mut a = Alerts::new();
        a.publish(alert("a1", false));
        a.acknowledge("a1").unwrap();
        let (kept, _) = a.publish(alert("a1", false));
        assert!(kept.acknowledged);
    }

    #[test]
    fn history_keeps_active_alerts_and_the_latest_cleared() {
        let cleared_at = |id: &str, secs: i64| Alert {
            alert_id: id.into(),
            cleared_time: Some(prost_types::Timestamp {
                seconds: secs,
                nanos: 0,
            }),
            ..Default::default()
        };
        let mut a = Alerts::with_max_cleared(2);
        a.publish(alert("active", false));
        a.publish(cleared_at("c1", 10));
        a.publish(cleared_at("c2", 20));
        assert!(a.drain_dropped().is_empty());
        a.publish(cleared_at("c3", 30));
        assert_eq!(a.drain_dropped(), ["c1"]);
        let ids: Vec<_> = a.all().into_iter().map(|x| x.alert_id).collect();
        assert_eq!(ids, ["active", "c2", "c3"]);
        assert!(a.drain_dropped().is_empty());
    }

    #[test]
    fn unknown_alert_is_refused() {
        assert!(Alerts::new().acknowledge("nope").is_err());
    }
}
