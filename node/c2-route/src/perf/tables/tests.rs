//! The tables' checks (ROUTE_PLANNING_PLAN.md step 2.2, "How it is checked").

use super::*;
use crate::perf::{Leg, Wind, leg};

fn delta() -> Model {
    Model::builtin("delta-vtol").expect("delta-vtol")
}
fn heli() -> Model {
    Model::builtin("helicopter").expect("helicopter")
}
fn quad() -> Model {
    Model::builtin("quadcopter").expect("quadcopter")
}

/// A small deterministic generator, so a failing case can be found again.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 11) as f64 / (1u64 << 53) as f64
    }
    fn range(&mut self, lo: f64, hi: f64) -> f64 {
        lo + (hi - lo) * self.next()
    }
}

/// The airspeed the tangent from the wind-shifted origin touches the fuel-flow curve at: where
/// r'(v)·(v − headwind) = r(v), found by bisection on finite differences, independently of `best_speed`.
fn tangent(m: &Model, s: &State, a: &Air, headwind: f64, lo: f64, hi: f64) -> f64 {
    let r = |v: f64| used_per_s(m, s, a, v, 0.0).unwrap();
    let g = |v: f64| {
        let d = 0.01;
        (r(v + d) - r(v - d)) / (2.0 * d) * (v - headwind) - r(v)
    };
    let (mut lo, mut hi) = (lo, hi);
    assert!(g(lo) < 0.0 && g(hi) > 0.0, "{}: the tangent is bracketed: {} {}", m.vehicle(), g(lo), g(hi));
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if g(mid) < 0.0 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

#[test]
fn the_best_speed_into_a_headwind_rises_by_the_tangent() {
    // 20 m/s for the aircraft that may fly in it; the quadcopter's limit is 10, and its best speed would reach
    // its 20 m/s maximum, so 4.
    for (m, h, lo, hi) in [(delta(), 20.0, 40.0, 105.0), (heli(), 14.0, 10.0, 39.0), (quad(), 4.0, 8.0, 19.9)] {
        let s = m.at_share(0.6, if m.store.is_some() { 1 } else { 0 });
        let a = air::at(1000.0, None);
        let (still, _) = best_speed(&m, &s, &a, 0.0, 0.0).unwrap();
        let (into, _) = best_speed(&m, &s, &a, h, 0.0).unwrap();
        let predicted_still = tangent(&m, &s, &a, 0.0, lo, hi);
        let predicted_into = tangent(&m, &s, &a, h, lo, hi);
        assert!((still - predicted_still).abs() < 0.3, "{}: still {still:.2}, tangent {predicted_still:.2}", m.vehicle());
        assert!((into - predicted_into).abs() < 0.3, "{}: into {into:.2}, tangent {predicted_into:.2}", m.vehicle());
        println!("{}: {still:.1} m/s in still air, {into:.1} into {h} m/s", m.vehicle());
        assert!(into > still + 1.0, "{}: {into:.1} into {h} m/s, {still:.1} still", m.vehicle());
        // A tailwind slows it.
        let (with, _) = best_speed(&m, &s, &a, -h, 0.0).unwrap();
        assert!(with < still, "{}: {with:.1} with the wind, {still:.1} still", m.vehicle());
    }
}

#[test]
fn the_cost_index_buys_speed_with_fuel() {
    let m = delta();
    let s = m.at_share(0.5, 1);
    let a = air::at(2000.0, None);
    let mut last = 0.0;
    for ci in COST_INDICES {
        let (v, _) = best_speed(&m, &s, &a, 0.0, ci).unwrap();
        assert!(v >= last - 1e-6, "cost index {ci}: {v:.1} after {last:.1}");
        last = v;
    }
    // At the top of the index it flies at its limit (or as fast as the engine goes).
    assert!(last > 100.0, "{last:.1}");
}

#[test]
fn the_table_agrees_with_the_search_between_its_points() {
    for m in [delta(), heli(), quad()] {
        let t = Tables::build(&m);
        let mut rng = Lcg(7);
        let mut checked = 0;
        for _ in 0..200 {
            let s = m.at_share(rng.next(), if m.store.is_some() && rng.next() > 0.5 { 1 } else { 0 });
            let alt = rng.range(0.0, m.limits.ceiling_m);
            let h = rng.range(-m.limits.wind_mps, m.limits.wind_mps) * 0.8;
            // A cost index of 0 to 1, in the model's unit.
            let ci = rng.range(0.0, 1.0) * t.ci_unit;
            let (Some(table), Some((exact, _))) = (t.best_speed(&m, &s, alt, h, ci), best_speed(&m, &s, &air::at(alt, None), h, ci)) else {
                continue;
            };
            // What matters is what the speed costs: within half a percent of the best.
            let a = air::at(alt, None);
            let c = |v| cost_per_m(&m, &s, &a, v, h, ci).unwrap_or(f64::INFINITY);
            assert!(c(table) <= c(exact) * 1.005, "{} at {alt:.0} m, {h:.1} m/s, ci {ci:.2}: {table:.1} vs {exact:.1}", m.vehicle());
            checked += 1;
        }
        assert!(checked > 150, "{}: {checked}", m.vehicle());
    }
}

#[test]
fn a_climb_adds_across_its_bands() {
    for m in [delta(), heli(), quad()] {
        let t = Tables::build(&m);
        let s = m.at_share(0.8, 0);
        let top = m.limits.ceiling_m.min(3000.0) - 10.0;
        let (a, b) = (top * 0.31, top * 0.73);
        for (whole, parts) in [
            (t.climb(&m, &s, 0.0, top).unwrap(), [t.climb(&m, &s, 0.0, a), t.climb(&m, &s, a, b), t.climb(&m, &s, b, top)]),
            (t.descent(&m, &s, top, 0.0).unwrap(), [t.descent(&m, &s, top, b), t.descent(&m, &s, b, a), t.descent(&m, &s, a, 0.0)]),
        ] {
            let sum = parts.iter().map(|p| p.unwrap().used).sum::<f64>();
            let dist = parts.iter().map(|p| p.unwrap().distance_m).sum::<f64>();
            assert!((whole.used - sum).abs() < 1e-9 * whole.used.max(1.0), "{}: {} vs {sum}", m.vehicle(), whole.used);
            assert!((whole.distance_m - dist).abs() < 1e-6, "{}", m.vehicle());
            assert!(whole.used > 0.0 && whole.time_s > 0.0);
        }
    }
}

#[test]
fn the_schedule_is_what_a_leg_flies() {
    for m in [delta(), heli(), quad()] {
        let t = Tables::build(&m);
        let mut s = m.at_share(1.0, 0);
        let mut flown = 0.0;
        let top = m.limits.ceiling_m.min(3000.0);
        let from = t.climb(&m, &s, 0.0, top).unwrap();
        for (lo, climb, _) in t.schedule(&m, &s) {
            let Some(c) = climb else { continue };
            if lo >= top - 1.0 {
                break;
            }
            let hi = (lo + ALT_STEP_M).min(top);
            let l = Leg { distance_m: c.airspeed_mps * (hi - lo) / c.rate_mps, course_deg: 0.0, alt_from_m: lo, alt_to_m: hi };
            let f = leg(&m, &s, &l, &Wind::default(), None, c.airspeed_mps.max(0.0)).unwrap_or_else(|r| panic!("{}: {r:?} at {lo}", m.vehicle()));
            flown += f.used;
            s = f.end;
        }
        assert!((flown - from.used).abs() < 0.03 * from.used, "{}: flown {flown:.3}, table {:.3}", m.vehicle(), from.used);
    }
}

#[test]
fn the_jets_idle_descent_is_cheaper_than_cruise() {
    let m = delta();
    let t = Tables::build(&m);
    let s = m.at_share(0.5, 0);
    let d = t.descent(&m, &s, 5000.0, 0.0).unwrap();
    let cruise = best_speed(&m, &s, &air::at(2500.0, None), 0.0, 0.0).unwrap().1;
    assert!(d.used / d.distance_m < 0.8 * cruise, "{} per km descending, {} cruising", d.used / d.distance_m * 1e3, cruise * 1e3);
    // And its climb costs more than cruising the same ground.
    let c = t.climb(&m, &s, 0.0, 5000.0).unwrap();
    assert!(c.used / c.distance_m > cruise);
}

#[test]
fn the_lower_bound_never_exceeds_a_route() {
    for m in [delta(), heli(), quad()] {
        let t = Tables::build(&m);
        let mut rng = Lcg(42);
        let mut routes = 0;
        let mut tightest: f64 = 0.0;
        while routes < 300 {
            let stores = if m.store.is_some() && rng.next() > 0.5 { 1 } else { 0 };
            let start = m.at_share(rng.range(0.4, 1.0), stores);
            let ceiling = m.limits.ceiling_m;
            let mut alt = rng.range(0.0, ceiling);
            let start_alt = alt;
            let mut s = start;
            let mut used = 0.0;
            let mut distance = 0.0;
            let mut ok = true;
            // A sawtooth sometimes: up at full climb, down again; the rest level or gently changing.
            for _ in 0..(1 + (rng.next() * 5.0) as usize) {
                let to = if rng.next() < 0.4 { alt } else { rng.range(0.0, ceiling) };
                let speed = rng.range(m.limits.airspeed_min_mps.max(5.0), m.limits.airspeed_max_mps);
                let dist = rng.range(2_000.0, 30_000.0);
                let w = rng.range(0.0, m.limits.wind_mps);
                let dir = rng.range(0.0, std::f64::consts::TAU);
                let wind = Wind { east_mps: w * dir.sin(), north_mps: w * dir.cos() };
                let course = rng.range(0.0, 360.0);
                let mid = 0.5 * (alt + to);
                let temp = air::isa_temp_k(mid) - 273.15 + rng.range(-30.0, 30.0);
                match leg(&m, &s, &Leg { distance_m: dist, course_deg: course, alt_from_m: alt, alt_to_m: to }, &wind, Some(temp), speed) {
                    Ok(f) => {
                        used += f.used;
                        distance += dist;
                        s = f.end;
                        alt = to;
                    }
                    Err(_) => {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok {
                continue;
            }
            let bound = t.lower_bound(&m, &start, distance, start_alt - alt);
            assert!(bound <= used + 1e-9, "{}: bound {bound:.4} over a route's {used:.4} ({distance:.0} m)", m.vehicle());
            tightest = tightest.max(bound / used);
            routes += 1;
        }
        // Not so loose as to be no use.
        assert!(tightest > 0.3, "{}: at best {tightest:.2} of a route", m.vehicle());
    }
}

#[test]
fn range_rises_with_altitude_for_the_jet() {
    let m = delta();
    let s = m.at_share(0.7, 1);
    let r = range_by_altitude(&m, &s);
    assert_eq!(r.first().unwrap().0, 0.0);
    assert_eq!(r.last().unwrap().0, m.limits.ceiling_m);
    assert!(r.last().unwrap().1 > 1.5 * r[0].1, "{r:?}");
    // The rotorcraft's barely moves (step 2.1: its blades' profile power falls as the induced power rises).
    let h = heli();
    let r = range_by_altitude(&h, &h.at_share(0.7, 0));
    assert!((r.last().unwrap().1 / r[0].1 - 1.0).abs() < 0.2, "{r:?}");
}

#[test]
fn a_changed_figure_changes_the_hash() {
    let m = delta();
    let mut n = delta();
    assert_eq!(model_hash(&m), model_hash(&n));
    n.figures.all.insert("aero.cd0".into(), (Figure::Num(0.03), crate::perf::Source::Placeholder));
    assert_ne!(model_hash(&m), model_hash(&n));
}


#[test]
fn the_tables_are_kept_on_disk_by_the_models_hash() {
    let dir = std::env::temp_dir().join(format!("c2-route-tables-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let m = quad();
    let built = Tables::load_or_build(&m, Some(&dir));
    let path = dir.join(format!("quadcopter-{:016x}.tables", model_hash(&m)));
    let text = std::fs::read_to_string(&path).expect("kept");
    let back = Tables::from_text(&text).expect("read back");
    assert_eq!(back.to_text(), built.to_text());
    let s = m.at_share(0.5, 1);
    assert_eq!(back.best_speed(&m, &s, 700.0, 3.0, 0.2), built.best_speed(&m, &s, 700.0, 3.0, 0.2));
    // A file cut short is no tables, and is made again.
    std::fs::write(&path, &text[..text.len() / 2]).unwrap();
    assert!(Tables::from_text(&std::fs::read_to_string(&path).unwrap()).is_none());
    assert_eq!(Tables::load_or_build(&m, Some(&dir)).to_text(), built.to_text());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    let _ = std::fs::remove_dir_all(&dir);
}

