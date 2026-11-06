use std::collections::BTreeMap;

use super::*;
use crate::perf::burn::{Condition, Reported, share_rate};

/// A model with some figures scaled: an airframe that burns differently from its type's model.
fn scaled(vehicle: &str, by: &[(&str, f64)]) -> Model {
    let m = Model::builtin(vehicle).unwrap();
    let values: BTreeMap<String, f64> = by.iter().map(|(k, s)| (k.to_string(), value(&m, k).unwrap() * s)).collect();
    // Placeholders still: the airframe isn't fitted, it just is like this.
    let mut out = with_values(&m, &values, 0).unwrap();
    for k in values.keys() {
        out.figures.all.get_mut(k).unwrap().1 = crate::perf::Source::Placeholder;
    }
    out
}

/// A flight flown by `truth`, reported every second: each piece (seconds, airspeed, climb) from `alt` at `share`.
fn fly(truth: &Model, mut alt: f64, mut share: f64, stores: u32, pieces: &[(f64, f64, f64)]) -> Vec<Reported> {
    let mut out = Vec::new();
    let mut t = 0.0;
    let dt = 0.25;
    for &(secs, v, vs) in pieces {
        let steps = (secs / dt) as usize;
        for i in 0..steps {
            if i % 4 == 0 {
                out.push(Reported { t_s: t, c: Condition { alt_m: alt, airspeed_mps: v, vs_mps: vs, temp_dev_k: 0.0 }, share, stores });
            }
            let c = Condition { alt_m: alt, airspeed_mps: v, vs_mps: vs, temp_dev_k: 0.0 };
            share -= share_rate(truth, &truth.at_share(share, stores), &c) * dt;
            alt += vs * dt;
            t += dt;
        }
    }
    out.push(Reported { t_s: t, c: Condition { alt_m: alt, ..Default::default() }, share, stores });
    out
}

/// Jet flights that exercise its whole polar: hovers, climbs, slow and fast cruise, high and low.
fn jet_flights(truth: &Model, n: usize) -> Vec<Vec<Reported>> {
    (0..n)
        .map(|i| {
            let k = i as f64;
            fly(truth, 300.0 + 400.0 * k, 0.95, (i % 2) as u32, &[
                (60.0, 0.0, 0.0),
                (400.0, 50.0, 5.0),
                (600.0, 40.0 + 4.0 * k, 0.0),
                (600.0, 60.0, 0.0),
                (500.0, 85.0 + 3.0 * k, 0.0),
                (300.0, 55.0, 4.0),
                (400.0, 70.0, 0.0),
                (500.0, 60.0, -5.0),
                (90.0, 0.0, 0.0),
            ])
        })
        .collect()
}

fn rotor_flights(truth: &Model, n: usize, top: f64) -> Vec<Vec<Reported>> {
    (0..n)
        .map(|i| {
            let k = i as f64;
            fly(truth, 200.0 + 150.0 * k, 0.95, 0, &[
                (180.0, 0.0, 0.0),
                (200.0, 0.4 * top, 2.0),
                (500.0, 0.6 * top, 0.0),
                (400.0, (0.9 - 0.04 * k) * top, 0.0),
                (300.0, 0.25 * top, 0.0),
                (240.0, 0.0, 0.0),
                (300.0, 0.75 * top, -2.0),
            ])
        })
        .collect()
}

fn near(got: f64, want: f64, tol: f64) -> bool {
    (got / want - 1.0).abs() <= tol
}

#[test]
fn one_flight_finds_its_factor() {
    let base = Model::builtin("delta-vtol").unwrap();
    let truth = scaled("delta-vtol", &[(FACTOR, 1.08)]);
    let r = refit(&base, &jet_flights(&truth, 1), 1);
    assert_eq!(r.kept, None, "{r:?}");
    assert!(near(r.values[FACTOR], 1.08, 0.01), "{r:?}");
    assert!(r.large.is_empty());
    assert!(r.rms_after < r.rms_before, "{r:?}");
    // Taken, the model is fitted and says so.
    let m = with_values(&base, &r.values, 1).unwrap();
    assert_eq!(m.figures.source_line(), "Fitted · 1 flight");
}

#[test]
fn five_flights_fit_the_jets_polar_and_map() {
    let base = Model::builtin("delta-vtol").unwrap();
    let truth = scaled("delta-vtol", &[("aero.cd0", 1.15), ("aero.k", 0.90), ("engine.flow_scale", 1.05)]);
    let r = refit(&base, &jet_flights(&truth, 6), 6);
    assert_eq!(r.kept, None, "{r:?}");
    for (k, s) in [("aero.cd0", 1.15), ("aero.k", 0.90), ("engine.flow_scale", 1.05)] {
        let want = value(&base, k).unwrap() * s;
        assert!(near(r.values[k], want, 0.05), "{k}: {} against {want} ({r:?})", r.values[k]);
    }
    assert_eq!(r.values[FACTOR], 1.0);
}

#[test]
fn five_flights_fit_a_rotorcraft() {
    for (v, keys, top) in [
        ("helicopter", [("rotor.flat_plate_m2", 1.2), ("rotor.induced_factor", 1.06), (FACTOR, 1.04)], 38.0),
        ("quadcopter", [("rotor.body_cda_m2", 0.85), ("rotor.figure_of_merit", 0.95), (FACTOR, 1.03)], 20.0),
    ] {
        let base = Model::builtin(v).unwrap();
        let truth = scaled(v, &keys);
        let r = refit(&base, &rotor_flights(&truth, 6, top), 6);
        assert_eq!(r.kept, None, "{v}: {r:?}");
        // What the fit is for: the burn. Each figure alone within 5% too.
        for (k, s) in keys {
            let want = value(&base, k).unwrap() * s;
            assert!(near(r.values[k], want, 0.05), "{v} {k}: {} against {want} ({r:?})", r.values[k]);
        }
    }
}

#[test]
fn a_large_fit_waits_for_the_operator() {
    let base = Model::builtin("helicopter").unwrap();
    let truth = scaled("helicopter", &[(FACTOR, 1.45)]);
    let r = refit(&base, &rotor_flights(&truth, 1, 38.0), 1);
    assert_eq!(r.kept, None, "{r:?}");
    assert_eq!(r.large.len(), 1, "{r:?}");
    assert_eq!(r.large[0].0, FACTOR);
}

#[test]
fn a_fit_worse_on_held_out_legs_is_kept_back() {
    // The model in use says twice the burn. The training segments say the placeholder's, the held-out ones twice:
    // the fit follows the training, and is worse where it is checked.
    let base = Model::builtin("quadcopter").unwrap();
    let current = scaled("quadcopter", &[(FACTOR, 2.0)]);
    let flight = rotor_flights(&base, 1, 20.0).remove(0);
    let segs = segments(&flight);
    let mut weight = vec![1.0; flight.len()];
    let mut j = 0;
    for (i, seg) in segs.iter().enumerate() {
        for _ in 1..seg.len() {
            j += 1;
            if i % 4 == 3 {
                weight[j] = 2.0;
            }
        }
    }
    let mut odd = flight.clone();
    for j in 1..odd.len() {
        odd[j].share = odd[j - 1].share - (flight[j - 1].share - flight[j].share) * weight[j];
    }
    let r = refit(&current, &[odd], 1);
    assert!(r.kept.as_deref().is_some_and(|k| k.starts_with("No better on held-out legs")), "{r:?}");
}

#[test]
fn too_little_flown_is_said() {
    let base = Model::builtin("quadcopter").unwrap();
    let flight = fly(&base, 300.0, 0.9, 0, &[(200.0, 12.0, 0.0)]);
    let r = refit(&base, &[flight], 1);
    assert!(r.kept.as_deref().is_some_and(|k| k.starts_with("Too little flown")), "{r:?}");
}

#[test]
fn silences_and_refuelling_break_segments() {
    let base = Model::builtin("quadcopter").unwrap();
    let mut flight = fly(&base, 300.0, 0.9, 0, &[(600.0, 12.0, 0.0)]);
    // A 30 s silence in the middle.
    flight.retain(|r| !(290.0..320.0).contains(&r.t_s));
    let segs = segments(&flight);
    assert!(segs.iter().all(|s| s.windows(2).all(|w| w[1].t_s - w[0].t_s <= GAP_S)));
    // What the model predicts along them is what it reported using.
    let (obs, pred, secs) = agreement(&base, &flight);
    assert!(near(pred, obs, 0.005) && secs > 400.0, "{obs} {pred} {secs}");
}
