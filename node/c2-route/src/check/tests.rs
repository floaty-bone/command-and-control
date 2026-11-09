use super::*;
use crate::compile::{Constraints, Inputs, Outline, Params, Threat, Vehicle, Window, Zone, ZoneKind};
use crate::geo::Frame;
use crate::reach::{Aloft, Calm, Uniform};
use crate::settings::resolve;

const T0: i64 = 1_800_000_000_000;
const MIN: i64 = 60_000;
const KM: f64 = 1000.0;

fn model(v: &str) -> Model {
    Model::builtin(v).expect("a builtin vehicle")
}

fn a() -> LatLon {
    LatLon::new(31.0, -7.0)
}

/// `km` east of A.
fn east_of_a(km: f64) -> LatLon {
    destination(a(), 90.0, km * KM)
}

fn route(km: f64, alt: f64, v: f64) -> Vec<Waypoint> {
    vec![
        Waypoint { at: a(), alt_m: alt, airspeed_mps: v },
        Waypoint { at: east_of_a(km), alt_m: alt, airspeed_mps: v },
    ]
}

/// Flat ground at the sea's level.
struct Flat;

impl crate::compile::Ground for Flat {
    fn ground_msl(&self, _: LatLon) -> Option<f64> {
        Some(0.0)
    }
}

fn constraints(km: f64, ceiling: f64, zones: &[Zone], threats: &[Threat]) -> Constraints {
    compile_with(km, ceiling, zones, threats, Some(&Flat))
}

fn compile_with(km: f64, ceiling: f64, zones: &[Zone], threats: &[Threat], ground: Option<&dyn crate::compile::Ground>) -> Constraints {
    let vehicle = Vehicle { ceiling_m: ceiling, wind_limit_mps: 25.0, gust_limit_mps: 32.0, rcs_m2: crate::compile::RCS_UNIT };
    let params = Params::from_settings(&resolve(0, &[]), &vehicle);
    let inputs = Inputs { zones, threats, ground, ..Default::default() };
    Constraints::compile(Frame::new(a(), east_of_a(km)), 20.0 * KM, params, Window { from_ms: T0, to_ms: T0 + 240 * MIN }, inputs)
}

fn trusted(value: f64) -> Limit {
    Limit { value, hard: true }
}

fn limits() -> Limits {
    Limits { wind: trusted(25.0), gust: trusted(32.0), ceiling: trusted(6000.0), icing: trusted(0.0), turbulence: trusted(1.0) }
}

fn walker<'a>(c: &'a Constraints, m: &'a Model, winds: &'a dyn Winds, forecasts: &'a [Forecast<'a>]) -> Walk<'a> {
    Walk {
        constraints: c,
        model: m,
        start: m.at_share(0.8, 0),
        winds,
        forecasts,
        model_risk: 1.0,
        reserve_at_b: 0.15,
        limits: limits(),
        fuel_trusted: true,
    }
}

/// The same weather everywhere.
struct Same(Wx);

impl Weather for Same {
    fn at(&self, _: LatLon, _: f64, _: i64) -> Option<Wx> {
        Some(self.0)
    }
}

fn gusting(g: f64) -> Same {
    Same(Wx { wind_mps: 8.0, gust_mps: Some(g), icing: 0, edr: 0.05, precip_mm_h: 0.0 })
}

fn forecast<'a>(name: &str, wx: &'a dyn Weather, age_h: f64) -> Forecast<'a> {
    Forecast { name: name.into(), wx, age_h, stale: age_h > 12.0 }
}

fn ids(f: &[Finding]) -> Vec<&str> {
    f.iter().map(|x| x.id.as_str()).collect()
}

#[test]
fn a_headwind_leg_is_checked_at_its_later_time() {
    // A keep-out 50 km along, active from 17 minutes after departure. At 60 m/s in still air the delta wing is past
    // it at 15 minutes; into a 20 m/s headwind it is still crossing it at 19.
    let mut z = Zone {
        id: "z-12".into(),
        name: "R-12".into(),
        kind: ZoneKind::KeepOut,
        outline: Outline::Circle { c: east_of_a(50.0), r: 3.0 * KM },
        floor: None,
        ceiling: None,
        windows: vec![(T0 + 17 * MIN, T0 + 90 * MIN)],
        hostile: false,
    };
    let m = model("delta-vtol");
    let c = constraints(70.0, 6000.0, std::slice::from_ref(&z), &[]);
    let still = walk(&walker(&c, &m, &Calm, &[]), &route(70.0, 3000.0, 60.0), T0, T0);
    assert!(!ids(&still).contains(&"zone-z-12"), "{still:?}");
    let head = Uniform(Aloft { wind: Wind { east_mps: -20.0, north_mps: 0.0 }, temp_c: None, gust_mps: None });
    let into = walk(&walker(&c, &m, &head, &[]), &route(70.0, 3000.0, 60.0), T0, T0);
    let f = into.iter().find(|f| f.id == "zone-z-12").expect("enters R-12 into the wind");
    assert!(f.hard);
    assert_eq!(f.what, "Enters R-12");
    // 46.5 km at 40 m/s.
    assert!((f.t_ms - T0 - 1_162_000).abs() < 30_000, "{}", f.t_ms - T0);
    assert!(f.detail.starts_with("in 19 min · 4") && f.detail.contains(" km ahead · active "), "{}", f.detail);
    // Always active, already inside at the start: inside, not entering.
    z.windows.clear();
    z.outline = Outline::Circle { c: a(), r: 3.0 * KM };
    let c = constraints(70.0, 6000.0, std::slice::from_ref(&z), &[]);
    let f = walk(&walker(&c, &m, &Calm, &[]), &route(70.0, 3000.0, 60.0), T0, T0);
    assert_eq!(f[0].what, "Inside R-12");
}

#[test]
fn a_limit_refuses_only_on_a_figure_someone_stands_behind() {
    let m = model("delta-vtol");
    let c = constraints(40.0, 6000.0, &[], &[]);
    let wx = gusting(19.0);
    let fresh = [forecast("GFS", &wx, 3.0)];
    let mut w = walker(&c, &m, &Calm, &fresh);
    // The day's 15 m/s, under the vehicle's 32: hard.
    w.limits.gust = Limit::of(32.0, false, &[15.0]);
    let f = walk(&w, &route(40.0, 1200.0, 60.0), T0, T0);
    assert_eq!(ids(&f), ["gust"]);
    assert!(f[0].hard);
    assert_eq!((f[0].what.as_str(), f[0].detail.as_str()), ("Gust 19 m/s", "1,200 m · now · here · limit 15"));
    // The vehicle's own placeholder 15: a caution, said so.
    w.limits.gust = Limit::of(15.0, false, &[0.0]);
    let f = walk(&w, &route(40.0, 1200.0, 60.0), T0, T0);
    assert!(!f[0].hard);
    assert!(f[0].detail.ends_with("placeholder limit"), "{}", f[0].detail);
    // A forecast past its validity cautions, and says how old.
    let old = [forecast("GFS", &wx, 14.0)];
    let mut w = walker(&c, &m, &Calm, &old);
    w.limits.gust = trusted(15.0);
    let f = walk(&w, &route(40.0, 1200.0, 60.0), T0, T0);
    assert!(!f[0].hard);
    assert!(f[0].detail.ends_with("GFS 14 h old"), "{}", f[0].detail);
}

#[test]
fn two_models_are_priced_by_the_risk_and_named_when_they_disagree() {
    let m = model("delta-vtol");
    let c = constraints(40.0, 6000.0, &[], &[]);
    let (gfs, ecmwf) = (gusting(19.0), gusting(12.0));
    let both = [forecast("GFS", &gfs, 3.0), forecast("ECMWF", &ecmwf, 9.0)];
    let mut w = walker(&c, &m, &Calm, &both);
    w.limits.gust = trusted(16.0);
    // Mean 15.5, half the spread 3.5: over 16 only with risk.
    w.model_risk = 0.0;
    assert!(walk(&w, &route(40.0, 1200.0, 60.0), T0, T0).is_empty());
    w.model_risk = 1.0;
    let f = walk(&w, &route(40.0, 1200.0, 60.0), T0, T0);
    assert_eq!(f[0].what, "Gust 19 m/s");
    assert!(f[0].detail.ends_with("limit 16 · GFS 19 · ECMWF 12"), "{}", f[0].detail);
}

#[test]
fn reserve_exposure_and_the_ceiling() {
    // The quadcopter at 20% over 25 km: short of its reserve, and its model is a placeholder.
    let m = model("quadcopter");
    let c = constraints(25.0, 2500.0, &[], &[]);
    let mut w = walker(&c, &m, &Calm, &[]);
    w.start = m.at_share(0.2, 0);
    w.fuel_trusted = false;
    let f = walk(&w, &route(25.0, 800.0, 12.0), T0, T0);
    let r = f.iter().find(|f| f.id == "reserve").expect("a reserve finding");
    assert!(!r.hard && r.detail.ends_with("placeholder model"), "{r:?}");
    assert!(r.what.starts_with("Out of charge") || r.what.starts_with("Reserve at B"), "{}", r.what);

    // A threat's ring across the route: exposure, a caution, with how long.
    let t = Threat {
        id: "t-0412".into(),
        name: "T-0412".into(),
        at: east_of_a(20.0),
        range_m: 3.0 * KM,
        ceiling_m: 0.0,
        ceiling_agl: false,
        line_of_sight: false,
        antenna_m: 0.0,
        speed_mps: 0.0,
        seen_ms: T0,
        uncertainty_m: 0.0,
    };
    let m = model("delta-vtol");
    let c = constraints(40.0, 6000.0, &[], std::slice::from_ref(&t));
    let f = walk(&walker(&c, &m, &Calm, &[]), &route(40.0, 3000.0, 60.0), T0, T0);
    let e = f.iter().find(|f| f.id == "exposure-t-0412").expect("exposed");
    // Ring plus the Range preset's 2 km buffer: 10 km across at 60 m/s.
    assert_eq!(e.what, "3 min inside T-0412's reach");
    assert!(!e.hard);
    assert!(e.detail.starts_with("in 4 min · 15 km ahead"), "{}", e.detail);

    // Above a placeholder ceiling cautions; under an operator's lower one refuses.
    let c = constraints(40.0, 2500.0, &[], &[]);
    let mut w = walker(&c, &m, &Calm, &[]);
    w.limits.ceiling = Limit::of(6000.0, false, &[2500.0]);
    let f = walk(&w, &route(40.0, 3000.0, 60.0), T0, T0);
    assert_eq!((f[0].id.as_str(), f[0].hard), ("ceiling", true));
    assert_eq!(f[0].detail, "3,000 m · now · here · ceiling 2,500 m");
    w.limits.ceiling = Limit::of(2500.0, false, &[]);
    let f = walk(&w, &route(40.0, 3000.0, 60.0), T0, T0);
    assert_eq!((f[0].id.as_str(), f[0].hard), ("ceiling", false));
    assert!(f[0].detail.ends_with("ceiling 2,500 m (placeholder)"));
}

#[test]
fn unheld_terrain_is_said_once_for_the_stretch() {
    let m = model("delta-vtol");
    let c = compile_with(40.0, 6000.0, &[], &[], None);
    let f = walk(&walker(&c, &m, &Calm, &[]), &route(40.0, 3000.0, 60.0), T0, T0);
    // No ground given to the compile at all.
    assert_eq!(ids(&f), ["terrain-held"]);
    assert_eq!(f[0].detail, "the whole route");
    assert!(!f[0].hard);
}

#[test]
fn under_the_floor_where_it_is_it_climbs_out() {
    // Flat ground at sea level: the floor is the clearance over it. Low where it is, then up on the spot at A.
    let m = model("delta-vtol");
    let c = constraints(40.0, 6000.0, &[], &[]);
    let w = walker(&c, &m, &Calm, &[]);
    let mut climb = route(40.0, 3000.0, 60.0);
    climb.insert(0, Waypoint { alt_m: 50.0, ..climb[0] });
    assert!(walk(&w, &climb, T0, T0).is_empty(), "{:?}", walk(&w, &climb, T0, T0));
    // Staying low past where it is: under the floor along the way.
    let f = walk(&w, &route(40.0, 50.0, 60.0), T0, T0);
    assert_eq!((f[0].id.as_str(), f[0].hard), ("terrain", true));
    assert!(f[0].along_m > 0.0, "{f:?}");
    // In a zone where it is, it is still said.
    let z = Zone {
        id: "z-1".into(),
        name: "R-1".into(),
        kind: ZoneKind::KeepOut,
        outline: Outline::Circle { c: a(), r: 3.0 * KM },
        floor: None,
        ceiling: None,
        windows: vec![],
        hostile: false,
    };
    let c = constraints(40.0, 6000.0, std::slice::from_ref(&z), &[]);
    let f = walk(&walker(&c, &m, &Calm, &[]), &climb, T0, T0);
    assert_eq!(f[0].what, "Inside R-1");
}

#[test]
fn words() {
    assert_eq!(in_time(40 * MIN), "in 40 min");
    assert_eq!(in_time(65 * MIN), "in 1 h 05 min");
    assert_eq!(ahead(12_300.0), "12 km ahead");
    assert_eq!(ahead(4_240.0), "4.2 km ahead");
    assert_eq!(window_at(&[(T0, T0 + 90 * MIN)], T0 + MIN).is_some(), true);
    assert_eq!(window_at(&[(0, 0)], T0), None);
}
