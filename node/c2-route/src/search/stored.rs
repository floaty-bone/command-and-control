//! Stored routes (ROUTE_PLANNING_PLAN step 4.3c): the ways out from an order's B, planned after its route with the
//! same settings and stored on the order. **Back** goes home; **Lost link** to the best divert by merit (the node
//! works that out from its divert table at B, and leaves it out when it is home). Each is one search, no options,
//! from B at the height, time and fuel the route arrives with.

use super::options::{describe, Described};
use super::plan::{plan_with, Request};
use super::Settings;
use crate::perf::{Model, State};

/// Back: B to home.
pub const BACK: &str = "back";
/// Lost link: B to the best divert by merit.
pub const LOST_LINK: &str = "lost_link";

/// The state with `left` of fuel (kg) or charge (Wh), carrying `stores`: what a route leaves at its end. A battery's
/// charge isn't linear in its state of charge, so the share is found by bisection.
pub fn state_with(m: &Model, left: f64, stores: u32) -> State {
    let full = m.left(&m.full(stores));
    if full <= 0.0 || left >= full {
        return m.full(stores);
    }
    if left <= 0.0 {
        return m.at_share(0.0, stores);
    }
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..40 {
        let mid = 0.5 * (lo + hi);
        if m.left(&m.at_share(mid, stores)) < left {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    m.at_share(0.5 * (lo + hi), stores)
}

/// One stored route from the request's A (the order's B) to its B, with its settings, searched within `budget_ms`:
/// described under `label`, or why none was found.
pub fn route(r: &Request, label: &str, budget_ms: f64) -> Result<Described, String> {
    let s = Settings { budget_ms, ..Settings::from_settings(r.settings, r.model) };
    let (plan, k) = plan_with(r, &s);
    let Some(k) = k else {
        return Err(plan.refused.unwrap_or_else(|| "No corridor".into()));
    };
    let Some(o) = plan.outcome() else { return Err("No route".into()) };
    match &o.found {
        Some(f) => Ok(describe(f, &k, r, label)),
        None => Err(o.why_none.clone().unwrap_or_else(|| "No route".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compile::{Inputs, Outline, Zone, ZoneKind};
    use crate::geo::{destination, distance_m, LatLon};
    use crate::perf::tables::Tables;
    use crate::reach::Calm;
    use crate::search::options;
    use crate::settings::{resolve, Changes};

    const T0: i64 = 1_800_000_000_000;
    const KM: f64 = 1000.0;

    fn keep_out(c: LatLon, r: f64) -> Zone {
        Zone {
            id: "z".into(),
            name: "R-1".into(),
            kind: ZoneKind::KeepOut,
            outline: Outline::Circle { c, r },
            floor: None,
            ceiling: None,
            windows: Vec::new(),
            hostile: false,
        }
    }

    #[test]
    fn the_state_at_b_holds_what_the_route_leaves() {
        for v in ["delta-vtol", "helicopter", "quadcopter"] {
            let m = Model::builtin(v).unwrap();
            let full = m.left(&m.full(0));
            for share in [0.0, 0.1, 0.37, 0.8, 1.0] {
                let s = state_with(&m, full * share, 0);
                assert!((m.left(&s) - full * share).abs() < 1e-6 * full.max(1.0), "{v} {share}: {} of {full}", m.left(&s));
            }
        }
    }

    #[test]
    fn back_is_planned_from_where_and_when_the_route_arrives_round_what_is_in_the_way() {
        let m = Model::builtin("delta-vtol").unwrap();
        let t = Tables::build(&m);
        let home = LatLon::new(31.0, -7.0);
        let b = destination(home, 90.0, 40.0 * KM);
        // Between B and home, off the way out: the order's route goes from home to B north of it.
        let mid = destination(home, 90.0, 20.0 * KM);
        let zones = [keep_out(mid, 4.0 * KM)];
        let e = resolve(0, &[&Changes::default()]);
        let a = destination(home, 0.0, 20.0 * KM);
        let out = Request {
            a,
            b,
            alt_m: 1500.0,
            depart_ms: T0,
            start: m.at_share(1.0, 0),
            model: &m,
            tables: &t,
            winds: &Calm,
            inputs: Inputs { zones: &zones, ..Default::default() },
            settings: &e,
        };
        let planned = options(&out).route.expect("the order's route");
        let end = planned.points.last().unwrap();
        let back = Request { a: b, b: home, alt_m: end.alt_m, depart_ms: end.t_ms, start: state_with(&m, end.left, 0), ..out };
        let d = route_or_panic(&back);
        assert_eq!(d.label, "Back");
        let (first, last) = (&d.points[0], d.points.last().unwrap());
        assert!(distance_m(first.at, b) < 1.0 && distance_m(last.at, home) < 1.0);
        // It leaves when and with what the route arrives.
        assert_eq!(first.t_ms, end.t_ms);
        assert!((first.left - end.left).abs() < 1e-6 && last.left < end.left);
        assert!(d.points.iter().all(|p| distance_m(p.at, mid) > 4.0 * KM - 1.0));
        assert!(d.points.iter().any(|p| p.why.contains("Round")), "{:?}", d.points.iter().map(|p| &p.why).collect::<Vec<_>>());

        // Home inside a keep-out: no way back, said by what closes it.
        let shut = [keep_out(home, 3.0 * KM)];
        let closed = Request { inputs: Inputs { zones: &shut, ..Default::default() }, ..back };
        let why = route(&closed, "Back", 20_000.0).unwrap_err();
        assert!(why.contains("R-1"), "{why}");
    }

    fn route_or_panic(r: &Request) -> Described {
        route(r, "Back", 20_000.0).unwrap_or_else(|e| panic!("{e}"))
    }
}
