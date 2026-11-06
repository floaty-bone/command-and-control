//! The model refitted from flights (ROUTE_PLANNING_PLAN.md step 2.3): what each airframe really burns, learnt from
//! what it reported using.
//!
//! A flight's reports are cut into segments of a minute or more, each the share it reported using over it and the
//! share the model predicts along the same track ([`burn::along`]). After every flight the performance factor (one
//! scale on the whole burn, an airline's per-tail factor) is fitted by least squares; given [`FULL_FLIGHTS`] or more,
//! the drag polar's two terms and the fuel map's scale are fitted with it (for a rotorcraft, its parasite drag, its
//! induced factor or figure of merit, and the factor). The fit is in logarithms, pulled towards the figures in use
//! by a prior of [`PRIOR`] (30%), so a term the flights don't exercise stays where it was. One segment in four is
//! held out: a fit worse than the model in use on those is not taken.

use std::collections::BTreeMap;

use super::burn::{Reported, along};
use super::figures::{Figure, Source};
use super::{Lift, Model};

/// A segment is at least this long.
pub const SEGMENT_S: f64 = 60.0;
/// A silence longer than this ends a segment: nothing is known of what was used in it.
pub const GAP_S: f64 = 5.0;
/// From this many flights the polar and the map are fitted too, not just the factor.
pub const FULL_FLIGHTS: usize = 5;
/// A fit moving any figure by more than this share waits for the operator.
pub const LARGE: f64 = 0.30;
/// How far the fit may wander from the figures in use before the prior pulls, in the log of each.
pub const PRIOR: f64 = 0.30;
/// A fit no worse than the model in use by this much on the held-out segments (relative RMS) is taken.
const NO_WORSE: f64 = 0.001;
/// Too few segments to fit or check.
const MIN_SEGMENTS: usize = 8;

pub const FACTOR: &str = "nav.performance_factor";

/// The figures a full fit moves, by kind of vehicle.
pub fn full_keys(m: &Model) -> [&'static str; 3] {
    match &m.lift {
        Lift::Jet(_) => ["aero.cd0", "aero.k", "engine.flow_scale"],
        Lift::Helicopter(..) => ["rotor.flat_plate_m2", "rotor.induced_factor", FACTOR],
        Lift::Multirotor(..) => ["rotor.body_cda_m2", "rotor.figure_of_merit", FACTOR],
    }
}

/// The model with some of its figures replaced by fitted ones, after `flights` flights.
pub fn with_values(m: &Model, values: &BTreeMap<String, f64>, flights: u32) -> Result<Model, String> {
    let mut f = m.figures.clone();
    for (k, v) in values {
        match f.all.get_mut(k) {
            Some(slot) => *slot = (Figure::Num(*v), Source::Fitted),
            None => return Err(format!("{}: no figure {k} to fit", m.vehicle())),
        }
    }
    f.flights = flights;
    Model::from_figures(f)
}

/// A figure's value in the model.
pub fn value(m: &Model, key: &str) -> Option<f64> {
    m.figures.num(key).ok()
}

/// The reports of a flight cut into segments of [`SEGMENT_S`] or more, unbroken by silences and by refuelling.
pub fn segments(flight: &[Reported]) -> Vec<&[Reported]> {
    let mut out = Vec::new();
    let mut start = 0;
    for j in 1..flight.len() {
        let broken = flight[j].t_s - flight[j - 1].t_s > GAP_S || flight[j].share > flight[j - 1].share + 1e-6;
        if broken {
            start = j;
            continue;
        }
        if flight[j].t_s - flight[start].t_s >= SEGMENT_S {
            out.push(&flight[start..=j]);
            start = j;
        }
    }
    out
}

/// Share used over a segment as reported, and as the model predicts along it.
fn pair(m: &Model, seg: &[Reported]) -> (f64, f64) {
    (seg[0].share - seg[seg.len() - 1].share, along(m, seg))
}

/// A flight so far: the share it reported using, the share the model predicts along its track, and for how long.
/// Silences and refuelling are left out, as in the fit.
pub fn agreement(m: &Model, flight: &[Reported]) -> (f64, f64, f64) {
    segments(flight).iter().fold((0.0, 0.0, 0.0), |(o, p, t), seg| {
        let (obs, pred) = pair(m, seg);
        (o + obs, p + pred, t + seg[seg.len() - 1].t_s - seg[0].t_s)
    })
}

/// The relative RMS error of the model's predictions over these segments.
fn rms(m: &Model, segs: &[&[Reported]]) -> f64 {
    let errs: Vec<f64> = segs
        .iter()
        .map(|s| pair(m, s))
        .filter(|(obs, _)| *obs > 0.0)
        .map(|(obs, pred)| (pred - obs) / obs)
        .collect();
    if errs.is_empty() {
        return 0.0;
    }
    (errs.iter().map(|e| e * e).sum::<f64>() / errs.len() as f64).sqrt()
}

/// What a refit came to.
#[derive(Debug, Clone, PartialEq)]
pub struct Refit {
    /// Every fitted figure, by key: those it moved and those it held.
    pub values: BTreeMap<String, f64>,
    pub flights: u32,
    pub segments: usize,
    /// Relative RMS on the held-out segments: the model in use, and the fit.
    pub rms_before: f64,
    pub rms_after: f64,
    /// Figures it moves by more than [`LARGE`]: key, from, to. Such a fit waits for the operator.
    pub large: Vec<(String, f64, f64)>,
    /// Why it isn't to be taken, when it isn't: too little flown, or no better on the held-out segments.
    pub kept: Option<String>,
}

/// Solves a small system by Gaussian elimination with partial pivoting.
fn solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Option<Vec<f64>> {
    let n = b.len();
    for c in 0..n {
        let p = (c..n).max_by(|&i, &j| a[i][c].abs().total_cmp(&a[j][c].abs()))?;
        if a[p][c].abs() < 1e-300 {
            return None;
        }
        a.swap(c, p);
        b.swap(c, p);
        for r in c + 1..n {
            let f = a[r][c] / a[c][c];
            for k in c..n {
                a[r][k] -= f * a[c][k];
            }
            b[r] -= f * b[c];
        }
    }
    let mut x = vec![0.0; n];
    for r in (0..n).rev() {
        x[r] = (b[r] - (r + 1..n).map(|k| a[r][k] * x[k]).sum::<f64>()) / a[r][r];
    }
    Some(x)
}

/// The upper bound a figure may be fitted to: an efficiency or a figure of merit stays below one.
fn bounded(key: &str, v: f64) -> f64 {
    if key.ends_with("_eff") || key.ends_with("figure_of_merit") { v.min(0.99) } else { v }
}

/// Refits `current` (the model in use, fitted or not) from the flights logged, after `flights` flights in all.
pub fn refit(current: &Model, flights: &[Vec<Reported>], flight_count: u32) -> Refit {
    let segs: Vec<&[Reported]> = flights.iter().flat_map(|f| segments(f)).filter(|s| s[0].share > s[s.len() - 1].share).collect();
    let mut out = Refit {
        values: BTreeMap::new(),
        flights: flight_count,
        segments: segs.len(),
        rms_before: 0.0,
        rms_after: 0.0,
        large: Vec::new(),
        kept: None,
    };
    if segs.len() < MIN_SEGMENTS {
        let minutes: f64 = segs.iter().map(|s| s[s.len() - 1].t_s - s[0].t_s).sum::<f64>() / 60.0;
        out.kept = Some(format!("Too little flown to fit: {minutes:.0} min"));
        return out;
    }
    let (train, held): (Vec<(usize, &[Reported])>, Vec<(usize, &[Reported])>) =
        segs.iter().copied().enumerate().partition(|(i, _)| i % 4 != 3);
    let train: Vec<&[Reported]> = train.into_iter().map(|(_, s)| s).collect();
    let held: Vec<&[Reported]> = held.into_iter().map(|(_, s)| s).collect();

    // Where it starts: the figures in use. A full fit of the jet folds the factor into the fuel map's scale.
    let full = flights.len() >= FULL_FLIGHTS;
    let keys: Vec<&str> = if full { full_keys(current).to_vec() } else { vec![FACTOR] };
    let mut start: Vec<f64> = keys.iter().map(|k| value(current, k).unwrap_or(1.0)).collect();
    let mut fixed = BTreeMap::new();
    if full && !keys.contains(&FACTOR) {
        let f = value(current, FACTOR).unwrap_or(1.0);
        if let Some(i) = keys.iter().position(|k| *k == "engine.flow_scale") {
            start[i] *= f;
        }
        fixed.insert(FACTOR.to_string(), 1.0);
    }
    let model_at = |u: &[f64]| -> Option<Model> {
        let mut values = fixed.clone();
        for (k, (s, x)) in keys.iter().zip(start.iter().zip(u)) {
            values.insert(k.to_string(), bounded(k, s * x.exp()));
        }
        with_values(current, &values, flight_count).ok()
    };
    // Residuals: each training segment against its noise, then the prior on each figure.
    let observed: Vec<f64> = train.iter().map(|s| s[0].share - s[s.len() - 1].share).collect();
    let sigma: Vec<f64> = observed.iter().map(|o| 0.02 * o + 0.0005).collect();
    let residuals = |u: &[f64]| -> Option<Vec<f64>> {
        let m = model_at(u)?;
        let mut r: Vec<f64> = train.iter().zip(&observed).zip(&sigma).map(|((s, o), sg)| (along(&m, s) - o) / sg).collect();
        r.extend(u.iter().map(|x| x / PRIOR));
        Some(r)
    };
    let cost = |r: &[f64]| r.iter().map(|x| x * x).sum::<f64>();

    // Levenberg-Marquardt, the Jacobian by forward differences.
    let n = keys.len();
    let mut u = vec![0.0; n];
    let Some(mut r) = residuals(&u) else {
        out.kept = Some("The model can't be rebuilt from its figures".into());
        return out;
    };
    let mut c = cost(&r);
    let mut lambda = 1e-3;
    for _ in 0..40 {
        let h = 1e-5;
        let mut jac = vec![vec![0.0; r.len()]; n];
        for k in 0..n {
            let mut up = u.clone();
            up[k] += h;
            let Some(rk) = residuals(&up) else { break };
            for (j, (a, b)) in rk.iter().zip(&r).enumerate() {
                jac[k][j] = (a - b) / h;
            }
        }
        let jtj: Vec<Vec<f64>> = (0..n).map(|a| (0..n).map(|b| jac[a].iter().zip(&jac[b]).map(|(x, y)| x * y).sum()).collect()).collect();
        let jtr: Vec<f64> = (0..n).map(|a| -jac[a].iter().zip(&r).map(|(x, y)| x * y).sum::<f64>()).collect();
        let mut stepped = false;
        for _ in 0..8 {
            let mut a = jtj.clone();
            for (k, row) in a.iter_mut().enumerate() {
                row[k] += lambda * jtj[k][k].max(1e-12);
            }
            let Some(d) = solve(a, jtr.clone()) else { break };
            let next: Vec<f64> = u.iter().zip(&d).map(|(x, dx)| x + dx.clamp(-0.5, 0.5)).collect();
            if let Some(rn) = residuals(&next) {
                let cn = cost(&rn);
                if cn < c {
                    let small = d.iter().all(|x| x.abs() < 1e-7) || (c - cn) < 1e-12 * c.max(1e-300);
                    u = next;
                    r = rn;
                    c = cn;
                    lambda = (lambda / 10.0).max(1e-9);
                    stepped = !small;
                    break;
                }
            }
            lambda *= 10.0;
        }
        if !stepped {
            break;
        }
    }
    let Some(fitted) = model_at(&u) else {
        out.kept = Some("The fitted model can't be built".into());
        return out;
    };
    for k in keys.iter().copied().chain(fixed.keys().map(|k| k.as_str())) {
        if let Some(v) = value(&fitted, k) {
            out.values.insert(k.to_string(), v);
        }
    }
    out.rms_before = rms(current, &held);
    out.rms_after = rms(&fitted, &held);
    if out.rms_after > out.rms_before + NO_WORSE {
        out.kept = Some(format!(
            "No better on held-out legs: {:.1}% against {:.1}%",
            out.rms_after * 100.0,
            out.rms_before * 100.0
        ));
        return out;
    }
    let factor = value(current, FACTOR).unwrap_or(1.0);
    for (k, v) in &out.values {
        // The jet's factor folded into its scale moves neither: the scale is judged against both together.
        if fixed.contains_key(k) {
            continue;
        }
        let from = value(current, k).unwrap_or(*v) * if fixed.contains_key(FACTOR) && k == "engine.flow_scale" { factor } else { 1.0 };
        if from != 0.0 && (v / from - 1.0).abs() > LARGE {
            out.large.push((k.clone(), from, *v));
        }
    }
    out
}

#[cfg(test)]
mod tests;
