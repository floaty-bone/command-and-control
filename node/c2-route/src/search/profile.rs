//! A route found, as waypoints to fly and check (`check::Waypoint`).
//!
//! The search changes level where it is (`level_change`); the ground the change takes is covered by the joins before
//! it. Here, as the search checked it (`Search::ramp_clear`), each run of changes made at one point is one ramp at
//! the schedule's angle ending there, flown over the way the route came: a climb lifts that way where the ramp is
//! above it, a descent lowers it where the ramp is below. What reaches back past A is climbed or descended there on
//! the spot. A ramp is flown at its schedule's speed. Points along a straight, evenly sloping stretch at one
//! airspeed are merged.

use super::{Found, Visit};
use crate::check::Waypoint;
use crate::geo::{bearing_deg, destination, distance_m, LatLon};

/// A point of the profile: metres along the route, and the height there.
type At = (f64, f64);

/// The longest step between the points a ramp is drawn with, metres.
const RAMP_STEP_M: f64 = 250.0;

/// The height of a piecewise-linear profile at `x`: where it steps (at A), the later side.
fn eval(profile: &[At], x: f64) -> f64 {
    let mut out = None;
    for w in profile.windows(2) {
        let (a, b) = (w[0], w[1]);
        if x >= a.0 - 1e-6 && x <= b.0 + 1e-6 {
            out = Some(if (b.0 - a.0).abs() < 1e-9 { b.1 } else { a.1 + (b.1 - a.1) * (x.clamp(a.0, b.0) - a.0) / (b.0 - a.0) });
        }
    }
    out.unwrap_or_else(|| profile.last().map_or(0.0, |p| p.1))
}

/// Flies a change from `alt0` to `alt1`, `d` metres of ground, as a ramp ending at `xu` over the profile so far.
fn ramp(profile: &mut Vec<At>, xu: f64, alt0: f64, alt1: f64, d: f64) {
    if (alt1 - alt0).abs() < 0.5 {
        return;
    }
    let up = alt1 > alt0;
    let grade = if d > 1e-6 { (alt1 - alt0) / d } else { f64::INFINITY };
    let height = |x: f64| if grade.is_finite() { alt1 - grade * (xu - x) } else { alt1 };
    let x0 = (xu - d).max(0.0);
    let old = profile.clone();
    let mut xs: Vec<f64> = old.iter().map(|p| p.0).filter(|&x| x > x0 + 1e-6 && x < xu - 1e-6).collect();
    let n = ((xu - x0) / RAMP_STEP_M).ceil() as usize;
    xs.extend((0..=n).map(|k| x0 + (xu - x0) * k as f64 / n.max(1) as f64));
    xs.sort_by(f64::total_cmp);
    xs.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    profile.retain(|p| p.0 < x0 - 1e-6 || (x0 < 1e-6 && p.0 < 1e-6));
    for &x in &xs {
        let was = eval(&old, x);
        let r = height(x);
        profile.push((x, if up { was.max(r) } else { was.min(r) }));
    }
    profile.push((xu, alt1));
    profile.dedup_by(|b, a| (a.0 - b.0).abs() < 0.5 && (a.1 - b.1).abs() < 0.5);
}

/// The waypoints of a route found: where it starts, then each turn, level change and end of a ramp.
pub fn waypoints(f: &Found) -> Vec<Waypoint> {
    let v: &[Visit] = &f.visits;
    let Some(first) = v.first() else { return Vec::new() };
    // The ground track: each mesh point once, how far along it is, and the airspeed of the join to it.
    let mut track: Vec<(LatLon, f64, f64)> = vec![(first.at, 0.0, 0.0)];
    let mut profile: Vec<At> = vec![(0.0, first.alt_m)];
    // Where each ramp is flown, and at what speed.
    let mut ramps: Vec<(f64, f64, f64)> = Vec::new();
    let mut along = 0.0;
    let mut i = 1;
    while i < v.len() {
        let a = &v[i - 1];
        if v[i].node != a.node {
            along += distance_m(a.at, v[i].at);
            track.push((v[i].at, along, v[i].airspeed_mps));
            profile.push((along, v[i].alt_m));
            i += 1;
            continue;
        }
        let (mut d, mut s) = (0.0, 0.0);
        let mut j = i;
        while j < v.len() && v[j].node == a.node {
            d += v[j].change_m;
            s += v[j].change_s;
            j += 1;
        }
        ramp(&mut profile, along, a.alt_m, v[j - 1].alt_m, d);
        if d > 1.0 && s > 0.0 && along > 0.0 {
            ramps.push(((along - d).max(0.0), along, d / s));
        }
        i = j;
    }
    let mut xs: Vec<f64> = track.iter().map(|t| t.1).chain(profile.iter().map(|p| p.0)).collect();
    xs.sort_by(f64::total_cmp);
    xs.dedup_by(|a, b| (*a - *b).abs() < 0.5);
    let place = |x: f64| -> (LatLon, f64) {
        if track.len() < 2 {
            return (track[0].0, 0.0);
        }
        let k = track.partition_point(|t| t.1 < x - 1e-6).clamp(1, track.len() - 1);
        let (a, b) = (track[k - 1], track[k]);
        let at = if b.1 - a.1 < 1e-6 { b.0 } else { destination(a.0, bearing_deg(a.0, b.0), x - a.1) };
        let speed = ramps.iter().find(|r| x > r.0 + 1e-6 && x <= r.1 + 1e-6).map_or(b.2, |r| r.2);
        (at, speed)
    };
    let mut out = vec![Waypoint { at: first.at, alt_m: first.alt_m, airspeed_mps: track.get(1).map_or(0.0, |t| t.2) }];
    for &x in &xs {
        let (at, airspeed) = place(x);
        out.push(Waypoint { at, alt_m: eval(&profile, x), airspeed_mps: airspeed });
    }
    merge(out)
}

/// Drops points that lie on a straight, evenly sloping stretch at one airspeed.
fn merge(points: Vec<Waypoint>) -> Vec<Waypoint> {
    let mut out: Vec<Waypoint> = Vec::with_capacity(points.len());
    for p in points {
        if let Some(last) = out.last()
            && distance_m(last.at, p.at) < 0.5
            && (last.alt_m - p.alt_m).abs() < 0.5
        {
            continue;
        }
        while out.len() >= 2 {
            let (a, b) = (out[out.len() - 2], out[out.len() - 1]);
            let (dab, dbp) = (distance_m(a.at, b.at), distance_m(b.at, p.at));
            if dab < 0.5 || dbp < 0.5 {
                break;
            }
            let straight = (bearing_deg(a.at, b.at) - bearing_deg(b.at, p.at) + 540.0).rem_euclid(360.0) - 180.0;
            let slope = a.alt_m + (p.alt_m - a.alt_m) * dab / (dab + dbp);
            if straight.abs() < 0.5 && (slope - b.alt_m).abs() < 1.0 && (b.airspeed_mps - p.airspeed_mps).abs() < 0.5 {
                out.pop();
            } else {
                break;
            }
        }
        out.push(p);
    }
    out
}
