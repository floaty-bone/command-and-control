//! Sweeps (ROUTE_PLANNING_PLAN step 4.4): the same plan at every point of a grid over one or two numeric settings,
//! keeping the routes no other beats on every count.
//!
//! - **The grid.** Each axis from its `from` to its `to` in `steps` (one value where steps is 1), at most `MAX_AXES`
//!   axes and `MAX_POINTS` points in all.
//! - **Sharing the corridor.** Points whose compile, mesh and flight window would read the same (`Params`, `Spec`,
//!   `window`, `corridor_width`) share one corridor: the group's first point is planned as an order is (`plan_with`,
//!   widening `auto`), and the rest are searched on its corridor, each with its own heuristic. Sweeping the cost
//!   index or a weight builds one corridor; sweeping the floor builds one per value.
//! - **On the cores.** The groups' first plans, then every other point, side by side on a pool of the cores.
//! - **What is kept.** A route is dropped when another is no worse in time, fuel, exposed and visible seconds and
//!   better in one; routes that are the same (`SAME_*`) are kept once, the first in the sweep's order.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use super::options::{describe, Described};
use super::plan::{plan_with, window, Corridor, Request};
use super::Settings;
use crate::compile::Params;
use crate::mesh::{corridor_width, Spec};
use crate::settings::{self as table, Effective, Kind, Value};

/// The most settings swept at once.
pub const MAX_AXES: usize = 2;
/// The most points a sweep plans.
pub const MAX_POINTS: usize = 25;
/// The most a point's search may take, ms, whatever the plan's budget.
pub const POINT_BUDGET_MS: f64 = 30_000.0;
/// Routes within these of each other in every count are the same route.
const SAME_S: f64 = 1.0;
const SAME_FUEL: f64 = 1e-3;
const SAME_EXPOSED_S: f64 = 0.5;

/// One setting swept.
#[derive(Debug, Clone, PartialEq)]
pub struct Axis {
    pub key: String,
    pub from: f64,
    pub to: f64,
    pub steps: usize,
}

/// One point of the sweep: its swept values, and its route or why none.
#[derive(Debug, Clone, PartialEq)]
pub struct Swept {
    pub values: Vec<(&'static str, f64)>,
    pub route: Option<Described>,
    pub why_none: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sweep {
    /// Every point, in the sweep's order (the first axis slowest).
    pub points: Vec<Swept>,
    /// The points whose routes are kept, in the sweep's order.
    pub front: Vec<usize>,
    /// The corridors built.
    pub corridors: usize,
    pub ms: f64,
}

/// An axis's values.
pub fn values(a: &Axis) -> Vec<f64> {
    if a.steps <= 1 {
        return vec![a.from];
    }
    (0..a.steps).map(|i| a.from + (a.to - a.from) * i as f64 / (a.steps - 1) as f64).collect()
}

/// The axes checked: numeric settings of the table, each named once, within its bounds, at most `MAX_AXES` and
/// `MAX_POINTS` points.
pub fn check(axes: &[Axis]) -> Result<Vec<(&'static str, Vec<f64>)>, String> {
    if axes.is_empty() {
        return Err("Nothing to sweep".into());
    }
    if axes.len() > MAX_AXES {
        return Err(format!("At most {MAX_AXES} settings are swept at once"));
    }
    let mut out = Vec::new();
    for a in axes {
        let s = table::find(&a.key).ok_or_else(|| format!("Unknown setting: {}", a.key))?;
        if s.kind != Kind::Number {
            return Err(format!("{} is not a number to sweep", s.key));
        }
        if out.iter().any(|(k, _): &(&str, Vec<f64>)| *k == s.key) {
            return Err(format!("{} is swept twice", s.key));
        }
        if a.steps == 0 {
            return Err(format!("{}: at least one step", s.key));
        }
        for v in [a.from, a.to] {
            if !v.is_finite() || v < s.min || v > s.max {
                return Err(format!("{}: {v} is outside {}–{}", s.key, s.min, s.max));
            }
        }
        out.push((s.key, values(a)));
    }
    let n: usize = out.iter().map(|(_, v)| v.len()).product();
    if n > MAX_POINTS {
        return Err(format!("{n} points: at most {MAX_POINTS}"));
    }
    Ok(out)
}

/// `f(i)` for every `i` in `0..n`, in order, `workers` at a time.
fn pool<T: Send>(n: usize, workers: usize, f: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let slots: Vec<Mutex<Option<T>>> = (0..n).map(|_| Mutex::new(None)).collect();
    std::thread::scope(|sc| {
        for _ in 0..workers.clamp(1, n.max(1)) {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                if i >= n {
                    break;
                }
                let v = f(i);
                *slots[i].lock().expect("a slot") = Some(v);
            });
        }
    });
    slots.into_iter().map(|m| m.into_inner().expect("a slot").expect("worked out")).collect()
}

/// Whether `a` is no worse than `b` on every count; and whether it is the same route.
fn no_worse(a: &Described, b: &Described) -> (bool, bool) {
    let (x, y) = (&a.cost, &b.cost);
    let fuel_tol = SAME_FUEL * y.fuel_used.abs().max(1e-6);
    let counts = [
        (x.time_s, y.time_s, SAME_S),
        (x.fuel_used, y.fuel_used, fuel_tol),
        (x.exposed_s, y.exposed_s, SAME_EXPOSED_S),
        (x.visible_s, y.visible_s, SAME_EXPOSED_S),
    ];
    let le = counts.iter().all(|(p, q, tol)| p <= &(q + tol));
    let same = counts.iter().all(|(p, q, tol)| (p - q).abs() <= *tol);
    (le, same)
}

/// The points kept: those with a route no other beats (no worse on every count and not the same route), the same
/// route kept at its first point.
pub fn front(points: &[Swept]) -> Vec<usize> {
    let found: Vec<(usize, &Described)> = points.iter().enumerate().filter_map(|(i, p)| p.route.as_ref().map(|d| (i, d))).collect();
    found
        .iter()
        .filter(|(i, d)| {
            !found.iter().any(|(j, e)| {
                if j == i {
                    return false;
                }
                let (le, same) = no_worse(e, d);
                if same { j < i } else { le }
            })
        })
        .map(|(i, _)| *i)
        .collect()
}

/// "cost_index 1 · floor 300".
pub fn label(values: &[(&'static str, f64)]) -> String {
    let n = |x: f64| {
        let s = format!("{x:.3}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    values.iter().map(|(k, v)| format!("{k} {}", n(*v))).collect::<Vec<_>>().join(" · ")
}

/// What a point's corridor is built from: points alike in all of it share one.
#[derive(PartialEq)]
struct Shape {
    params: Params,
    spec: Spec,
    window: (i64, i64),
    width: Option<f64>,
    /// The track pass's settings: the corridor may bend along its route.
    track: [Option<Value>; 4],
}

fn shape_of(e: &Effective, r: &Request) -> Shape {
    let w = window(e, r.model, r.depart_ms);
    Shape {
        params: Params::from_settings(e, &super::plan::vehicle(r.model)),
        spec: Spec::from_settings(e, 0.0, crate::geo::Frame::new(r.a, r.b).length),
        window: (w.from_ms, w.to_ms),
        width: corridor_width(e),
        track: ["track", "track_width", "track_spacing", "tube_width"].map(|k| e.get(k).cloned()),
    }
}

/// The plan at every point of the axes, and the routes kept.
pub fn sweep(r: &Request, axes: &[Axis]) -> Result<Sweep, String> {
    let began = Instant::now();
    let axes = check(axes)?;
    // Every point's values, the first axis slowest.
    let mut grid: Vec<Vec<(&'static str, f64)>> = vec![Vec::new()];
    for (k, vs) in &axes {
        grid = grid.iter().flat_map(|g| vs.iter().map(move |v| g.iter().copied().chain([(*k, *v)]).collect())).collect();
    }
    let settings: Vec<Effective> = grid
        .iter()
        .map(|vals| {
            let mut e = r.settings.clone();
            for (k, v) in vals {
                e.insert(k, Value::Num(*v));
            }
            e
        })
        .collect();
    // Points grouped by the corridor they read.
    let shapes: Vec<Shape> = settings.iter().map(|e| shape_of(e, r)).collect();
    let mut group = vec![0usize; grid.len()];
    let mut firsts: Vec<usize> = Vec::new();
    for i in 0..grid.len() {
        match firsts.iter().position(|&f| shapes[f] == shapes[i]) {
            Some(g) => group[i] = g,
            None => {
                group[i] = firsts.len();
                firsts.push(i);
            }
        }
    }
    let point_settings = |i: usize| {
        let s = Settings::from_settings(&settings[i], r.model);
        Settings { budget_ms: s.budget_ms.min(POINT_BUDGET_MS), ..s }
    };
    let request = |i: usize| Request { settings: &settings[i], ..*r };
    let say = |i: usize, d: Described| -> Described {
        let mut d = d;
        d.label = label(&grid[i]);
        d.settings = grid[i].clone();
        d
    };
    let cores = crate::par::threads();
    // Each group's first point, planned as an order is: its corridor kept for the rest. A corridor builds on every
    // core itself, so a few at a time.
    let built: Vec<(Swept, Option<Corridor>)> = pool(firsts.len(), cores.div_ceil(4).max(1), |g| {
        let i = firsts[g];
        let ri = request(i);
        let (plan, k) = plan_with(&ri, &point_settings(i));
        let mut p = Swept { values: grid[i].clone(), route: None, why_none: None };
        match (&k, plan.outcome()) {
            (Some(k), Some(o)) => match &o.found {
                Some(f) => p.route = Some(say(i, describe(f, k, &ri, ""))),
                None => p.why_none = Some(o.why_none.clone().unwrap_or_else(|| "No route".into())),
            },
            _ => p.why_none = Some(plan.refused.clone().unwrap_or_else(|| "No corridor".into())),
        }
        (p, k)
    });
    let rest: Vec<usize> = (0..grid.len()).filter(|i| !firsts.contains(i)).collect();
    let searched: Vec<Swept> = pool(rest.len(), cores, |j| {
        let i = rest[j];
        let mut p = Swept { values: grid[i].clone(), route: None, why_none: None };
        let (first, k) = &built[group[i]];
        let Some(k) = k else {
            p.why_none = first.why_none.clone();
            return p;
        };
        let ri = request(i);
        let (_, _, o) = k.search(&ri, &point_settings(i));
        match &o.found {
            Some(f) => p.route = Some(say(i, describe(f, k, &ri, ""))),
            None => p.why_none = Some(o.why_none.clone().unwrap_or_else(|| "No route".into())),
        }
        p
    });
    let corridors = built.iter().filter(|(_, k)| k.is_some()).count();
    let mut points: Vec<Option<Swept>> = vec![None; grid.len()];
    for (g, (p, _)) in built.into_iter().enumerate() {
        points[firsts[g]] = Some(p);
    }
    for (j, p) in searched.into_iter().enumerate() {
        points[rest[j]] = Some(p);
    }
    let points: Vec<Swept> = points.into_iter().map(|p| p.expect("every point")).collect();
    Ok(Sweep { front: front(&points), points, corridors, ms: began.elapsed().as_secs_f64() * 1000.0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile::Inputs;
    use crate::geo::{destination, LatLon};
    use crate::perf::tables::Tables;
    use crate::perf::Model;
    use crate::reach::Calm;
    use crate::settings::{resolve, Changes, TABLE};

    const T0: i64 = 1_800_000_000_000;

    fn jet() -> (Model, Tables) {
        let m = Model::builtin("delta-vtol").expect("the delta wing");
        let t = Tables::build(&m);
        (m, t)
    }

    fn changes(nums: &[(&str, f64)], choices: &[(&str, &str)]) -> Changes {
        Changes {
            settings: nums.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
            choices: choices.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        }
    }

    fn request<'a>(m: &'a Model, t: &'a Tables, km: f64, e: &'a Effective) -> Request<'a> {
        let a = LatLon::new(31.0, -8.0);
        let b = destination(a, 90.0, km * 1000.0);
        Request { a, b, alt_m: 3000.0, depart_ms: T0, start: m.at_share(0.9, 0), model: m, tables: t, winds: &Calm, inputs: Inputs::default(), settings: e }
    }

    #[test]
    fn sweeping_the_cost_index_gives_a_monotone_time_fuel_frontier_on_one_corridor() {
        let (m, t) = jet();
        // The search's own frontier: the MINCO refinement moves each point by its own fraction of a percent.
        let e = resolve(0, &[&changes(&[], &[("bands", "3000"), ("refine", "off")])]);
        let r = request(&m, &t, 150.0, &e);
        let s = sweep(&r, &[Axis { key: "cost_index".into(), from: 0.0, to: 5.0, steps: 6 }]).expect("a sweep");
        assert_eq!(s.points.len(), 6);
        assert_eq!(s.corridors, 1, "the cost index reads the same corridor");
        let found: Vec<&Described> = s.points.iter().map(|p| p.route.as_ref().expect("a route at every point")).collect();
        // Up the cost index: never slower, never cheaper in fuel.
        for w in found.windows(2) {
            assert!(w[1].cost.time_s <= w[0].cost.time_s + SAME_S, "{} then {} s", w[0].cost.time_s, w[1].cost.time_s);
            assert!(w[1].cost.fuel_used >= w[0].cost.fuel_used - 1e-6, "{} then {} kg", w[0].cost.fuel_used, w[1].cost.fuel_used);
        }
        // The front: more than one route, faster for more fuel all along.
        assert!(s.front.len() >= 3, "front {:?}", s.front);
        let mut f: Vec<&Described> = s.front.iter().map(|&i| s.points[i].route.as_ref().unwrap()).collect();
        f.sort_by(|a, b| a.cost.time_s.total_cmp(&b.cost.time_s));
        assert!(f.windows(2).all(|w| w[1].cost.fuel_used < w[0].cost.fuel_used), "{:?}", f.iter().map(|d| (d.cost.time_s, d.cost.fuel_used)).collect::<Vec<_>>());
        // Each says what it was swept at.
        assert!(found[1].label == "cost_index 1" && found[1].settings == vec![("cost_index", 1.0)], "{}", found[1].label);
    }

    #[test]
    fn a_swept_floor_builds_a_corridor_for_each_value() {
        let (m, t) = jet();
        let e = resolve(0, &[]);
        let r = request(&m, &t, 60.0, &e);
        let s = sweep(
            &r,
            &[
                Axis { key: "floor".into(), from: 300.0, to: 600.0, steps: 2 },
                Axis { key: "cost_index".into(), from: 0.0, to: 2.0, steps: 3 },
            ],
        )
        .expect("a sweep");
        assert_eq!(s.points.len(), 6);
        assert_eq!(s.corridors, 2);
        assert_eq!(s.points[4].values, vec![("floor", 600.0), ("cost_index", 1.0)]);
        assert!(s.points.iter().all(|p| p.route.is_some()));
    }

    #[test]
    fn a_sweep_is_held_to_numbers_two_axes_and_25_points() {
        let ax = |k: &str, steps| Axis { key: k.into(), from: 0.0, to: 1.0, steps };
        assert!(check(&[ax("cost_index", 5), ax("turn_cost", 5)]).is_ok());
        assert!(check(&[ax("cost_index", 6), ax("turn_cost", 5)]).is_err());
        assert!(check(&[ax("cost_index", 2), ax("turn_cost", 2), ax("level_change_cost", 2)]).is_err());
        assert!(check(&[ax("exposure_mode", 2)]).is_err());
        assert!(check(&[ax("cost_index", 2), ax("cost_index", 2)]).is_err());
        assert!(check(&[Axis { key: "cost_index".into(), from: -1.0, to: 1.0, steps: 2 }]).is_err());
    }

    #[test]
    fn only_the_settings_the_corridor_reads_split_a_sweep_into_corridors() {
        let (m, t) = jet();
        let base = resolve(0, &[]);
        let r = request(&m, &t, 60.0, &base);
        let b = shape_of(&base, &r);
        let corridor_keys = [
            "floor", "ceiling", "terrain_clearance", "terrain_clearance_radius", "wind_limit", "gust_limit", "convective_standoff",
            "convective_soft_band", "zone_buffer", "zone_soft_band", "zone_soft_cost", "threat_buffer", "detection_ratio",
            "max_flight_time", "lateral_spacing", "fine_spacing", "fine_radius", "band_step", "cruise_step", "fine_level_radius", "open_spacing",
            "corridor_width",
            "track_width", "track_spacing", "tube_width",
            "hazard_cost.icing", "hazard_cost.turbulence", "hazard_cost.convection", "hazard_cost.precipitation", "hazard_cost.gust",
        ];
        for s in TABLE.iter().filter(|s| s.kind == Kind::Number) {
            let mut e = base.clone();
            let v = match e.get(s.key) {
                Some(Value::Num(n)) if *n < s.max => n + (s.max - n) / 2.0,
                _ => (s.min + s.max) / 2.0,
            };
            e.insert(s.key, Value::Num(v));
            if shape_of(&e, &r) != b {
                assert!(corridor_keys.contains(&s.key), "{} changes the corridor", s.key);
            }
        }
        // The cost index and the weights don't.
        for k in ["cost_index", "level_change_cost", "turn_cost", "exposure_cost", "reserve_at_b"] {
            let mut e = base.clone();
            e.insert(table::find(k).unwrap().key, Value::Num(1.5));
            assert!(shape_of(&e, &r) == b, "{k}");
        }
    }

    #[test]
    fn a_binding_reserve_is_reported_when_the_route_is_at_it() {
        let (m, t) = jet();
        // Fuel limits are off for development: on here, as the reserve needs them.
        let at = |reserve: f64| {
            let e = resolve(0, &[&changes(&[("reserve_at_b", reserve)], &[("bands", "3000"), ("fuel_limits", "on")])]);
            let o = super::super::options(&request(&m, &t, 150.0, &e));
            o.route.expect("a route")
        };
        let far = at(5.0);
        let left = far.cost.reserve_at_b;
        assert!(left > 20.0, "{left}% left");
        assert!(!far.binding.iter().any(|b| b.setting == "reserve_at_b"), "{:?}", far.binding);
        // Set half a point or so under what the route keeps: it binds, with that margin, at B.
        let set = (left - 0.5).floor();
        let d = at(set);
        let b = d.binding.iter().find(|b| b.setting == "reserve_at_b").unwrap_or_else(|| panic!("binding {:?}", d.binding));
        assert_eq!(b.value, set);
        assert!((b.margin - (d.cost.reserve_at_b - set)).abs() < 1e-9 && b.margin >= 0.0 && b.margin <= 0.1 * set, "{b:?}");
        assert_eq!(b.at, "at B");
        // Banded at 3,000 m under the jet's 6,000 m ceiling: the ceiling doesn't bind.
        assert!(!d.binding.iter().any(|b| b.setting == "ceiling"), "{:?}", d.binding);
    }
}
