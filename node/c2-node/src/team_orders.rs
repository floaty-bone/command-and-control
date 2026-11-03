//! Orders to a team (MISSIONS_PLAN step 4, moved into the node by AGENT_PLAN step 1). An order to a
//! team becomes one ordinary order per member, each carrying the team order's id, so every node reads
//! the same team order from its shares. The work is split, not copied: a search gives each member its
//! own strip of the zone, an orbit spaces them round one ring, a move-to keeps them apart.

use std::f64::consts::PI;

use crate::capable::{self, Target};
use crate::pb::{Entity, LatLon, LeftOut, TaskSpec, TaskType, task_spec};

/// How far apart members end up at a move-to's point: clear of each other's arrival circle.
const SPREAD_M: f64 = 300.0;

/// An orbit's width for an asset that doesn't say.
const ORBIT_RADIUS_M: f64 = 800.0;

const M_PER_DEG: f64 = 111_320.0;

/// The type of order a spec is.
pub fn type_of(spec: &TaskSpec) -> TaskType {
    match spec.spec {
        Some(task_spec::Spec::MoveTo(_)) => TaskType::MoveTo,
        Some(task_spec::Spec::Hold(_)) => TaskType::Hold,
        Some(task_spec::Spec::Orbit(_)) => TaskType::Orbit,
        Some(task_spec::Spec::Investigate(_)) => TaskType::Investigate,
        Some(task_spec::Spec::Engage(_)) => TaskType::Engage,
        Some(task_spec::Spec::Search(_)) => TaskType::Search,
        Some(task_spec::Spec::ReturnToBase(_)) => TaskType::ReturnToBase,
        Some(task_spec::Spec::Job(_)) => TaskType::Job,
        None => TaskType::Unspecified,
    }
}

/// The track or zone an order names, if any.
pub fn target_id(spec: &TaskSpec) -> Option<&str> {
    match spec.spec.as_ref()? {
        task_spec::Spec::Investigate(i) => Some(&i.track_id),
        task_spec::Spec::Engage(e) => Some(&e.track_id),
        task_spec::Spec::Search(s) => Some(&s.zone_id),
        _ => None,
    }
}

/// The point an order names, if any.
pub fn point_of(spec: &TaskSpec) -> Option<&LatLon> {
    match spec.spec.as_ref()? {
        task_spec::Spec::MoveTo(m) => m.point.as_ref(),
        task_spec::Spec::Orbit(o) => o.center.as_ref(),
        _ => None,
    }
}

#[derive(Debug)]
pub struct Split {
    /// The members that take it, with their share.
    pub shares: Vec<(String, TaskSpec)>,
    /// The members left out, and why.
    pub left: Vec<LeftOut>,
}

/// Splits `spec` between the team's `members`. `target` is the track or zone it names. Engage is
/// never given to a team: it is confirmed asset by asset.
pub fn split(spec: &TaskSpec, members: &[&Entity], target: Target) -> Result<Split, String> {
    let t = type_of(spec);
    if t == TaskType::Engage {
        return Err("Engage is given asset by asset, not to a team".into());
    }
    let mut left = Vec::new();
    let mut able: Vec<&Entity> = Vec::new();
    for m in members {
        match capable::why_not(m, t, target) {
            Some(why) => left.push(LeftOut {
                asset_id: m.entity_id.clone(),
                why,
            }),
            None => able.push(m),
        }
    }
    let n = able.len();
    let with =
        |e: &Entity, spec: task_spec::Spec| (e.entity_id.clone(), TaskSpec { spec: Some(spec) });
    let shares = match spec.spec.clone() {
        Some(task_spec::Spec::Search(s)) if n > 1 => {
            // South to north: the southernmost member takes the southern strip, so no one crosses the others.
            let lat = |e: &Entity| capable::position(e).map_or(0.0, |p| p.0);
            able.sort_by(|a, b| lat(a).total_cmp(&lat(b)));
            able.iter()
                .enumerate()
                .map(|(lane, e)| {
                    let share = crate::pb::Search {
                        lane: lane as u32,
                        lanes: n as u32,
                        ..s.clone()
                    };
                    with(e, task_spec::Spec::Search(share))
                })
                .collect()
        }
        Some(task_spec::Spec::Orbit(o)) if n > 1 => {
            // One ring wide enough for all, flown at the pace the slowest can keep, a fraction of a lap apart.
            let catalog = |e: &Entity| e.task_catalog.clone().unwrap_or_default();
            let radius_m = able
                .iter()
                .map(|e| match catalog(e).orbit_radius_m {
                    r if r > 0.0 => r,
                    _ => ORBIT_RADIUS_M,
                })
                .fold(o.radius_m, f64::max);
            let slowest = able
                .iter()
                .map(|e| catalog(e).cruise_mps)
                .filter(|&v| v > 0.0)
                .fold(f64::INFINITY, f64::min);
            let lap_s = if slowest.is_finite() {
                (2.0 * PI * radius_m / (slowest * 0.9)).round() as u32
            } else {
                0
            };
            able.iter()
                .enumerate()
                .map(|(i, e)| {
                    let share = crate::pb::Orbit {
                        radius_m,
                        phase_deg: 360.0 * i as f64 / n as f64,
                        lap_s,
                        ..o.clone()
                    };
                    with(e, task_spec::Spec::Orbit(share))
                })
                .collect()
        }
        Some(task_spec::Spec::MoveTo(m)) if n > 1 => {
            // Evenly round the point, so they arrive apart rather than on top of each other.
            let p = m.point.clone().unwrap_or_default();
            let cos = p.lat_deg.to_radians().cos();
            able.iter()
                .enumerate()
                .map(|(i, e)| {
                    let b = 2.0 * PI * i as f64 / n as f64;
                    let point = LatLon {
                        lat_deg: p.lat_deg + SPREAD_M * b.cos() / M_PER_DEG,
                        lon_deg: p.lon_deg + SPREAD_M * b.sin() / (M_PER_DEG * cos),
                    };
                    with(
                        e,
                        task_spec::Spec::MoveTo(crate::pb::MoveTo { point: Some(point) }),
                    )
                })
                .collect()
        }
        _ => able
            .iter()
            .map(|e| (e.entity_id.clone(), spec.clone()))
            .collect(),
    };
    Ok(Split { shares, left })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::{
        Aliases, Environment, Location, MilView, Ontology, Orbit, Position, PowerState, Search,
        TaskCatalog, Template,
    };

    fn member(id: &str, lat: f64, cruise: f64, radius: f64, power: f64) -> Entity {
        Entity {
            entity_id: id.into(),
            ontology: Some(Ontology {
                template: Template::Asset as i32,
                ..Default::default()
            }),
            aliases: Some(Aliases {
                name: id.into(),
                ..Default::default()
            }),
            mil_view: Some(MilView {
                environment: Environment::Air as i32,
                ..Default::default()
            }),
            location: Some(Location {
                position: Some(Position {
                    lat_deg: lat,
                    ..Default::default()
                }),
                ..Default::default()
            }),
            task_catalog: Some(TaskCatalog {
                task_types: [TaskType::Orbit, TaskType::Search, TaskType::MoveTo]
                    .map(|t| t as i32)
                    .into(),
                cruise_mps: cruise,
                orbit_radius_m: radius,
                ..Default::default()
            }),
            power_state: Some(PowerState {
                percent_remaining: power,
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn spec(s: task_spec::Spec) -> TaskSpec {
        TaskSpec { spec: Some(s) }
    }

    #[test]
    fn a_search_is_split_into_strips_south_to_north() {
        let (north, south) = (
            member("n", 31.06, 20.0, 0.0, 90.0),
            member("s", 31.04, 20.0, 0.0, 90.0),
        );
        let s = spec(task_spec::Spec::Search(Search {
            zone_id: "ao".into(),
            ..Default::default()
        }));
        let split = split(&s, &[&north, &south], Target::None).unwrap();
        let lanes: Vec<(String, u32, u32)> = split
            .shares
            .iter()
            .map(|(id, s)| match &s.spec {
                Some(task_spec::Spec::Search(x)) => (id.clone(), x.lane, x.lanes),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(lanes, [("s".into(), 0, 2), ("n".into(), 1, 2)]);
    }

    #[test]
    fn an_orbit_is_one_ring_at_the_slowest_pace_spaced_round_it() {
        let (a, b) = (
            member("a", 0.0, 30.0, 600.0, 90.0),
            member("b", 0.0, 15.0, 1000.0, 90.0),
        );
        let o = spec(task_spec::Spec::Orbit(Orbit {
            radius_m: 800.0,
            ..Default::default()
        }));
        let split = split(&o, &[&a, &b], Target::None).unwrap();
        let rings: Vec<Orbit> = split
            .shares
            .into_iter()
            .map(|(_, s)| match s.spec {
                Some(task_spec::Spec::Orbit(x)) => x,
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(rings[0].radius_m, 1000.0);
        assert_eq!((rings[0].phase_deg, rings[1].phase_deg), (0.0, 180.0));
        assert_eq!(rings[0].lap_s, (2.0 * PI * 1000.0 / 13.5).round() as u32);
        assert_eq!(rings[0].lap_s, rings[1].lap_s);
    }

    #[test]
    fn members_that_cant_are_left_out_with_why_and_engage_is_refused() {
        let (ok, low) = (
            member("ok", 0.0, 20.0, 0.0, 90.0),
            member("low", 0.0, 20.0, 0.0, 10.0),
        );
        let m = spec(task_spec::Spec::MoveTo(crate::pb::MoveTo {
            point: Some(LatLon::default()),
        }));
        let split = split(&m, &[&ok, &low], Target::None).unwrap();
        assert_eq!(split.shares.len(), 1);
        assert_eq!(split.left[0].asset_id, "low");
        assert_eq!(split.left[0].why, "Battery 10%: returning to base only");
        // One member left: the point itself, not spread.
        assert_eq!(split.shares[0].1, m);

        let e = spec(task_spec::Spec::Engage(Default::default()));
        assert!(super::split(&e, &[&ok], Target::None).is_err());
    }
}
