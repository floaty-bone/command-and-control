//! The alert table: plain data like the store, no I/O.
//!
//! The sim evaluates alerts and republishes them every tick; operators acknowledge them through
//! the node. Acknowledging is the operator's write, so it is sticky against a republish.

use std::collections::HashMap;

use crate::pb::Alert;

#[derive(Default)]
pub struct Alerts {
    by_id: HashMap<String, Alert>,
    order: Vec<String>,
}

impl Alerts {
    pub fn new() -> Self {
        Self::default()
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
        (alert, created)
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
    fn unknown_alert_is_refused() {
        assert!(Alerts::new().acknowledge("nope").is_err());
    }
}
