//! Why a route is what it is (ROUTE_PLANNING_PLAN step 4.4): the limits it presses against. Its cost by term and
//! each point's why are `describe`'s; this adds the binding limits, any limit the route is at or within
//! `NEAR` of its value, with how far off it the route stays (in the setting's unit) and where.
//!
//! Walked at the compile's step along each leg: the ceiling, the terrain floor (`floor` or `terrain_clearance`,
//! whichever makes it there) and the airspeeds by leg; each keep-out's `zone_buffer` and each threat's
//! `threat_buffer` the route passes outside, by name and leg; the reserve at B and the longest flight with fuel
//! limits on; the exposure allowance under minimise.

use std::collections::{BTreeMap, BTreeSet};

use super::options::Described;
use super::plan::Request;
use super::{ExposureMode, Settings};
use crate::compile::Constraints;
use crate::geo::Sd;
use crate::settings::{self as table, Effective, Value};

/// Within this share of its value a limit binds.
pub const NEAR: f64 = 0.1;

/// A limit the route is at or near.
#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    pub setting: &'static str,
    /// The limit, in the setting's unit.
    pub value: f64,
    /// How far off it the route stays, in the same unit (negative past it).
    pub margin: f64,
    /// "at B", "legs 3–5", "SAM-1, leg 7", "en route".
    pub at: String,
}

/// "leg 7", "legs 3–5", "legs 2, 5–6, 9…".
pub fn legs(set: &BTreeSet<usize>) -> String {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for &l in set {
        match runs.last_mut() {
            Some(r) if r.1 + 1 == l => r.1 = l,
            _ => runs.push((l, l)),
        }
    }
    let one = |&(a, b): &(usize, usize)| if a == b { format!("{a}") } else { format!("{a}–{b}") };
    let mut s: Vec<String> = runs.iter().take(3).map(one).collect();
    if runs.len() > 3 {
        s.push("…".into());
    }
    let word = if set.len() == 1 { "leg" } else { "legs" };
    format!("{word} {}", s.join(", ").replace(", …", "…"))
}

/// The request's settings with the route's own over them.
fn settings_of(d: &Described, r: &Request) -> Effective {
    let mut e = r.settings.clone();
    for (k, v) in &d.settings {
        if let Some(s) = table::find(k) {
            e.insert(s.key, Value::Num(*v));
        }
    }
    e
}

fn num(e: &Effective, k: &str) -> Option<f64> {
    match e.get(k) {
        Some(Value::Num(n)) => Some(*n),
        _ => None,
    }
}

/// A limit's nearest approach and the legs within `NEAR` of it.
#[derive(Default)]
struct Near {
    value: f64,
    margin: f64,
    legs: BTreeSet<usize>,
}

impl Near {
    fn new(value: f64) -> Near {
        Near { value, margin: f64::INFINITY, legs: BTreeSet::new() }
    }

    fn see(&mut self, margin: f64, leg: usize) {
        self.margin = self.margin.min(margin);
        if margin <= NEAR * self.value.abs() {
            self.legs.insert(leg);
        }
    }

    fn binds(&self) -> bool {
        self.margin.is_finite() && self.margin <= NEAR * self.value.abs()
    }
}

/// The limits a described route binds on, against the compile it was searched in.
pub fn binding(d: &Described, c: &Constraints, r: &Request) -> Vec<Binding> {
    let p = &d.points;
    if p.len() < 2 {
        return Vec::new();
    }
    let e = settings_of(d, r);
    let s = Settings::from_settings(&e, r.model);
    let prm = &c.params;
    let mut out = Vec::new();
    let mut ceiling = Near::new(prm.ceiling);
    let mut floor = Near::new(prm.floor_agl);
    let mut clearance = Near::new(prm.terrain_clearance);
    let mut fast = Near::new(s.airspeed_max);
    let mut slow = Near::new(s.airspeed_min);
    // By volume: whether a threat, its nearest approach outside, the legs near it, and whether the route goes in.
    let mut vols: BTreeMap<u32, (bool, Near, bool)> = BTreeMap::new();
    for i in 0..p.len() - 1 {
        let (a, b) = (&p[i], &p[i + 1]);
        let leg = i + 1;
        if a.airspeed_mps > 0.0 {
            fast.see(s.airspeed_max - a.airspeed_mps, leg);
            if s.airspeed_min > 0.0 {
                slow.see(a.airspeed_mps - s.airspeed_min, leg);
            }
        }
        let (s0, s1) = (c.frame.to_sd(a.at), c.frame.to_sd(b.at));
        let n = ((s0.dist(s1) / c.step.max(1.0)).ceil() as usize).max(1);
        for k in 0..=n {
            let f = k as f64 / n as f64;
            let sd = Sd::new(s0.s + (s1.s - s0.s) * f, s0.d + (s1.d - s0.d) * f);
            let alt = a.alt_m + (b.alt_m - a.alt_m) * f;
            let t = a.t_ms + ((b.t_ms - a.t_ms) as f64 * f).round() as i64;
            ceiling.see(prm.ceiling - alt, leg);
            // The floor, past A and before B (where it may climb on the spot or land).
            let inner = (i > 0 || k > 0) && (i + 2 < p.len() || k < n);
            if let (Some(g), Some(fl)) = c.ground_and_floor(sd)
                && inner
                && alt >= fl - 1.0
            {
                if (fl - g - prm.floor_agl).abs() < 1.0 { floor.see(alt - fl, leg) } else { clearance.see(alt - fl, leg) }
            }
            for (v, threat, m) in c.clearances(sd, alt, t) {
                let value = if threat { prm.threat_buffer } else { prm.zone_buffer };
                let entry = vols.entry(v).or_insert_with(|| (threat, Near::new(value), false));
                if m < 0.0 {
                    entry.2 = true;
                } else {
                    entry.1.see(m, leg);
                }
            }
        }
    }
    let by_legs = |key: &'static str, n: &Near, out: &mut Vec<Binding>| {
        if n.value > 0.0 && n.binds() {
            out.push(Binding { setting: key, value: n.value, margin: n.margin.max(0.0), at: legs(&n.legs) });
        }
    };
    let fuel = table::fuel_on(&e);
    if fuel && let Some(v) = num(&e, "reserve_at_b").filter(|v| *v > 0.0) {
        let m = d.cost.reserve_at_b - v;
        if m <= NEAR * v {
            out.push(Binding { setting: "reserve_at_b", value: v, margin: m, at: "at B".into() });
        }
    }
    if fuel {
        let v = (c.window.to_ms - c.window.from_ms) as f64 / 60_000.0;
        let m = v - d.cost.time_s / 60.0;
        if v > 0.0 && m <= NEAR * v {
            out.push(Binding { setting: "max_flight_time", value: v, margin: m, at: "at B".into() });
        }
    }
    by_legs("ceiling", &ceiling, &mut out);
    by_legs("floor", &floor, &mut out);
    by_legs("terrain_clearance", &clearance, &mut out);
    by_legs("airspeed_max", &fast, &mut out);
    by_legs("airspeed_min", &slow, &mut out);
    for (v, (threat, n, inside)) in &vols {
        if *inside || n.value <= 0.0 || !n.binds() {
            continue;
        }
        let name = c.name(*v);
        let name = if name.is_empty() { c.vol_id(*v) } else { name };
        out.push(Binding {
            setting: if *threat { "threat_buffer" } else { "zone_buffer" },
            value: n.value,
            margin: n.margin.max(0.0),
            at: format!("{name}, {}", legs(&n.legs)),
        });
    }
    if s.exposure_mode == ExposureMode::Minimise && s.exposure_allowance_s > 0.0 {
        let m = s.exposure_allowance_s - d.cost.exposed_s;
        if m <= NEAR * s.exposure_allowance_s {
            out.push(Binding { setting: "exposure_allowance_s", value: s.exposure_allowance_s, margin: m, at: "en route".into() });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legs_are_said_as_runs() {
        let s = |v: &[usize]| legs(&v.iter().copied().collect());
        assert_eq!(s(&[7]), "leg 7");
        assert_eq!(s(&[3, 4, 5]), "legs 3–5");
        assert_eq!(s(&[2, 5, 6]), "legs 2, 5–6");
        assert_eq!(s(&[1, 3, 5, 7]), "legs 1, 3, 5…");
    }
}
