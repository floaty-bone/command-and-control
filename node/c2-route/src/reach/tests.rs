use super::*;
use crate::compile::{Constraints, Inputs, Params, Vehicle, Window};
use crate::geo::Frame;
use crate::settings::resolve;

const T0: i64 = 1_800_000_000_000;

fn model(v: &str) -> Model {
    Model::builtin(v).expect("a builtin vehicle")
}

fn east(mps: f64) -> Uniform {
    Uniform(Aloft { wind: Wind { east_mps: mps, north_mps: 0.0 }, temp_c: None, gust_mps: None })
}

/// The time it flies at `v` from `start` until `reserve` is all that is left, by small hops north in still air.
fn endurance_s(m: &Model, start: &State, alt: f64, v: f64, reserve: f64) -> f64 {
    let f = Flyer::new(m, &Calm, Speed::Fixed(v), alt);
    let (mut s, mut t, mut p) = (*start, 0.0, LatLon::new(0.0, 0.0));
    loop {
        let q = destination(p, 0.0, 1000.0);
        let h = f.hop(p, q, &s, 0).unwrap();
        let after = m.left(&h.end) - reserve;
        if after < 0.0 {
            let before = m.left(&s) - reserve;
            return t + h.time_s * before / (before - after);
        }
        (s, t, p) = (h.end, t + h.time_s, q);
    }
}

#[test]
fn in_a_uniform_wind_the_reach_is_the_still_air_circle_carried_downwind() {
    let m = model("quadcopter");
    let start = m.at_share(0.6, 0);
    let reserve = 0.1 * m.left(&m.full(0));
    let v = 12.0;
    let alt = 500.0;
    let from = LatLon::new(31.0, -7.5);
    let t = endurance_s(&m, &start, alt, v, reserve);
    let r = v * t;
    // Still air: a circle of the airspeed times the endurance.
    let calm = Flyer::new(&m, &Calm, Speed::Fixed(v), alt);
    let c = ring(&calm, from, None, &start, T0, reserve, 36);
    for &d in &c.far_m {
        assert!((d / r - 1.0).abs() < 0.01, "{d} vs {r}");
    }
    // 5 m/s from the west: the same circle, its centre 5 m/s times the endurance east.
    let w = east(5.0);
    let windy = Flyer::new(&m, &w, Speed::Fixed(v), alt);
    let ring = ring(&windy, from, None, &start, T0, reserve, 36);
    let centre = destination(from, 90.0, 5.0 * t);
    for p in &ring.points {
        assert!((distance_m(*p, centre) / r - 1.0).abs() < 0.015, "{} vs {r}", distance_m(*p, centre));
    }
    // Longer downwind than up.
    assert!(ring.far_m[9] > 1.5 * ring.far_m[27], "{:?}", ring.far_m);
    assert_eq!(ring.points.first(), ring.points.last());
}

#[test]
fn reach_and_return_is_shorter_and_none_when_home_is_out_of_reach() {
    let m = model("quadcopter");
    let start = m.at_share(0.6, 0);
    let reserve = 0.1 * m.left(&m.full(0));
    let from = LatLon::new(31.0, -7.5);
    let f = Flyer::new(&m, &Calm, Speed::BestRange, 500.0);
    let out = ring(&f, from, None, &start, T0, reserve, 36);
    let back = ring(&f, from, Some(from), &start, T0, reserve, 36);
    assert!(back.returns && !out.returns);
    // There and back from home: half as far, near enough.
    for (o, b) in out.far_m.iter().zip(&back.far_m) {
        assert!((b / o - 0.5).abs() < 0.03, "{b} {o}");
    }
    // Home 200 km off: it can't get back from here at all.
    let away = ring(&f, from, Some(destination(from, 0.0, 200_000.0)), &start, T0, reserve, 36);
    assert!(away.far_m.iter().all(|&d| d == 0.0));
}

#[test]
fn the_best_range_speed_rises_into_the_wind() {
    let m = model("delta-vtol");
    let s = m.at_share(0.5, 0);
    let f = Flyer::new(&m, &Calm, Speed::BestRange, 3000.0);
    let still = f.airspeed(&s, 3000.0, None, 0.0);
    let into = f.airspeed(&s, 3000.0, None, 15.0);
    let with = f.airspeed(&s, 3000.0, None, -15.0);
    assert!(into > still && still >= with, "{with} {still} {into}");
}

fn constraints(frame: Frame, width: f64, inputs: Inputs) -> Constraints {
    let v = Vehicle { ceiling_m: 6000.0, wind_limit_mps: 20.0, gust_limit_mps: 15.0, rcs_m2: crate::compile::RCS_UNIT };
    let p = Params::from_settings(&resolve(0, &[]), &v);
    Constraints::compile(frame, width, p, Window { from_ms: T0, to_ms: T0 + 3_600_000 }, inputs)
}

#[test]
fn the_field_costs_what_a_straight_hop_does_within_the_meshs_headings() {
    let m = model("quadcopter");
    let start = m.at_share(0.8, 0);
    let from = LatLon::new(31.0, -7.5);
    let w = east(4.0);
    let f = Flyer::new(&m, &w, Speed::BestRange, 500.0);
    let spec = disc_spec(20_000.0);
    let frame = Frame::new(from, from);
    let c = constraints(frame.clone(), spec.width, Inputs::default());
    let mesh = Mesh::build(frame, &spec, &[]).unwrap();
    let out = field(&mesh, &c, &f, &start, mesh.a, Way::Out, T0, f64::INFINITY);
    let back = field(&mesh, &c, &f, &start, mesh.a, Way::Back, T0, f64::INFINITY);
    let mut checked = 0;
    for (k, n) in mesh.nodes.iter().enumerate() {
        let d = distance_m(from, n.ll);
        if !(8_000.0..15_000.0).contains(&d) {
            continue;
        }
        let there = f.hop(from, n.ll, &start, T0).unwrap().used;
        let home = f.hop(n.ll, from, &start, T0).unwrap().used;
        let (o, b) = (out.used[k] / there, back.used[k] / home);
        assert!((0.995..1.04).contains(&o), "out {o} at {d:.0} m");
        assert!((0.995..1.04).contains(&b), "back {b} at {d:.0} m");
        checked += 1;
    }
    assert!(checked > 50, "{checked}");
    // Downwind is cheaper out, upwind cheaper back.
    let e = mesh.nearest(c.frame.to_sd(destination(from, 90.0, 10_000.0))) as usize;
    let wst = mesh.nearest(c.frame.to_sd(destination(from, 270.0, 10_000.0))) as usize;
    assert!(out.used[e] < out.used[wst] && back.used[e] > back.used[wst]);
    // Out, the state and time go with it.
    assert!(m.left(&out.state[e]) < m.left(&start) && out.time_ms[e] > T0);
    // A budget stops it.
    let short = field(&mesh, &c, &f, &start, mesh.a, Way::Out, T0, out.used[e] / 2.0);
    assert!(short.used.iter().filter(|u| u.is_finite()).count() < out.used.iter().filter(|u| u.is_finite()).count());
}
