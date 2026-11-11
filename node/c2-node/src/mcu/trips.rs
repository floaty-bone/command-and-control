//! What the flight controller's monitors tripped on, told to operators (ROUTE_PLANNING_PLAN step 7.2). A trip is an
//! alert saying what was done ("Fuel to GMMX below reserve · diverting"), cleared when its recovery ends; the node
//! plans the order again from where the vehicle is after a climb, a turn away or a hold, and the new route uploaded
//! ends the recovery. Repeated trips in one flight raise *Planner and monitor disagree*.

use std::sync::Arc;

use super::guard::Upload;
use super::wire::{GuardTrip, Monitor, Recovery};
use crate::node::Node;
use crate::pb::{Alert, AlertLevel};

/// What an upload's fences and sites are called, in its order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Labels {
    /// Each fence's zone name, and whether it is a keep-in.
    pub fences: Vec<(String, bool)>,
    pub sites: Vec<String>,
}

impl Labels {
    pub fn of(up: &Upload) -> Labels {
        Labels {
            fences: up
                .fences
                .iter()
                .map(|f| (f.name.clone(), f.kind == super::wire::FenceKind::KeepIn))
                .collect(),
            sites: up.sites.iter().map(|s| s.name.clone()).collect(),
        }
    }
}

/// From the second trip in a flight.
pub const DISAGREE_AFTER: usize = 2;

/// What the flight controller met and what it did, as one line: "Fuel to GMMX below reserve · diverting".
pub fn line(t: &GuardTrip, labels: Option<&Labels>) -> String {
    let i = usize::from(t.index);
    let site = || {
        labels
            .and_then(|l| l.sites.get(i))
            .cloned()
            .unwrap_or_else(|| "a landing site".into())
    };
    let (fence, keep_in) = labels
        .and_then(|l| l.fences.get(i))
        .cloned()
        .unwrap_or_else(|| ("a fence".into(), false));
    // A divert after another trip, on its own: the index is the site, and the monitor tripped again.
    let again = t.recovery == Recovery::Divert && t.monitor != Monitor::Fuel;
    let what = match t.monitor {
        _ if again => match t.monitor {
            Monitor::Terrain => "Below the safe altitude again".to_string(),
            Monitor::Fence => "At a fence again".to_string(),
            _ => "Off route again".to_string(),
        },
        Monitor::Terrain if t.by > 0.0 => format!("{:.0} m below the safe altitude", t.by),
        Monitor::Terrain => "Sinking to the safe altitude".to_string(),
        Monitor::Fence if keep_in && t.by < 0.0 => format!("Outside {fence}"),
        Monitor::Fence if keep_in => format!("Leaving {fence}"),
        Monitor::Fence if t.by < 0.0 => format!("Inside {fence}"),
        Monitor::Fence => format!("Approaching {fence}"),
        Monitor::Fuel => format!("Fuel to {} below reserve", site()),
        Monitor::Conformance => format!("Off route by {:.0} m", t.by),
    };
    let did = match t.recovery {
        Recovery::Climb => "climbing".to_string(),
        Recovery::TurnAway => "turning away".to_string(),
        Recovery::Divert if again => format!("diverting to {}", site()),
        Recovery::Divert => "diverting".to_string(),
        Recovery::Hold => "holding".to_string(),
        Recovery::Ended => "recovered".to_string(),
    };
    format!("{what} · {did}")
}

/// A trip report from the flight controller: at once, each second while its recovery lasts, and once when it ends.
pub async fn take(node: &Arc<Node>, t: GuardTrip) {
    // What changed: a new trip, or the end of one; and what it is called.
    let (asset, name, new, ended, said, flight, replan) = {
        let mut st = node.state.lock().await;
        let Some(mcu) = st.mcu.as_mut() else { return };
        // Numbers start again with each flight.
        if mcu.trips.last().is_some_and(|(n, _)| t.trip < *n) {
            mcu.trips.clear();
        }
        let known = mcu.trips.iter().find(|(n, _)| *n == t.trip).map(|(_, id)| id.clone());
        let labels = mcu.labels.iter().rev().find(|(id, _)| *id == t.upload).map(|(_, l)| l.clone());
        let said = line(&t, labels.as_ref());
        let asset = mcu.asset_id.clone();
        let (new, ended) = match (&known, t.recovery) {
            (None, Recovery::Ended) => (None, None),
            (None, _) => {
                let id = format!("guard-{asset}-{}", Node::now_ms());
                mcu.trips.push((t.trip, id.clone()));
                (Some(id), None)
            }
            (Some(id), Recovery::Ended) => (None, Some(id.clone())),
            (Some(_), _) => (None, None),
        };
        mcu.recovering = (t.recovery != Recovery::Ended).then_some(t);
        let flight = mcu.trips.len();
        // Planned again from where it is, unless it is diverting (to land, an operator's to decide) or flying alone.
        let replan = new.is_some()
            && t.recovery != Recovery::Divert
            && mcu.contingency() == super::wire::Contingency::None;
        let name = st
            .store
            .get(&asset)
            .and_then(|e| e.aliases.map(|a| a.name))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| asset.clone());
        (asset, name, new, ended, said, flight, replan)
    };
    if let Some(id) = ended {
        node.clear_raised_alert(&id).await;
        return;
    }
    let Some(id) = new else { return };
    tracing::warn!(asset, trip = t.trip, monitor = ?t.monitor, recovery = ?t.recovery, "flight controller: {said}");
    let now = crate::tasks::timestamp(Node::now_ms());
    node.raise_alert(Alert {
        alert_id: id,
        level: AlertLevel::Warning as i32,
        subject_id: asset.clone(),
        subject_name: name.clone(),
        rule: said.clone(),
        detail: format!("{name}'s flight controller: {said}"),
        raised_time: Some(now),
        ..Default::default()
    })
    .await;
    if flight >= DISAGREE_AFTER {
        node.raise_alert(Alert {
            alert_id: format!("disagree-{asset}"),
            level: AlertLevel::Caution as i32,
            subject_id: asset.clone(),
            subject_name: name.clone(),
            rule: "Planner and monitor disagree".into(),
            detail: format!("{name}'s flight controller has tripped {flight} times this flight; last: {said}"),
            raised_time: Some(now),
            ..Default::default()
        })
        .await;
    } else if flight == 1 {
        // A new flight: the last one's disagreement is over.
        node.clear_raised_alert(&format!("disagree-{asset}")).await;
    }
    if replan {
        let node = node.clone();
        tokio::spawn(async move {
            if let Err(why) = crate::replan::after_trip(&node, &asset, &said).await {
                tracing::warn!(asset, why, "couldn't re-plan after a trip");
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcu::wire::Vec3;

    fn trip(monitor: Monitor, recovery: Recovery, index: u8, by: f32) -> GuardTrip {
        GuardTrip { trip: 1, monitor, recovery, index, upload: 4, position: Vec3::default(), by }
    }

    #[test]
    fn a_trip_says_what_was_met_and_what_was_done() {
        let labels = Labels {
            fences: vec![("R-12".into(), false), ("Box".into(), true)],
            sites: vec!["GMMX".into(), "Home".into()],
        };
        let l = Some(&labels);
        assert_eq!(line(&trip(Monitor::Fuel, Recovery::Divert, 0, 2.5), l), "Fuel to GMMX below reserve · diverting");
        assert_eq!(line(&trip(Monitor::Fence, Recovery::TurnAway, 0, 60.0), l), "Approaching R-12 · turning away");
        assert_eq!(line(&trip(Monitor::Fence, Recovery::TurnAway, 0, -5.0), l), "Inside R-12 · turning away");
        assert_eq!(line(&trip(Monitor::Fence, Recovery::TurnAway, 1, 20.0), l), "Leaving Box · turning away");
        assert_eq!(line(&trip(Monitor::Terrain, Recovery::Climb, 3, 12.4), l), "12 m below the safe altitude · climbing");
        assert_eq!(line(&trip(Monitor::Terrain, Recovery::Climb, 3, -8.0), l), "Sinking to the safe altitude · climbing");
        assert_eq!(line(&trip(Monitor::Conformance, Recovery::Hold, 2, 212.0), l), "Off route by 212 m · holding");
        assert_eq!(line(&trip(Monitor::Fence, Recovery::Divert, 1, 50.0), l), "At a fence again · diverting to Home");
        assert_eq!(line(&trip(Monitor::Fuel, Recovery::Divert, 2, 1.0), None), "Fuel to a landing site below reserve · diverting");
    }
}
