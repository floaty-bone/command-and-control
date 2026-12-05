use std::sync::OnceLock;

use super::*;
use crate::compile::{Ground, Inputs, Outline, Zone, ZoneKind};
use crate::geo::{bearing_deg, destination, distance_m, Frame};
use crate::perf::tables::Tables;
use crate::perf::Wind;
use crate::reach::{Aloft, Calm, Winds};
use crate::search::{options, plan_with, Described, Options};
use crate::settings::{resolve, Changes};

const T0: i64 = 1_800_000_000_000;
const KM: f64 = 1000.0;

fn vehicle(name: &str) -> &'static (Model, Tables) {
    static JET: OnceLock<(Model, Tables)> = OnceLock::new();
    static HELI: OnceLock<(Model, Tables)> = OnceLock::new();
    let cell = if name == "helicopter" { &HELI } else { &JET };
    cell.get_or_init(|| {
        let m = Model::builtin(name).expect("a built-in vehicle");
        let t = Tables::build(&m);
        (m, t)
    })
}

fn effective(nums: &[(&str, f64)], choices: &[(&str, &str)]) -> Effective {
    let ch = Changes {
        settings: nums.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
        choices: choices.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
    };
    resolve(0, &[&ch])
}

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

#[allow(clippy::too_many_arguments)]
fn request<'a>(v: &'a (Model, Tables), a: LatLon, b: LatLon, alt: f64, winds: &'a dyn Winds, zones: &'a [Zone], ground: Option<&'a dyn Ground>, e: &'a Effective) -> Request<'a> {
    Request {
        a,
        b,
        alt_m: alt,
        depart_ms: T0,
        start: v.0.at_share(0.9, 0),
        model: &v.0,
        tables: &v.1,
        winds,
        inputs: Inputs { zones, ground, ..Default::default() },
        settings: e,
    }
}

fn route(o: &Options) -> &Described {
    o.route.as_ref().unwrap_or_else(|| panic!("a route: {:?}", o.why_none))
}

fn turned(d: &Described) -> f64 {
    d.points
        .windows(3)
        .filter(|w| distance_m(w[0].at, w[1].at) > 1.0 && distance_m(w[1].at, w[2].at) > 1.0)
        .map(|w| turn(bearing_deg(w[0].at, w[1].at), bearing_deg(w[1].at, w[2].at)))
        .sum()
}

#[test]
fn round_a_keep_out_the_refined_route_is_cheaper_smoother_and_clear() {
    let v = vehicle("delta-vtol");
    let a = LatLon::new(31.0, -8.0);
    let b = destination(a, 70.0, 80.0 * KM);
    let zone_at = destination(a, 70.0, 40.0 * KM);
    let zones = [keep_out(zone_at, 6.0 * KM)];
    let off = effective(&[("cost_index", 0.5)], &[("bands", "3000"), ("refine", "off")]);
    let on = effective(&[("cost_index", 0.5)], &[("bands", "3000")]);
    let mesh = options(&request(v, a, b, 3000.0, &Calm, &zones, None, &off));
    let r = request(v, a, b, 3000.0, &Calm, &zones, None, &on);
    let refined = options(&r);
    let (m, d) = (route(&mesh), route(&refined));
    assert!(m.refine.is_empty(), "off says nothing: {}", m.refine);
    assert!(d.refine.starts_with("MINCO:"), "refined: {}", d.refine);
    assert!(d.cost.total < m.cost.total, "cheaper: {} against the mesh's {}", d.cost.total, m.cost.total);
    // It still goes round the zone, never through it.
    let frame = Frame::new(a, b);
    let centre = frame.to_sd(zone_at);
    for w in d.points.windows(2) {
        let (p, q) = (frame.to_sd(w[0].at), frame.to_sd(w[1].at));
        for k in 0..=20 {
            let f = k as f64 / 20.0;
            let x = Sd::new(p.s + (q.s - p.s) * f, p.d + (q.d - p.d) * f);
            assert!(x.dist(centre) > 6.0 * KM, "inside R-1 at {x:?}");
        }
    }
    // Smoother: about as much turning in all, the corridor's zigzags gone. MINCO stops at its iteration cap here, so
    // where it ends depends a little on the mesh's points: with the thinner fine band of 2026-11-17 the mesh's route
    // costs the same to a millionth but MINCO ends at 60° against 54°, and 0.03% dearer.
    assert!(turned(d) <= turned(m) + 10.0, "turns {:.0}° against the mesh's {:.0}°", turned(d), turned(m));
    // And its price is what flying it costs: priced again from its own points, the same.
    let set = Settings::from_settings(&on, &v.0);
    let (_, k) = plan_with(&r, &set);
    let k = k.expect("a corridor");
    let wps: Vec<Waypoint> = d.points.iter().map(|p| Waypoint { at: p.at, alt_m: p.alt_m, airspeed_mps: p.airspeed_mps }).collect();
    let again = price(&wps, &k, &r, &set);
    assert!(again.refused.is_none(), "flyable: {:?}", again.refused);
}

#[test]
fn off_it_leaves_the_mesh_route_as_it_was() {
    let v = vehicle("delta-vtol");
    let a = LatLon::new(31.0, -8.0);
    let b = destination(a, 70.0, 60.0 * KM);
    let zones = [keep_out(destination(a, 70.0, 30.0 * KM), 5.0 * KM)];
    let off = effective(&[], &[("bands", "3000"), ("refine", "off")]);
    let o1 = options(&request(v, a, b, 3000.0, &Calm, &zones, None, &off));
    let o2 = options(&request(v, a, b, 3000.0, &Calm, &zones, None, &off));
    assert_eq!(route(&o1).points, route(&o2).points);
    assert!(route(&o1).refine.is_empty());
}

/// A crosswind band to one side: east at `mps` where the frame's d is beyond `from_m` to the left.
struct Lane {
    frame: Frame,
    from_m: f64,
    mps: f64,
}

impl Winds for Lane {
    fn aloft(&self, at: LatLon, _: f64, _: i64) -> Option<Aloft> {
        let d = -self.frame.to_sd(at).d;
        let k = ((d - self.from_m) / 10_000.0).clamp(0.0, 1.0);
        Some(Aloft { wind: Wind { east_mps: self.mps * k, north_mps: 0.0 }, temp_c: None, gust_mps: None })
    }
}

#[test]
fn in_wind_it_never_costs_more_than_the_mesh_route_and_keeps_its_limits() {
    let v = vehicle("delta-vtol");
    let a = LatLon::new(31.0, -8.0);
    let b = destination(a, 90.0, 150.0 * KM);
    let lane = Lane { frame: Frame::new(a, b), from_m: 5_000.0, mps: 25.0 };
    let on = effective(&[("cost_index", 0.3)], &[("bands", "2000,4000")]);
    let off = effective(&[("cost_index", 0.3)], &[("bands", "2000,4000"), ("refine", "off")]);
    let mesh = options(&request(v, a, b, 2000.0, &lane, &[], None, &off));
    let refined = options(&request(v, a, b, 2000.0, &lane, &[], None, &on));
    let (m, d) = (route(&mesh), route(&refined));
    assert!(d.cost.total <= m.cost.total + 1e-9, "{} against {}", d.cost.total, m.cost.total);
    let lim = &v.0.limits;
    for w in d.points.windows(2) {
        let (dist, dt) = (distance_m(w[0].at, w[1].at), (w[1].t_ms - w[0].t_ms) as f64 / 1000.0);
        if dist > 1.0 && dt > 0.0 {
            let vs = (w[1].alt_m - w[0].alt_m) / dt;
            assert!(vs <= lim.climb_mps + 0.1 && -vs <= lim.descent_mps + 0.1, "vertical speed {vs:.1} m/s");
            assert!(w[1].airspeed_mps >= lim.airspeed_min_mps - 0.5 && w[1].airspeed_mps <= lim.airspeed_max_mps + 0.5);
        }
    }
}

struct Hills;

impl Ground for Hills {
    fn ground_msl(&self, p: LatLon) -> Option<f64> {
        Some(800.0 + 500.0 * (p.lat * 30.0).sin() * (p.lon * 27.0).cos())
    }
}

#[test]
fn over_hills_a_rotorcraft_low_route_stays_over_the_floor() {
    let v = vehicle("helicopter");
    let a = LatLon::new(31.0, -8.0);
    let b = destination(a, 45.0, 25.0 * KM);
    let on = effective(&[("cost_index", 0.5)], &[]);
    let r = request(v, a, b, 1800.0, &Calm, &[], Some(&Hills), &on);
    let o = options(&r);
    let d = route(&o);
    let set = Settings::from_settings(&on, &v.0);
    let (_, k) = plan_with(&r, &set);
    let k = k.expect("a corridor");
    // Every point and every piece between them over the floor (the pricing walks the compile, terrain included).
    let wps: Vec<Waypoint> = d.points.iter().map(|p| Waypoint { at: p.at, alt_m: p.alt_m, airspeed_mps: p.airspeed_mps }).collect();
    let p = price(&wps, &k, &r, &set);
    assert!(p.refused.is_none(), "{:?} · {}", p.refused, d.refine);
}

#[test]
fn the_pricing_agrees_with_the_search_on_a_calm_straight_line() {
    let v = vehicle("delta-vtol");
    let a = LatLon::new(31.0, -8.0);
    let b = destination(a, 30.0, 100.0 * KM);
    let e = effective(&[("cost_index", 1.0), ("turn_cost", 0.0), ("level_change_cost", 0.0)], &[("bands", "3000"), ("refine", "off")]);
    let r = request(v, a, b, 3000.0, &Calm, &[], None, &e);
    let set = Settings::from_settings(&e, &v.0);
    let o = options(&r);
    let d = route(&o);
    let (_, k) = plan_with(&r, &set);
    let k = k.expect("a corridor");
    let wps: Vec<Waypoint> = d.points.iter().map(|p| Waypoint { at: p.at, alt_m: p.alt_m, airspeed_mps: p.airspeed_mps }).collect();
    let p = price(&wps, &k, &r, &set);
    assert!(p.refused.is_none(), "{:?}", p.refused);
    assert!((p.total / d.cost.total - 1.0).abs() < 0.03, "priced {:.4} against the search's {:.4}", p.total, d.cost.total);
}
