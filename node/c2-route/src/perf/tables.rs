//! The tables the search reads in its inner loop (ROUTE_PLANNING_PLAN.md step 2.2, survey E), worked out once per
//! model and kept by its hash:
//!
//! - the best airspeed by state, altitude, headwind and cost index: the speed that costs least per metre over the
//!   ground, fuel plus the cost index's price on time. With no cost index it is the tangent from the wind-shifted
//!   origin to the fuel-flow curve, so it rises into a headwind;
//! - the climb and descent schedule, band by band: the climb at the speed that costs least over cruising the same
//!   ground, at the most it can climb (thrust, power or its limit); the descent at the band's best-range speed, as
//!   steep as it may (an idle descent for the jet). Fuel, time and distance between any two heights are the
//!   differences of their sums from the ground, so they add across intermediate bands;
//! - a lower bound on the fuel or energy for a distance: the least any level flight costs at that state (any
//!   altitude to the ceiling, any temperature within 30 K of the standard, a tailwind of the most wind it may fly
//!   in), less a glide's free distance for the height it may lose. The search's heuristic until `reach` exists.
//!
//! Every figure comes from [`Model::point`], so the tables and [`leg`](super::leg) agree.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use super::air::{self, Air, G};
use super::figures::Figure;
use super::{Lift, Model, State, Unit};

/// Table axes. Altitudes every this many metres from sea level to the ceiling.
pub const ALT_STEP_M: f64 = 250.0;
/// Fuel or charge left, as shares.
pub const SHARES: [f64; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];
/// Headwind along the track, m/s (negative is a tailwind).
pub const HEADWINDS: [f64; 13] = [-30.0, -25.0, -20.0, -15.0, -10.0, -5.0, 0.0, 5.0, 10.0, 15.0, 20.0, 25.0, 30.0];
/// Cost indices, in minutes of the model's cruise burn a minute (`ci_unit`): the settings' range, denser near zero
/// where the presets sit.
pub const COST_INDICES: [f64; 9] = [0.0, 0.05, 0.1, 0.2, 0.3, 0.5, 1.0, 2.0, 5.0];
/// The day's departures from standard the lower bound allows for, K.
const DEVIATIONS: [f64; 5] = [-30.0, -15.0, 0.0, 15.0, 30.0];

/// Fuel (kg) or energy from the cells (Wh) a second, flying this point.
fn used_per_s(m: &Model, s: &State, air: &Air, airspeed: f64, vs: f64) -> Option<f64> {
    let p = m.point(s, air, airspeed, vs).ok()?;
    if let Lift::Helicopter(h, _) = &m.lift {
        // It climbs on its continuous power: its peak is for half a minute.
        if p.rate > h.power_continuous_w * m.nav.performance_factor + 1e-9 {
            return None;
        }
    }
    let per_s = match m.unit() {
        Unit::Kg => p.rate / 3600.0,
        Unit::Wh => m.battery()?.chemical_w(s, p.rate, air.temp_c())? / 3600.0,
    };
    (per_s.is_finite() && per_s >= 0.0).then_some(per_s)
}

/// The least it can burn a second anywhere it may fly (fuel kg or energy Wh): over every share, the tables'
/// altitudes, the day's temperatures, every airspeed it may fly (every 1 m/s), level or descending at its steepest.
/// Every second of a route costs at least this, so a route costing `c` flies no longer than `c` over it
/// (`search::plan::horizon`). A tenth is taken off for what falls between the samples; 0 where it can fly free.
pub fn least_per_s(m: &Model, alts: &[f64]) -> f64 {
    let mut least = f64::INFINITY;
    for &share in &SHARES {
        let s = m.at_share(share, 0);
        for &alt in alts {
            for &dev in &DEVIATIONS {
                let a = air::isa_dev(alt, dev);
                let mut v = slowest(m, &s, &a);
                while v <= m.limits.airspeed_max_mps + 1e-9 {
                    for vs in [0.0, -m.limits.descent_mps] {
                        if let Some(f) = used_per_s(m, &s, &a, v, vs) {
                            least = least.min(f);
                        }
                    }
                    v += 1.0;
                }
            }
        }
    }
    if least.is_finite() { 0.9 * least } else { 0.0 }
}

/// The slowest it may fly level here: its own minimum, a tenth above the stall.
fn slowest(m: &Model, s: &State, air: &Air) -> f64 {
    m.limits.airspeed_min_mps.max(m.stall_mps(s, air) * 1.1)
}

/// What a metre over the ground costs at `airspeed`, level into `headwind`, with time priced at `cost_index` a minute.
fn cost_per_m(m: &Model, s: &State, air: &Air, airspeed: f64, headwind: f64, cost_index: f64) -> Option<f64> {
    let gs = airspeed - headwind;
    if gs <= 0.5 {
        return None;
    }
    Some((used_per_s(m, s, air, airspeed, 0.0)? + cost_index / 60.0) / gs)
}

/// What a cost index of 1 is in the model's own unit, fuel (kg) or energy (Wh) a minute: what it burns a minute at its
/// best range speed, half full, at sea level on a standard day. The cost index is set in these, so 1 means a minute
/// is worth a minute of cruise to every vehicle, the jet's kilograms and the helicopter's watt-hours alike.
pub fn ci_unit(m: &Model) -> f64 {
    let s = m.at_share(0.5, 0);
    let a = air::at(0.0, None);
    best_speed(m, &s, &a, 0.0, 0.0)
        .and_then(|(v, _)| used_per_s(m, &s, &a, v, 0.0))
        .map(|per_s| per_s * 60.0)
        .filter(|u| u.is_finite() && *u > 0.0)
        .unwrap_or(1.0)
}

/// The airspeed (m/s) that costs least per metre over the ground, level, into `headwind` (m/s, negative a
/// tailwind), with time priced at `cost_index` (fuel or energy a minute), and that cost. A coarse scan across what
/// it may fly, then a golden-section search round the best. `None` where it can't make way level at all.
pub fn best_speed(m: &Model, s: &State, air: &Air, headwind: f64, cost_index: f64) -> Option<(f64, f64)> {
    let lo = slowest(m, s, air).max(headwind + 1.0).max(0.0);
    let hi = m.limits.airspeed_max_mps;
    if lo > hi {
        return None;
    }
    let f = |v: f64| cost_per_m(m, s, air, v, headwind, cost_index).unwrap_or(f64::INFINITY);
    let step = 1.0;
    let mut best = (lo, f(lo));
    let mut v = lo + step;
    while v <= hi + 1e-9 {
        let c = f(v);
        if c < best.1 {
            best = (v, c);
        }
        v += step;
    }
    if !best.1.is_finite() {
        return None;
    }
    let (mut a, mut b) = ((best.0 - step).max(lo), (best.0 + step).min(hi));
    const R: f64 = 0.618_033_988_749_895;
    let (mut x1, mut x2) = (b - R * (b - a), a + R * (b - a));
    let (mut f1, mut f2) = (f(x1), f(x2));
    for _ in 0..40 {
        if f1 <= f2 {
            b = x2;
            (x2, f2) = (x1, f1);
            x1 = b - R * (b - a);
            f1 = f(x1);
        } else {
            a = x1;
            (x1, f1) = (x2, f2);
            x2 = a + R * (b - a);
            f2 = f(x2);
        }
        if b - a < 1e-3 {
            break;
        }
    }
    let mid = 0.5 * (a + b);
    let fm = f(mid);
    Some(if fm <= best.1 { (mid, fm) } else { best })
}

/// The steepest climb (m/s) it can make at `airspeed`: what its thrust or power gives, no more than its limit.
fn climb_rate(m: &Model, s: &State, air: &Air, airspeed: f64) -> Option<f64> {
    used_per_s(m, s, air, airspeed, 0.0)?;
    let top = m.limits.climb_mps;
    if used_per_s(m, s, air, airspeed, top).is_some() {
        return Some(top);
    }
    let (mut lo, mut hi) = (0.0, top);
    for _ in 0..30 {
        let mid = 0.5 * (lo + hi);
        if used_per_s(m, s, air, airspeed, mid).is_some() {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo > 0.05).then_some(lo)
}

/// The steepest descent (m/s, positive) it may make at `airspeed`: its limit, or for the jet what idle allows.
fn descent_rate(m: &Model, s: &State, air: &Air, airspeed: f64) -> Option<f64> {
    used_per_s(m, s, air, airspeed, 0.0)?;
    let top = m.limits.descent_mps;
    if used_per_s(m, s, air, airspeed, -top).is_some() {
        return Some(top);
    }
    let (mut lo, mut hi) = (0.0, top);
    for _ in 0..30 {
        let mid = 0.5 * (lo + hi);
        if used_per_s(m, s, air, airspeed, -mid).is_some() {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo > 0.05).then_some(lo)
}

/// One band of a climb or descent, flown in still air in the standard atmosphere: the speed and rate it is flown
/// at, and what it takes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Segment {
    pub airspeed_mps: f64,
    /// Climb or descent rate, m/s, positive either way.
    pub rate_mps: f64,
    pub time_s: f64,
    pub distance_m: f64,
    /// Fuel (kg) or energy from the cells (Wh).
    pub used: f64,
}

impl Segment {
    fn add(&mut self, o: &Segment) {
        self.time_s += o.time_s;
        self.distance_m += o.distance_m;
        self.used += o.used;
    }
}

/// A climb through the band from `lo` to `hi`: at the speed whose fuel or energy, less what cruising the same
/// ground would have cost, is least per metre gained.
fn climb_band(m: &Model, s: &State, lo: f64, hi: f64) -> Option<Segment> {
    let a = air::at(0.5 * (lo + hi), None);
    let cruise = best_speed(m, s, &a, 0.0, 0.0).map_or(0.0, |b| b.1);
    let mut best: Option<(f64, Segment)> = None;
    let v_lo = slowest(m, s, &a);
    let mut v = v_lo;
    while v <= m.limits.airspeed_max_mps + 1e-9 {
        if let Some(vs) = climb_rate(m, s, &a, v)
            && let Some(per_s) = used_per_s(m, s, &a, v, vs)
        {
            let extra = (per_s - v * cruise) / vs;
            if best.is_none_or(|(e, _)| extra < e) {
                let time = (hi - lo) / vs;
                best = Some((extra, Segment { airspeed_mps: v, rate_mps: vs, time_s: time, distance_m: v * time, used: per_s * time }));
            }
        }
        v += 1.0;
    }
    best.map(|b| b.1)
}

/// A descent through the band from `hi` to `lo` at the band's best-range speed, as steep as it may.
fn descent_band(m: &Model, s: &State, lo: f64, hi: f64) -> Option<Segment> {
    let a = air::at(0.5 * (lo + hi), None);
    let (v, _) = best_speed(m, s, &a, 0.0, 0.0)?;
    let vs = descent_rate(m, s, &a, v)?;
    let per_s = used_per_s(m, s, &a, v, -vs)?;
    let time = (hi - lo) / vs;
    Some(Segment { airspeed_mps: v, rate_mps: vs, time_s: time, distance_m: v * time, used: per_s * time })
}

/// The model's hash: every figure and its value, so a changed file makes new tables.
pub fn model_hash(m: &Model) -> u64 {
    let mut h = DefaultHasher::new();
    m.figures.vehicle.hash(&mut h);
    m.figures.kind.hash(&mut h);
    for (k, (f, _)) in &m.figures.all {
        k.hash(&mut h);
        match f {
            Figure::Num(x) => x.to_bits().hash(&mut h),
            Figure::List(xs) => xs.iter().for_each(|x| x.to_bits().hash(&mut h)),
            Figure::Text(t) => t.hash(&mut h),
        }
    }
    h.finish()
}

/// One model's tables. Indexed by stores carried (0 to what it can carry), then share of fuel or charge
/// ([`SHARES`]), then altitude (every [`ALT_STEP_M`] to the ceiling).
#[derive(Debug, Clone)]
pub struct Tables {
    pub vehicle: String,
    pub hash: u64,
    pub alts: Vec<f64>,
    pub stores: u32,
    /// [stores][share][alt][headwind][cost index]: the best airspeed, NaN where it can't fly level.
    speed: Vec<f64>,
    /// [stores][share][band]: the climb and descent through each band, bottom first.
    climb: Vec<Option<Segment>>,
    descent: Vec<Option<Segment>>,
    /// [share]: the least a metre costs at that share with nothing carried, anywhere it may fly.
    floor_per_m: Vec<f64>,
    /// Metres of free distance for each metre of height it loses, at best.
    pub glide_ratio: f64,
    /// A cost index of 1 in the model's unit a minute ([`ci_unit`]).
    pub ci_unit: f64,
}

/// Where `x` falls along `axis`: the cell's lower index and the share of the way to the next.
fn locate(axis: &[f64], x: f64) -> (usize, f64) {
    if axis.len() < 2 || x <= axis[0] {
        return (0, 0.0);
    }
    let last = axis.len() - 1;
    if x >= axis[last] {
        return (last - 1, 1.0);
    }
    let i = axis.iter().position(|a| *a > x).unwrap_or(last) - 1;
    (i, (x - axis[i]) / (axis[i + 1] - axis[i]))
}

impl Tables {
    /// Work the tables out for a model: a second or so for the jet.
    pub fn build(m: &Model) -> Tables {
        let ceiling = m.limits.ceiling_m;
        let n = (ceiling / ALT_STEP_M).floor() as usize;
        let mut alts: Vec<f64> = (0..=n).map(|i| i as f64 * ALT_STEP_M).collect();
        if ceiling - alts[n] > 1.0 {
            alts.push(ceiling);
        }
        let carried = if m.store.is_some() { 1 } else { 0 };
        let unit = ci_unit(m);
        let mut speed = Vec::new();
        let mut climb = Vec::new();
        let mut descent = Vec::new();
        for stores in 0..=carried {
            for &share in &SHARES {
                let s = m.at_share(share, stores);
                for &alt in &alts {
                    let a = air::at(alt, None);
                    for &h in &HEADWINDS {
                        for &ci in &COST_INDICES {
                            speed.push(best_speed(m, &s, &a, h, ci * unit).map_or(f64::NAN, |b| b.0));
                        }
                    }
                }
                for w in alts.windows(2) {
                    climb.push(climb_band(m, &s, w[0], w[1]));
                    descent.push(descent_band(m, &s, w[0], w[1]));
                }
            }
        }
        // The least a metre costs, at each share with nothing carried: any altitude, any day, the most tailwind it
        // may fly in.
        let tail = -m.limits.wind_mps;
        let floor_per_m = SHARES
            .iter()
            .map(|&share| {
                let s = m.at_share(share, 0);
                let mut least = f64::INFINITY;
                for &alt in &alts {
                    for &dev in &DEVIATIONS {
                        if let Some((_, c)) = best_speed(m, &s, &air::isa_dev(alt, dev), tail, 0.0) {
                            least = least.min(c);
                        }
                    }
                }
                least
            })
            .collect();
        Tables {
            vehicle: m.vehicle().to_string(),
            hash: model_hash(m),
            alts,
            stores: carried,
            speed,
            climb,
            descent,
            floor_per_m,
            glide_ratio: glide_ratio(m),
            ci_unit: unit,
        }
    }

    fn per_state(&self) -> usize {
        self.alts.len() * HEADWINDS.len() * COST_INDICES.len()
    }

    fn speed_at(&self, stores: usize, share: usize, alt: usize, wind: usize, ci: usize) -> f64 {
        let i = (stores * SHARES.len() + share) * self.per_state()
            + (alt * HEADWINDS.len() + wind) * COST_INDICES.len()
            + ci;
        self.speed[i]
    }

    /// The best airspeed from the table, interpolated across share, altitude, headwind and cost index (in the model's
    /// unit a minute, as [`best_speed`] takes it); `None`
    /// where a corner of its cell can't fly level (then [`best_speed`] answers exactly).
    pub fn best_speed(&self, m: &Model, s: &State, alt_m: f64, headwind: f64, cost_index: f64) -> Option<f64> {
        let stores = (s.stores.min(self.stores)) as usize;
        let (si, sf) = locate(&SHARES, share_of(m, s));
        let (ai, af) = locate(&self.alts, alt_m);
        let (wi, wf) = locate(&HEADWINDS, headwind);
        let (ci, cf) = locate(&COST_INDICES, cost_index / self.ci_unit);
        let mut v = 0.0;
        for corner in 0..16 {
            let pick = |bit: usize, f: f64| if corner & bit != 0 { (1, f) } else { (0, 1.0 - f) };
            let (ds, ws) = pick(1, sf);
            let (da, wa) = pick(2, af);
            let (dw, ww) = pick(4, wf);
            let (dc, wc) = pick(8, cf);
            let weight = ws * wa * ww * wc;
            if weight == 0.0 {
                continue;
            }
            let x = self.speed_at(stores, si + ds, ai + da, wi + dw, ci + dc);
            if x.is_nan() {
                return None;
            }
            v += weight * x;
        }
        Some(v)
    }

    fn band_sums(&self, bands: &[Option<Segment>], m: &Model, s: &State, alt_m: f64) -> Option<Segment> {
        let stores = s.stores.min(self.stores) as usize;
        let nb = self.alts.len() - 1;
        let (si, sf) = locate(&SHARES, share_of(m, s));
        let alt = alt_m.clamp(0.0, *self.alts.last()?);
        let (ai, af) = locate(&self.alts, alt);
        let mut out = Segment::default();
        for (k, w) in [(si, 1.0 - sf), (si + 1, sf)] {
            if w == 0.0 {
                continue;
            }
            let row = &bands[(stores * SHARES.len() + k) * nb..][..nb];
            let mut sum = Segment::default();
            for b in row.iter().take(ai) {
                sum.add(&(*b)?);
            }
            if af > 0.0 {
                let b = row[ai]?;
                sum.add(&Segment { time_s: b.time_s * af, distance_m: b.distance_m * af, used: b.used * af, ..b });
            }
            out.time_s += w * sum.time_s;
            out.distance_m += w * sum.distance_m;
            out.used += w * sum.used;
        }
        Some(out)
    }

    /// A climb from `from` to `to` (m MSL) by the schedule, at the state it starts in: its time, distance and
    /// fuel or energy. `None` where some band of it can't be climbed.
    pub fn climb(&self, m: &Model, s: &State, from: f64, to: f64) -> Option<Segment> {
        self.between(&self.climb, m, s, from, to)
    }

    /// A descent from `from` down to `to` by the schedule.
    pub fn descent(&self, m: &Model, s: &State, from: f64, to: f64) -> Option<Segment> {
        self.between(&self.descent, m, s, to, from)
    }

    fn between(&self, bands: &[Option<Segment>], m: &Model, s: &State, lo: f64, hi: f64) -> Option<Segment> {
        let top = self.band_sums(bands, m, s, hi)?;
        let bottom = self.band_sums(bands, m, s, lo)?;
        Some(Segment {
            airspeed_mps: 0.0,
            rate_mps: 0.0,
            time_s: (top.time_s - bottom.time_s).max(0.0),
            distance_m: (top.distance_m - bottom.distance_m).max(0.0),
            used: (top.used - bottom.used).max(0.0),
        })
    }

    /// The climb and descent schedule at a state, band by band, bottom first: for the inspector and the agent.
    pub fn schedule(&self, m: &Model, s: &State) -> Vec<(f64, Option<Segment>, Option<Segment>)> {
        let stores = s.stores.min(self.stores) as usize;
        let nb = self.alts.len() - 1;
        let (si, sf) = locate(&SHARES, share_of(m, s));
        let k = if sf > 0.5 { si + 1 } else { si };
        let at = (stores * SHARES.len() + k) * nb;
        (0..nb).map(|b| (self.alts[b], self.climb[at + b], self.descent[at + b])).collect()
    }

    /// The least fuel (kg) or energy (Wh) any route `distance_m` long over the ground could take from `start`,
    /// where it may lose `drop_m` of height on the way: never more than a route flown through [`leg`](super::leg)
    /// takes, so the search may use it as its heuristic. Hover and transitions are not counted.
    pub fn lower_bound(&self, m: &Model, start: &State, distance_m: f64, drop_m: f64) -> f64 {
        let mut left = (distance_m - drop_m.max(0.0) * self.glide_ratio).max(0.0);
        // The least a metre costs at any share at or below this one: a lighter jet only costs less.
        let floor = |share: f64| -> f64 {
            SHARES
                .iter()
                .zip(&self.floor_per_m)
                .filter(|(s, _)| m.unit() == Unit::Wh || **s <= share + 1e-9)
                .map(|(_, c)| *c)
                .fold(f64::INFINITY, f64::min)
        };
        if m.unit() == Unit::Wh {
            let c = floor(1.0);
            return if c.is_finite() { c * left } else { 0.0 };
        }
        // The jet gets lighter as it burns: integrate kilometre by kilometre.
        let mut s = *start;
        let mut used = 0.0;
        while left > 0.0 {
            let d = left.min(1000.0);
            let c = floor(share_of(m, &s));
            if !c.is_finite() {
                break;
            }
            used += c * d;
            s.fuel_kg -= c * d;
            left -= d;
        }
        used
    }
}

/// The first line of a tables file, before the vehicle and hash.
const MAGIC: &str = "c2-route tables 2";

fn hex(xs: impl IntoIterator<Item = f64>) -> String {
    xs.into_iter().map(|x| format!("{:x}", x.to_bits())).collect::<Vec<_>>().join(" ")
}

fn unhex(line: &str) -> Option<Vec<f64>> {
    line.split_whitespace().map(|w| u64::from_str_radix(w, 16).ok().map(f64::from_bits)).collect()
}

fn bands_text(bands: &[Option<Segment>]) -> String {
    bands
        .iter()
        .map(|b| match b {
            Some(b) => hex([b.airspeed_mps, b.rate_mps, b.time_s, b.distance_m, b.used]),
            None => "-".into(),
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn bands_from(line: &str) -> Option<Vec<Option<Segment>>> {
    line.split(',')
        .map(|b| match b {
            "-" => Some(None),
            b => match unhex(b)?.as_slice() {
                [a, r, t, d, u] => Some(Some(Segment { airspeed_mps: *a, rate_mps: *r, time_s: *t, distance_m: *d, used: *u })),
                _ => None,
            },
        })
        .collect()
}

impl Tables {
    /// The tables as text, every number exact: what is kept on disk.
    pub fn to_text(&self) -> String {
        [
            format!("{MAGIC} {} {:016x} {}", self.vehicle, self.hash, self.stores),
            hex([self.glide_ratio, self.ci_unit]),
            hex(self.alts.iter().copied()),
            hex(self.speed.iter().copied()),
            bands_text(&self.climb),
            bands_text(&self.descent),
            hex(self.floor_per_m.iter().copied()),
        ]
        .join("\n")
            + "\n"
    }

    /// Tables read back from [`to_text`](Tables::to_text), if whole and for the same table axes.
    pub fn from_text(text: &str) -> Option<Tables> {
        let mut lines = text.lines();
        let head = lines.next()?.strip_prefix(MAGIC)?.split_whitespace().collect::<Vec<_>>();
        let [vehicle, hash, stores] = head.as_slice() else {
            return None;
        };
        let [glide_ratio, ci_unit] = unhex(lines.next()?)?[..] else {
            return None;
        };
        let alts = unhex(lines.next()?)?;
        let t = Tables {
            vehicle: vehicle.to_string(),
            hash: u64::from_str_radix(hash, 16).ok()?,
            stores: stores.parse().ok()?,
            glide_ratio,
            ci_unit,
            speed: unhex(lines.next()?)?,
            climb: bands_from(lines.next()?)?,
            descent: bands_from(lines.next()?)?,
            floor_per_m: unhex(lines.next()?)?,
            alts,
        };
        let states = (t.stores as usize + 1) * SHARES.len();
        let bands = t.alts.len().checked_sub(1)?;
        (t.alts.len() >= 2
            && t.speed.len() == states * t.per_state()
            && t.climb.len() == states * bands
            && t.descent.len() == states * bands
            && t.floor_per_m.len() == SHARES.len())
        .then_some(t)
    }

    /// The model's tables from `dir` when they were made for this model, else worked out and kept there (written
    /// beside and renamed, so two nodes sharing the folder never read half a file).
    pub fn load_or_build(m: &Model, dir: Option<&std::path::Path>) -> Tables {
        let hash = model_hash(m);
        let Some(dir) = dir else {
            return Tables::build(m);
        };
        let path = dir.join(format!("{}-{hash:016x}.tables", m.vehicle()));
        if let Some(t) = std::fs::read_to_string(&path).ok().and_then(|s| Tables::from_text(&s))
            && t.hash == hash
        {
            return t;
        }
        let t = Tables::build(m);
        let tmp = path.with_extension(format!("tables.{}", std::process::id()));
        if std::fs::create_dir_all(dir).is_ok() && std::fs::write(&tmp, t.to_text()).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
        t
    }
}

/// The share of its fuel or usable charge a state has left.
pub fn share_of(m: &Model, s: &State) -> f64 {
    match &m.lift {
        Lift::Jet(j) => (s.fuel_kg / j.fuel_usable_kg).clamp(0.0, 1.0),
        Lift::Helicopter(_, b) | Lift::Multirotor(_, b) => ((s.soc - b.soc_min) / (b.soc_max - b.soc_min)).clamp(0.0, 1.0),
    }
}

/// The most free distance a metre of lost height can buy. The jet: its clean wing's best lift to drag. A
/// rotorcraft: twice its best weight-times-speed over power, generous so the bound stays below any route. Both
/// with the most tailwind it may fly in over its slowest speed.
fn glide_ratio(m: &Model) -> f64 {
    let tail = m.limits.wind_mps;
    match &m.lift {
        Lift::Jet(j) => {
            let ld = 0.5 / (j.cd0 * j.k).sqrt();
            ld * (1.0 + tail / m.limits.airspeed_min_mps.max(1.0))
        }
        _ => {
            let s = m.at_share(1.0, 0);
            let a = air::at(0.0, None);
            let w = m.mass_kg(&s) * G;
            let mut best: f64 = 0.0;
            let mut v = 1.0;
            while v <= m.limits.airspeed_max_mps {
                if let Ok(p) = m.point(&s, &a, v, 0.0) {
                    best = best.max(w * (v + tail) / p.rate);
                }
                v += 1.0;
            }
            2.0 * best
        }
    }
}

/// Specific range against altitude at a state, in still air in the standard atmosphere: every [`ALT_STEP_M`] from
/// sea level to the ceiling, each with its best-range airspeed and how far a unit of fuel or energy takes it (m).
/// The inspector's chart.
pub fn range_by_altitude(m: &Model, s: &State) -> Vec<(f64, f64, f64)> {
    let ceiling = m.limits.ceiling_m;
    let mut out = Vec::new();
    let mut alt: f64 = 0.0;
    loop {
        let h = alt.min(ceiling);
        if let Some((v, c)) = best_speed(m, s, &air::at(h, None), 0.0, 0.0) {
            out.push((h, if c > 0.0 { 1.0 / c } else { 0.0 }, v));
        }
        if h >= ceiling {
            break;
        }
        alt += ALT_STEP_M;
    }
    out
}

#[cfg(test)]
mod tests;
