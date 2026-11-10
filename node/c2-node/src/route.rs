//! An order's plan and route on the wire (ROUTE_PLANNING_PLAN step 1.2): the protobuf side of `c2-route`'s settings.
//! The node checks every order's plan against the table, holds the agent to its authority and picks Auto's preset.
//! The route itself is planned by `plans` (step 4.2); the direct line at the asset's own altitude and cruise speed is
//! what an order keeps where its node can't plan one.

use std::collections::HashMap;

use c2_route::settings::{self as table, Bounds, Changes, Effective, Kind, PRESETS};

use crate::pb::{
    AgentBounds, GeoShape, LatLon, PlanRequest, Point4, Position, Route, RoutePoint,
    RoutePresetInfo, RouteSetting, RouteSettings,
};
use crate::presets::Presets;

pub fn changes(settings: &HashMap<String, f64>, choices: &HashMap<String, String>) -> Changes {
    Changes {
        settings: settings.iter().map(|(k, v)| (k.clone(), *v)).collect(),
        choices: choices.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
    }
}

/// Whether the settings and choices name only what the table has, within bounds.
pub fn check_changes(
    settings: &HashMap<String, f64>,
    choices: &HashMap<String, String>,
) -> Result<(), String> {
    table::check(&changes(settings, choices))
}

fn bounds(b: &[AgentBounds]) -> Vec<Bounds> {
    b.iter()
        .map(|b| Bounds {
            setting: b.setting.clone(),
            min: b.min,
            max: b.max,
        })
        .collect()
}

/// An order's plan as the node keeps it: Auto when it names none, as from an older client.
pub fn normalise(plan: Option<PlanRequest>) -> PlanRequest {
    let mut p = plan.unwrap_or_default();
    let named = p.preset.trim().to_lowercase();
    p.preset = if named.is_empty() {
        table::AUTO.to_string()
    } else if named == table::AUTO || table::preset_index(&named).is_some() {
        named
    } else {
        // A saved preset's id is kept as given.
        p.preset.trim().to_string()
    };
    p
}

/// Why a plan can't be flown, if it can't: an unknown preset or setting, a value outside its bounds, bounds the wrong
/// way round.
pub fn invalid(plan: &PlanRequest, presets: &Presets) -> Option<String> {
    if plan.preset != table::AUTO
        && table::preset_index(&plan.preset).is_none()
        && presets.live(&plan.preset).is_none()
    {
        return Some(format!("Unknown preset: {}", plan.preset));
    }
    check_changes(&plan.settings, &plan.choices)
        .and_then(|()| table::check_bounds(&bounds(&plan.bounds)))
        .err()
}

/// The built-in preset a plan stands on: its own, a saved preset's base, or for Auto the one `auto` picked.
pub(crate) fn base_index(plan: &PlanRequest, presets: &Presets, auto: usize) -> usize {
    if plan.preset == table::AUTO {
        return auto;
    }
    table::preset_index(&plan.preset)
        .or_else(|| {
            presets
                .live(&plan.preset)
                .and_then(|p| table::preset_index(&p.base))
        })
        .unwrap_or(auto)
}

/// Every setting's value for a plan: its preset's (a saved one over its base), then the order's changes.
pub fn effective(plan: &PlanRequest, presets: &Presets, auto: usize) -> Effective {
    let saved = presets
        .live(&plan.preset)
        .map(|p| changes(&p.settings, &p.choices))
        .unwrap_or_default();
    let own = changes(&plan.settings, &plan.choices);
    table::resolve(base_index(plan, presets, auto), &[&saved, &own])
}

/// Whether the node's agent may give an order planned for `proposed`, answering to `base`: a job's plan, or with no
/// job the preset it picked as it stands. An agent can't give itself bounds.
pub fn agent_may(
    base: Option<&PlanRequest>,
    proposed: &PlanRequest,
    presets: &Presets,
    auto: usize,
) -> Result<(), String> {
    if !proposed.bounds.is_empty() {
        return Err("Only a person sets an agent's bounds".into());
    }
    let own = PlanRequest {
        preset: proposed.preset.clone(),
        ..Default::default()
    };
    let base = base.unwrap_or(&own);
    table::agent_may(
        &effective(base, presets, auto),
        &bounds(&base.bounds),
        &effective(proposed, presets, auto),
    )
}

/// Something in the way of a direct line that makes Auto pick Contested (choice 1): a threat's ring, or a keep-out
/// marked hostile.
pub enum Danger<'a> {
    Ring { lat: f64, lon: f64, range_m: f64 },
    Hostile(&'a GeoShape),
}

/// Contested when a threat's ring plus the order's threat buffer, or a hostile keep-out, lies on the direct line;
/// Range otherwise.
pub fn auto_preset<'a>(
    from: (f64, f64),
    to: (f64, f64),
    plan: &PlanRequest,
    dangers: impl IntoIterator<Item = Danger<'a>>,
) -> usize {
    let range = table::preset_index("range").expect("range");
    let contested = table::preset_index("contested").expect("contested");
    let buffer = plan
        .settings
        .get("threat_buffer")
        .copied()
        .unwrap_or(2000.0);
    // Sampled every ~200 m along the geodesic, at most 2,000 samples.
    use c2_route::geo::{destination, leg, LatLon as Ll};
    let start = Ll::new(from.0, from.1);
    let (length, course) = leg(start, Ll::new(to.0, to.1));
    let n = ((length / 200.0).ceil() as usize).clamp(1, 2000);
    let along = |i: usize| {
        let p = destination(start, course, length * i as f64 / n as f64);
        (p.lat, p.lon)
    };
    for d in dangers {
        let hit = match d {
            Danger::Ring { lat, lon, range_m } => (0..=n).any(|i| {
                let (a, b) = along(i);
                crate::capable::distance_m(a, b, lat, lon) <= range_m + buffer
            }),
            Danger::Hostile(shape) => (0..=n).any(|i| {
                let (a, b) = along(i);
                crate::rules::contains(shape, a, b)
            }),
        };
        if hit {
            return contested;
        }
    }
    range
}

/// What an order's route is planned from (`State::route_basis`).
pub struct Basis {
    pub from: Position,
    pub to: LatLon,
    /// The built-in preset its plan stands on.
    pub base: usize,
    pub used: Effective,
    pub start_ms: i64,
    pub cruise_mps: f64,
}

/// How fast the direct line is taken to climb over the terrain, m/s: a cautious figure, for its times only.
const DIRECT_CLIMB_MPS: f64 = 5.0;

/// The direct line from where the asset is to `to`, at its own altitude and cruise speed: the route where its node
/// can't plan one. With `floor` (the highest terrain floor along the line, `compile::terrain::line_floor`) above
/// that altitude, it climbs over the floor where it is before it sets off, so it never goes through the ground.
pub fn direct(
    preset: usize,
    from: &Position,
    to: &LatLon,
    cruise_mps: f64,
    used: &Effective,
    now_ms: i64,
    floor: Option<f64>,
) -> Route {
    // Route points are above sea level (`Point4`); the position is HAE.
    let here = crate::heights::msl(from);
    let alt = floor.map_or(here, |f| here.max(f));
    let climbed = now_ms + ((alt - here) / DIRECT_CLIMB_MPS * 1000.0) as i64;
    let length = crate::capable::distance_m(from.lat_deg, from.lon_deg, to.lat_deg, to.lon_deg);
    let arrive = match cruise_mps > 0.0 {
        true => climbed + (length / cruise_mps * 1000.0) as i64,
        false => 0,
    };
    let point = |lat_deg: f64, lon_deg: f64, alt_m: f64, time_ms: i64, why: &str| RoutePoint {
        at: Some(Point4 {
            lat_deg,
            lon_deg,
            alt_m,
            time_ms,
        }),
        airspeed_mps: cruise_mps,
        why: why.to_string(),
        ..Default::default()
    };
    let mut points = vec![point(from.lat_deg, from.lon_deg, here, now_ms, "From here")];
    if alt > here {
        points.push(point(from.lat_deg, from.lon_deg, alt, climbed, "Climbs over the terrain on the direct line"));
    }
    points.push(point(to.lat_deg, to.lon_deg, alt, arrive, "Direct, at its altitude and cruise"));
    Route {
        preset: PRESETS[preset].id.to_string(),
        points,
        model_source: "Not planned: the direct line at cruise".into(),
        planned_at: Some(crate::tasks::timestamp(now_ms)),
        settings_used: table::numbers(used).into_iter().collect(),
        ..Default::default()
    }
}

/// The settings table and the built-in presets, as the `RouteSettingsQuery` answers.
pub fn settings() -> RouteSettings {
    RouteSettings {
        settings: table::TABLE
            .iter()
            .map(|s| {
                let mut number_defaults = HashMap::new();
                let mut choice_defaults = HashMap::new();
                for (p, d) in PRESETS.iter().zip(s.defaults) {
                    match d {
                        table::Def::Num(n) => {
                            number_defaults.insert(p.id.to_string(), n);
                        }
                        table::Def::Text(t) => {
                            choice_defaults.insert(p.id.to_string(), t.to_string());
                        }
                        table::Def::None => {}
                    }
                }
                RouteSetting {
                    key: s.key.into(),
                    group: s.group.id().into(),
                    unit: s.unit.into(),
                    kind: s.kind.id().into(),
                    min: s.min,
                    max: s.max,
                    options: match s.kind {
                        Kind::Choice(o) => o.iter().map(|x| x.to_string()).collect(),
                        _ => Vec::new(),
                    },
                    none: s.none.into(),
                    tighter: s.tighter.id().into(),
                    agent: s.agent.id().into(),
                    meaning: s.meaning.into(),
                    number_defaults,
                    choice_defaults,
                }
            })
            .collect(),
        presets: PRESETS
            .iter()
            .map(|p| RoutePresetInfo {
                id: p.id.into(),
                name: p.name.into(),
                meaning: p.meaning.into(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::{RoutePreset, geo_shape};

    fn plan(preset: &str, settings: &[(&str, f64)]) -> PlanRequest {
        PlanRequest {
            preset: preset.into(),
            settings: settings.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn an_order_without_a_plan_is_auto() {
        assert_eq!(normalise(None).preset, "auto");
        assert_eq!(normalise(Some(plan(" Contested ", &[]))).preset, "contested");
        assert_eq!(normalise(Some(plan("preset-7", &[]))).preset, "preset-7");
    }

    #[test]
    fn a_plan_names_what_exists() {
        let presets = Presets::default();
        assert_eq!(invalid(&plan("auto", &[("floor", 100.0)]), &presets), None);
        assert_eq!(
            invalid(&plan("preset-7", &[]), &presets),
            Some("Unknown preset: preset-7".into())
        );
        assert_eq!(
            invalid(&plan("range", &[("flor", 100.0)]), &presets),
            Some("Unknown setting: flor".into())
        );
        assert!(invalid(&plan("range", &[("cost_index", 9.0)]), &presets).is_some());
    }

    #[test]
    fn a_saved_preset_stands_on_its_base() {
        let mut presets = Presets::default();
        let e = crate::pb::Entity {
            entity_id: "preset-1".into(),
            route_preset: Some(RoutePreset {
                name: "Night low".into(),
                base: "contested".into(),
                settings: [("floor".to_string(), 45.0)].into(),
                choices: Default::default(),
            }),
            ..Default::default()
        };
        presets.merge(crate::presets::edit(None, &e, "ops-1/a", Default::default()));
        let p = plan("preset-1", &[("cost_index", 1.0)]);
        assert_eq!(invalid(&p, &presets), None);
        let e = effective(&p, &presets, 0);
        assert_eq!(e["floor"], table::Value::Num(45.0));
        assert_eq!(e["cost_index"], table::Value::Num(1.0));
        assert_eq!(e["threat_buffer"], table::Value::Num(1000.0));
    }

    #[test]
    fn the_agent_answers_to_its_job() {
        let presets = Presets::default();
        // With no job, any preset as it stands, and only tighter limits over it.
        assert!(agent_may(None, &plan("contested", &[]), &presets, 0).is_ok());
        assert!(agent_may(None, &plan("range", &[("floor", 100.0)]), &presets, 0).is_err());
        // A job's plan is what it answers to, with the bounds the operator gave.
        let job = PlanRequest {
            bounds: vec![AgentBounds {
                setting: "floor".into(),
                min: 100.0,
                max: 300.0,
            }],
            ..plan("range", &[])
        };
        assert!(agent_may(Some(&job), &plan("range", &[("floor", 150.0)]), &presets, 0).is_ok());
        assert!(agent_may(Some(&job), &plan("range", &[("floor", 60.0)]), &presets, 0).is_err());
        // Picking Contested under a Range job loosens its floor.
        assert!(agent_may(Some(&job), &plan("contested", &[]), &presets, 0).is_err());
        // It can't give itself bounds.
        let own = PlanRequest {
            bounds: job.bounds.clone(),
            ..plan("range", &[])
        };
        assert!(agent_may(None, &own, &presets, 0).is_err());
    }

    #[test]
    fn auto_is_contested_past_a_threat_or_a_hostile_zone() {
        let p = plan("auto", &[]);
        let from = (31.0, -8.0);
        let to = (31.0, -7.8);
        let contested = table::preset_index("contested").unwrap();
        let range = table::preset_index("range").unwrap();
        assert_eq!(auto_preset(from, to, &p, []), range);
        // 3 km north of the line with a 2 km ring: inside the 2 km buffer.
        let near = Danger::Ring {
            lat: 31.027,
            lon: -7.9,
            range_m: 2000.0,
        };
        assert_eq!(auto_preset(from, to, &p, [near]), contested);
        let far = Danger::Ring {
            lat: 31.1,
            lon: -7.9,
            range_m: 2000.0,
        };
        assert_eq!(auto_preset(from, to, &p, [far]), range);
        let zone = GeoShape {
            shape: Some(geo_shape::Shape::Circle(crate::pb::Circle {
                center: Some(LatLon {
                    lat_deg: 31.0,
                    lon_deg: -7.9,
                }),
                radius_m: 500.0,
            })),
        };
        assert_eq!(auto_preset(from, to, &p, [Danger::Hostile(&zone)]), contested);
    }

    #[test]
    fn the_direct_line_keeps_its_altitude_and_cruise() {
        // 4,200 m above sea level, published as HAE (the sea is about 50 m over the ellipsoid here); the route's
        // points are above sea level.
        let from = Position {
            lat_deg: 31.0,
            lon_deg: -8.0,
            alt_hae_m: crate::heights::hae(31.0, -8.0, 4200.0),
        };
        assert!(from.alt_hae_m > 4240.0, "{}", from.alt_hae_m);
        let to = LatLon {
            lat_deg: 31.0,
            lon_deg: -7.9,
        };
        let r = direct(0, &from, &to, 50.0, &table::resolve(0, &[]), 1_000_000, Some(3000.0));
        assert_eq!(r.preset, "range");
        assert_eq!(r.points.len(), 2);
        let b = r.points[1].at.as_ref().unwrap();
        assert!((b.alt_m - 4200.0).abs() < 1e-6, "{}", b.alt_m);
        assert!((r.points[0].at.as_ref().unwrap().alt_m - 4200.0).abs() < 1e-6);
        assert_eq!(r.points[1].airspeed_mps, 50.0);
        // ~9.5 km at 50 m/s: about 190 s.
        assert!((b.time_ms - 1_000_000 - 190_000).abs() < 5_000, "{}", b.time_ms);
        assert_eq!(r.settings_used["floor"], 300.0);
        // A floor over its altitude: it climbs where it is, then holds the floor; 800 m at 5 m/s is 160 s.
        let r = direct(0, &from, &to, 50.0, &table::resolve(0, &[]), 1_000_000, Some(5000.0));
        let alts: Vec<f64> = r.points.iter().map(|p| p.at.as_ref().unwrap().alt_m.round()).collect();
        assert_eq!(alts, [4200.0, 5000.0, 5000.0]);
        assert_eq!(r.points[1].at.as_ref().unwrap().time_ms, 1_160_000);
    }
}
