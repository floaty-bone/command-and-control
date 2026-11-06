//! What a vehicle burns where it flies (ROUTE_PLANNING_PLAN.md step 2.3): the share of its usable fuel or charge a
//! second, at any point it reports, from [`Model::point`]. The refit compares this with what an asset reported using,
//! and the simulator burns by the same, through a table of it ([`BurnTable`]), so the simulator and the node agree.
//!
//! A vehicle flies where its model may not: the demo's rotorcraft cruise above their placeholder ceilings, and a
//! team's orbit may slow a jet below its minimum. Such a point is worked out at the nearest the model flies: its
//! height at the ceiling, its airspeed and climb within limits, and, where even that is refused, level and then at
//! full power. Both sides clamp the same way, so they still agree.

use super::air::{self, Air, G};
use super::tables::model_hash;
use super::{Lift, Model, State};

/// Where and how it flies at one moment, as an asset reports it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Condition {
    /// Metres above mean sea level.
    pub alt_m: f64,
    /// The day's temperature off the standard there, K.
    pub temp_dev_k: f64,
    /// True airspeed; 0 is a hover.
    pub airspeed_mps: f64,
    /// Climbing positive.
    pub vs_mps: f64,
}

/// Below this it is hovering.
const HOVER_MPS: f64 = 0.5;

/// The air the model works the point out in: at its ceiling when above it, never below sea level.
fn air_for(m: &Model, c: &Condition) -> Air {
    air::isa_dev(c.alt_m.clamp(0.0, m.limits.ceiling_m), c.temp_dev_k)
}

/// The share of usable fuel or charge a second for a fuel flow (kg/h) or an electrical power (W).
fn share_of(m: &Model, s: &State, rate: f64, air: &Air) -> f64 {
    match &m.lift {
        Lift::Jet(j) => rate / 3600.0 / j.fuel_usable_kg.max(1e-9),
        Lift::Helicopter(_, b) | Lift::Multirotor(_, b) => b.share_per_s(s, rate, air.temp_c()),
    }
}

/// Fuel flow (kg/h) or electrical power (W) here: the point, or the nearest one the model flies.
pub fn rate_at(m: &Model, s: &State, c: &Condition) -> f64 {
    let a = air_for(m, c);
    let l = &m.limits;
    let vs = c.vs_mps.clamp(-l.descent_mps, l.climb_mps);
    if let Lift::Jet(j) = &m.lift {
        if c.airspeed_mps < HOVER_MPS {
            // On its engine: what holding its weight up takes, whether or not it has the margin for it.
            let thrust = (m.mass_kg(s) * G).min(j.thrust_available_n(&a, 0.0));
            return j.flow_kg_h(thrust, &a, 0.0) * m.nav.performance_factor;
        }
    }
    let v = if c.airspeed_mps < HOVER_MPS { 0.0 } else { c.airspeed_mps.clamp(l.airspeed_min_mps, l.airspeed_max_mps) };
    if let Ok(p) = m.point(s, &a, v, vs) {
        return p.rate;
    }
    if let Ok(p) = m.point(s, &a, v, 0.0) {
        return p.rate;
    }
    // Refused even level: past what the engine or the motors give. It flies on all it has.
    match &m.lift {
        Lift::Jet(j) => j.flow_kg_h(j.thrust_available_n(&a, v / a.sound_mps), &a, v / a.sound_mps) * m.nav.performance_factor,
        Lift::Helicopter(h, _) => h.power_peak_w * m.nav.performance_factor,
        Lift::Multirotor(r, _) => r.power_max_w * m.nav.performance_factor,
    }
}

/// The share of its usable fuel or charge it uses a second here (a jet's fuel, a pack's charge between the ends of
/// its window), for `s`'s fuel or charge and stores.
pub fn share_rate(m: &Model, s: &State, c: &Condition) -> f64 {
    let a = air_for(m, c);
    share_of(m, s, rate_at(m, s, c), &a)
}

/// One report from an asset: when, where and how it flew, and what it had left and carried.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Reported {
    /// Seconds, on any clock that only goes forward.
    pub t_s: f64,
    pub c: Condition,
    /// Share of its usable fuel or charge left, 0–1.
    pub share: f64,
    pub stores: u32,
}

/// The share it would use flying a reported track, report to report: each step at the mean of its two ends' rates
/// (trapezoids), each end at the fuel or charge it reported there.
pub fn along(m: &Model, track: &[Reported]) -> f64 {
    let rate = |r: &Reported| share_rate(m, &m.at_share(r.share, r.stores), &r.c);
    let mut used = 0.0;
    let mut last: Option<(f64, f64)> = None;
    for p in track {
        let r = rate(p);
        if let Some((t, r0)) = last {
            used += 0.5 * (r0 + r) * (p.t_s - t).max(0.0);
        }
        last = Some((p.t_s, r));
    }
    used
}

/// The simulator's table of what a vehicle burns (share of usable an hour), by fuel or charge left, stores carried,
/// the day's temperature, altitude, airspeed and climb. Read multilinearly; a point off its axes is held to their
/// ends, as [`share_rate`] holds it to the envelope.
#[derive(Debug, Clone, PartialEq)]
pub struct BurnTable {
    pub vehicle: String,
    /// The model's hash, as the planner's tables key on it.
    pub hash: u64,
    pub shares: Vec<f64>,
    pub stores: Vec<f64>,
    pub temp_devs_k: Vec<f64>,
    pub alts_m: Vec<f64>,
    /// A jet's begins with 0, its hover, then its minimum: between them it is held to `held_min_mps`.
    pub airspeeds_mps: Vec<f64>,
    /// The jet's minimum airspeed, which anything slower but a hover is held to; 0 for a rotorcraft.
    pub held_min_mps: f64,
    pub vs_mps: Vec<f64>,
    /// Share of usable fuel or charge an hour, the last axis fastest.
    pub rates: Vec<f64>,
}

fn axis(from: f64, to: f64, steps: usize) -> Vec<f64> {
    (0..=steps).map(|i| from + (to - from) * i as f64 / steps as f64).collect()
}

/// Where `x` falls on a rising axis: the lower index and the fraction to the next, held to its ends.
fn locate(axis: &[f64], x: f64) -> (usize, f64) {
    if axis.len() < 2 || x <= axis[0] {
        return (0, 0.0);
    }
    let last = axis.len() - 1;
    if x >= axis[last] {
        return (last - 1, 1.0);
    }
    let i = axis.partition_point(|&a| a <= x).saturating_sub(1).min(last - 1);
    (i, (x - axis[i]) / (axis[i + 1] - axis[i]))
}

impl BurnTable {
    pub fn build(m: &Model) -> BurnTable {
        let l = &m.limits;
        let jet = matches!(m.lift, Lift::Jet(_));
        // Mass is all a jet's fuel changes; a pack's charge also moves its voltage, steeply near empty.
        let shares = if jet { vec![0.0, 0.5, 1.0] } else { vec![0.0, 0.1, 0.25, 0.5, 0.75, 1.0] };
        let stores: Vec<f64> = if m.store.is_some() { vec![0.0, 1.0] } else { vec![0.0] };
        // A pack's capacity and resistance bend at 0 °C and −10 °C: every 5 K. A jet's burn is smooth in it.
        let temp_devs_k = if jet { vec![-20.0, 0.0, 20.0] } else { axis(-20.0, 20.0, 8) };
        let alts_m = axis(0.0, l.ceiling_m, (l.ceiling_m / 250.0).ceil().max(1.0) as usize);
        let airspeeds_mps = if jet {
            let mut v = vec![0.0];
            v.extend(axis(l.airspeed_min_mps, l.airspeed_max_mps, 22));
            v
        } else {
            axis(0.0, l.airspeed_max_mps, 20)
        };
        let vs_mps = vec![-l.descent_mps, -l.descent_mps / 2.0, 0.0, l.climb_mps / 2.0, l.climb_mps];
        let mut rates = Vec::with_capacity(
            shares.len() * stores.len() * temp_devs_k.len() * alts_m.len() * airspeeds_mps.len() * vs_mps.len(),
        );
        for &share in &shares {
            for &st in &stores {
                let s = m.at_share(share, st as u32);
                for &dev in &temp_devs_k {
                    for &alt in &alts_m {
                        for &v in &airspeeds_mps {
                            for &vs in &vs_mps {
                                let c = Condition { alt_m: alt, temp_dev_k: dev, airspeed_mps: v, vs_mps: vs };
                                rates.push(share_rate(m, &s, &c) * 3600.0);
                            }
                        }
                    }
                }
            }
        }
        BurnTable {
            vehicle: m.vehicle().to_string(),
            hash: model_hash(m),
            shares,
            stores,
            temp_devs_k,
            alts_m,
            airspeeds_mps,
            held_min_mps: if jet { l.airspeed_min_mps } else { 0.0 },
            vs_mps,
            rates,
        }
    }

    fn axes(&self) -> [&[f64]; 6] {
        [&self.shares, &self.stores, &self.temp_devs_k, &self.alts_m, &self.airspeeds_mps, &self.vs_mps]
    }

    /// Share of usable an hour, read as the simulator reads it.
    pub fn lookup(&self, share: f64, stores: u32, c: &Condition) -> f64 {
        // A jet between its hover and its minimum is held to its minimum, as the model holds it.
        let v = match (self.held_min_mps > 0.0, c.airspeed_mps < HOVER_MPS) {
            (true, true) => 0.0,
            (true, false) => c.airspeed_mps.max(self.held_min_mps),
            (false, _) => c.airspeed_mps,
        };
        let at = [share, stores as f64, c.temp_dev_k, c.alt_m, v, c.vs_mps];
        let axes = self.axes();
        let located: Vec<(usize, f64)> = axes.iter().zip(at).map(|(a, x)| locate(a, x)).collect();
        let mut strides = [1usize; 6];
        for k in (0..5).rev() {
            strides[k] = strides[k + 1] * axes[k + 1].len();
        }
        let mut sum = 0.0;
        for corner in 0..64u32 {
            let mut w = 1.0;
            let mut idx = 0;
            for k in 0..6 {
                let (i, f) = located[k];
                let up = corner >> k & 1 == 1;
                if axes[k].len() < 2 {
                    if up {
                        w = 0.0;
                    }
                    continue;
                }
                w *= if up { f } else { 1.0 - f };
                idx += (i + up as usize) * strides[k];
            }
            if w > 0.0 {
                sum += w * self.rates[idx];
            }
        }
        sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::perf::{Leg, Model, Wind, leg};

    #[test]
    fn the_burn_agrees_with_a_leg() {
        // Level at cruise: the share a leg uses is the burn's over its time.
        for (v, speed, alt) in [("delta-vtol", 56.6, 2000.0), ("helicopter", 26.0, 1000.0), ("quadcopter", 15.0, 500.0)] {
            let m = Model::builtin(v).unwrap();
            let s = m.at_share(0.8, 0);
            let flown = leg(&m, &s, &Leg { distance_m: 20_000.0, course_deg: 0.0, alt_from_m: alt, alt_to_m: alt }, &Wind::default(), None, speed).unwrap();
            let c = Condition { alt_m: alt, airspeed_mps: speed, ..Default::default() };
            let track: Vec<_> = (0..=(flown.time_s as usize)).map(|t| Reported { t_s: t as f64, c, share: 0.8, stores: 0 }).collect();
            let by_burn = along(&m, &track);
            let start = m.at_share(0.8, 0);
            let by_leg = match m.unit() {
                crate::perf::Unit::Kg => (start.fuel_kg - flown.end.fuel_kg) / m.at_share(1.0, 0).fuel_kg,
                crate::perf::Unit::Wh => {
                    let b = m.battery().unwrap();
                    (start.soc - flown.end.soc) / (b.soc_max - b.soc_min)
                }
            };
            let err = (by_burn - by_leg).abs() / by_leg;
            assert!(err < 0.03, "{v}: burn {by_burn:.5} leg {by_leg:.5} ({:.2}%)", err * 100.0);
        }
    }

    #[test]
    fn the_table_reads_back_the_model() {
        for v in ["delta-vtol", "helicopter", "quadcopter"] {
            let m = Model::builtin(v).unwrap();
            let t = BurnTable::build(&m);
            // On its axes it is exact; between them within a couple of per cent.
            let c = Condition { alt_m: t.alts_m[3], airspeed_mps: t.airspeeds_mps[5], ..Default::default() };
            let exact = share_rate(&m, &m.at_share(0.5, 0), &c) * 3600.0;
            assert!((t.lookup(0.5, 0, &c) - exact).abs() < 1e-9 * exact.max(1.0));
            let mut worst: f64 = 0.0;
            for k in 0..200 {
                let f = k as f64 / 200.0;
                let c = Condition {
                    alt_m: f * m.limits.ceiling_m,
                    temp_dev_k: 10.0 * (k as f64).sin(),
                    airspeed_mps: m.limits.airspeed_min_mps + (m.limits.airspeed_max_mps - m.limits.airspeed_min_mps) * (0.3 + 0.5 * (k as f64 * 0.37).cos().abs()),
                    vs_mps: if k % 3 == 0 { 2.0 } else { 0.0 },
                };
                let share = 0.2 + 0.7 * f;
                let exact = share_rate(&m, &m.at_share(share, 0), &c) * 3600.0;
                worst = worst.max((t.lookup(share, 0, &c) - exact).abs() / exact);
            }
            assert!(worst < 0.03, "{v}: worst {:.2}%", worst * 100.0);
        }
    }

    #[test]
    fn off_the_envelope_it_is_worked_out_at_the_nearest_point() {
        let m = Model::builtin("helicopter").unwrap();
        let s = m.at_share(0.7, 0);
        let at = |alt| share_rate(&m, &s, &Condition { alt_m: alt, airspeed_mps: 28.0, ..Default::default() });
        // Above its 3,000 m ceiling: the ceiling's figure.
        assert_eq!(at(4600.0), at(3000.0));
        // A jet slower than its minimum is held to it; a hover is its own.
        let j = Model::builtin("delta-vtol").unwrap();
        let js = j.at_share(0.5, 1);
        let jat = |v| share_rate(&j, &js, &Condition { alt_m: 1000.0, airspeed_mps: v, ..Default::default() });
        assert_eq!(jat(20.0), jat(j.limits.airspeed_min_mps));
        assert!(jat(0.0) > 2.0 * jat(56.6), "hover {} cruise {}", jat(0.0), jat(56.6));
    }
}
