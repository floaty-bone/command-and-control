use super::*;
use crate::check::{Limit, Limits};
use crate::compile::{Constraints, Inputs, Outline, Params, Vehicle, Window, Zone, ZoneKind};
use crate::geo::{Frame, LatLon};
use crate::reach::Calm;
use crate::settings::{resolve, Changes};

const T0: i64 = 1_800_000_000_000;
const MIN: i64 = 60_000;
const KM: f64 = 1000.0;

fn a() -> LatLon {
    LatLon::new(31.0, -7.0)
}

fn east(km: f64) -> LatLon {
    destination(a(), 90.0, km * KM)
}

struct Flat;

impl crate::compile::Ground for Flat {
    fn ground_msl(&self, _: LatLon) -> Option<f64> {
        Some(0.0)
    }
}

fn constraints(zones: &[Zone]) -> Constraints {
    let vehicle = Vehicle { ceiling_m: 6000.0, wind_limit_mps: 25.0, gust_limit_mps: 32.0, rcs_m2: crate::compile::RCS_UNIT };
    let params = Params::from_settings(&resolve(0, &[]), &vehicle);
    let inputs = Inputs { zones, ground: Some(&Flat), ..Default::default() };
    Constraints::compile(Frame::new(a(), east(40.0)), 40.0 * KM, params, Window { from_ms: T0, to_ms: T0 + 240 * MIN }, inputs)
}

fn walker<'a>(c: &'a Constraints, m: &'a Model) -> Walk<'a> {
    let hard = |value| Limit { value, hard: true };
    Walk {
        constraints: c,
        model: m,
        start: m.at_share(0.8, 0),
        winds: &Calm,
        forecasts: &[],
        model_risk: 1.0,
        reserve_at_b: 0.15,
        limits: Limits { wind: hard(25.0), gust: hard(32.0), ceiling: hard(6000.0), icing: hard(0.0), turbulence: hard(1.0) },
        fuel_trusted: true,
    }
}

fn wp(at: LatLon) -> Waypoint {
    Waypoint { at, alt_m: 3000.0, airspeed_mps: 60.0 }
}

/// A dog-leg: 20 km east and 10 km north, then on to B 40 km east of A.
fn dog_leg() -> Vec<Waypoint> {
    vec![wp(a()), wp(destination(east(20.0), 0.0, 10.0 * KM)), wp(east(40.0))]
}

fn settings(time_min: f64) -> Effective {
    let mut c = Changes::default();
    c.settings.insert("propose_if_time_saved".into(), time_min);
    // Fuel and exposure out of the way: time alone decides.
    c.settings.insert("propose_if_fuel_saved".into(), 50.0);
    c.settings.insert("propose_if_exposure_cut".into(), 600.0);
    resolve(0, &[&c])
}

#[test]
fn a_saving_just_under_a_threshold_proposes_nothing_and_just_over_one() {
    let t = Thresholds { time_s: 180.0, fuel_pct: 5.0, exposure_s: 1.0 };
    let s = |time_s, fuel_pct, exposure_s| Saving { time_s, fuel_pct, exposure_s };
    assert!(!s(179.0, 4.9, 0.9).worth(&t));
    assert!(s(181.0, 0.0, 0.0).worth(&t));
    assert!(s(0.0, 5.1, 0.0).worth(&t));
    assert!(s(0.0, 0.0, 1.1).worth(&t));
    // A threshold of 0 still wants a saving.
    let zero = Thresholds { time_s: 0.0, fuel_pct: 0.0, exposure_s: 0.0 };
    assert!(!s(0.0, 0.0, 0.0).worth(&zero));
    assert!(!s(-60.0, -1.0, 0.0).worth(&zero));
}

#[test]
fn the_direct_line_past_a_dog_leg_is_proposed_only_past_the_threshold() {
    let m = Model::builtin("delta-vtol").expect("delta wing");
    let c = constraints(&[]);
    let w = walker(&c, &m);
    let (now, found) = check(&w, &dog_leg(), T0, T0, &settings(0.5));
    assert!(now.breach.is_none());
    let p = found.expect("a proposal at half a minute");
    assert_eq!(p.kind, Kind::Direct);
    assert_eq!(p.label, "Direct to B");
    // 44.7 km against 40 at 60 m/s: about 79 s.
    let saved = p.saving.time_s;
    assert!((saved - 79.0).abs() < 8.0, "{saved}");
    assert!(p.saving.fuel_pct > 5.0, "{:?}", p.saving);
    assert!(p.saving.line().starts_with(&format!("{saved:.0} s faster, ")), "{}", p.saving.line());
    // Just under the saving: proposed; just over: nothing.
    let (_, under) = check(&w, &dog_leg(), T0, T0, &settings((saved - 1.0) / 60.0));
    assert_eq!(under.map(|p| p.label), Some("Direct to B".to_string()));
    let (_, over) = check(&w, &dog_leg(), T0, T0, &settings((saved + 1.0) / 60.0));
    assert_eq!(over, None);
}

#[test]
fn a_candidate_meeting_a_hard_limit_is_dropped() {
    // R-9 astride the direct line: the dog-leg passes north of it, the direct line can't.
    let z = Zone {
        id: "z-9".into(),
        name: "R-9".into(),
        kind: ZoneKind::KeepOut,
        outline: Outline::Circle { c: east(20.0), r: 3.0 * KM },
        floor: None,
        ceiling: None,
        windows: vec![],
        hostile: false,
    };
    let m = Model::builtin("delta-vtol").expect("delta wing");
    let c = constraints(std::slice::from_ref(&z));
    let w = walker(&c, &m);
    let (now, found) = check(&w, &dog_leg(), T0, T0, &settings(0.0));
    assert!(now.breach.is_none());
    let p = found.expect("one round R-9 shorter than the dog-leg");
    assert_ne!(p.label, "Direct to B");
    assert!(check::walk(&w, &p.route, T0, T0).iter().all(|f| !f.hard));
    // The route through it meets it, said as the forced re-plan says it.
    let through = current(&w, &[wp(a()), wp(east(40.0))], T0, T0);
    assert_eq!(through.breach.map(|f| f.what), Some("Enters R-9".to_string()));
}

#[test]
fn every_kind_of_candidate_is_tried() {
    let m = Model::builtin("delta-vtol").expect("delta wing");
    let all = candidates(&dog_leg(), &m, &m.at_share(0.8, 0));
    for k in [Kind::Direct, Kind::Inserted, Kind::Level, Kind::Speed] {
        assert!(all.iter().any(|c| c.kind == k), "{k:?}");
    }
    assert!(all.iter().all(|c| c.route[0] == dog_leg()[0] && c.route.last().map(|w| w.at) == Some(east(40.0))));
    // 1 or 2 points, 3 or 8 km, either side.
    assert_eq!(all.iter().filter(|c| c.kind == Kind::Inserted).count(), 8);
    let up = all.iter().find(|c| c.label == "300 m higher").expect("higher");
    assert_eq!(up.route[1].alt_m, 3300.0);
    // Far past what the airframe flies, a speed change isn't offered.
    let fast: Vec<Waypoint> = dog_leg().into_iter().map(|w| Waypoint { airspeed_mps: 400.0, ..w }).collect();
    assert!(!candidates(&fast, &m, &m.at_share(0.8, 0)).iter().any(|c| c.label == "10% faster"));
}

#[test]
fn adopting_follows_the_rules_and_cut_off_a_forced_re_plan_is_flown() {
    let with = |k: &str, v: &str| {
        let mut c = Changes::default();
        c.choices.insert(k.into(), v.into());
        resolve(0, &[&c])
    };
    let d = resolve(0, &[]);
    assert_eq!(action(&d, Cause::BetterRoute, false), Action::Propose);
    assert_eq!(action(&d, Cause::HardBreach, false), Action::Adopt);
    assert_eq!(action(&d, Cause::BetterRoute, true), Action::Propose);
    assert_eq!(action(&with("adopt.better_route", "auto"), Cause::BetterRoute, false), Action::Adopt);
    assert_eq!(action(&with("adopt.better_route", "ask"), Cause::BetterRoute, false), Action::Propose);
    let propose = with("adopt.hard_breach", "propose");
    assert_eq!(action(&propose, Cause::HardBreach, false), Action::Propose);
    assert_eq!(action(&propose, Cause::HardBreach, true), Action::Adopt);
}

#[test]
fn a_saving_in_one_line() {
    assert_eq!(Saving { time_s: 360.0, fuel_pct: 9.2, exposure_s: 0.0 }.line(), "6 min faster, 9% less fuel");
    assert_eq!(Saving { time_s: -120.0, fuel_pct: 12.0, exposure_s: 40.0 }.line(), "2 min slower, 12% less fuel, 40 s less exposed");
    assert_eq!(Saving::default().line(), "Much the same");
}
