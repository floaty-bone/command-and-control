//! The 4D route check (ROUTE_PLANNING_PLAN step 3.4): a route walked ahead, a sample at a time, at the time the
//! asset will be at each sample. Times and fuel come from flying it through the wind (`perf::leg` at each point's
//! airspeed), so a leg into a headwind is checked at its later time. At each sample it meets:
//!
//! - **The compiled constraints** (`compile`, built without the models): zones in their windows, the briefing, storm
//!   cells, the terrain floor and the ceiling, as hard limits; threats as exposure.
//! - **Every forecast model held**, read for wind, gust, icing and turbulence and priced as the mean plus
//!   `model_risk` × half the spread between them. When two models fall either side of a limit, the line names both.
//! - **Its fuel or charge**, against `reserve_at_b` at the end.
//!
//! What it finds is a hard limit (never flown past: a new order meeting one is refused) or a caution (said, never
//! refusing). A limit only refuses on a figure someone stands behind: one that comes from a placeholder vehicle model
//! cautions, as fuel from a placeholder model does, and so does anything read from a forecast past its validity.
//! Exposure to a threat cautions: accepting it is the person's who gave the order.

use crate::compile::{ice_of_index, turb_of_edr, Block, Constraints, Here, Weather, What, Wx};
use crate::geo::{bearing_deg, destination, distance_m, LatLon};
use crate::perf::{self, Leg, Model, State, Wind};
use crate::reach::Winds;

/// Weather is read no further apart than this along the route, metres: the finest model a node holds is 3 km.
pub const WEATHER_EVERY_M: f64 = 1_000.0;

/// One point of the route: where, how high (m MSL) and at what airspeed it is flown to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Waypoint {
    pub at: LatLon,
    pub alt_m: f64,
    pub airspeed_mps: f64,
}

/// One forecast model held: its name, how old its run is, and whether that is past its validity.
pub struct Forecast<'a> {
    pub name: String,
    pub wx: &'a dyn Weather,
    pub age_h: f64,
    pub stale: bool,
}

/// A limit, and whether it can refuse: a figure someone gave (an order's setting, the day's limits, a measured
/// vehicle figure) can; a placeholder vehicle figure can't.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limit {
    pub value: f64,
    pub hard: bool,
}

impl Limit {
    /// The tighter of a vehicle's figure and those given (0 or less is none given).
    pub fn of(vehicle: f64, vehicle_trusted: bool, given: &[f64]) -> Limit {
        let set = given.iter().copied().filter(|&g| g > 0.0).fold(f64::INFINITY, f64::min);
        if set < vehicle {
            Limit { value: set, hard: true }
        } else {
            Limit { value: vehicle, hard: vehicle_trusted }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    pub wind: Limit,
    pub gust: Limit,
    pub ceiling: Limit,
    /// On the icing and turbulence scales of `compile`.
    pub icing: Limit,
    pub turbulence: Limit,
}

/// Everything a route is walked through.
pub struct Walk<'a> {
    /// Built without the models (`Inputs.weather` None): weather is the walk's own, with values.
    pub constraints: &'a Constraints,
    pub model: &'a Model,
    pub start: State,
    /// The wind it is timed through: the first model held, or calm.
    pub winds: &'a dyn Winds,
    pub forecasts: &'a [Forecast<'a>],
    pub model_risk: f64,
    /// Share of a full load, 0–1.
    pub reserve_at_b: f64,
    pub limits: Limits,
    /// Whether fuel figures may refuse: no figure of the model is a placeholder.
    pub fuel_trusted: bool,
}

/// One thing met.
#[derive(Debug, Clone, PartialEq)]
pub struct Finding {
    pub id: String,
    pub hard: bool,
    pub what: String,
    pub detail: String,
    pub at: LatLon,
    pub alt_m: f64,
    pub t_ms: i64,
    /// Metres along the route from its first point.
    pub along_m: f64,
}

/// A sample along the route, as flown.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Sample {
    at: LatLon,
    alt: f64,
    t: i64,
    along: f64,
}

/// Whole metres with a thousands comma: "5,300".
pub fn grouped(m: f64) -> String {
    let s = (m.round() as i64).abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if m < -0.5 { format!("-{out}") } else { out }
}

/// "now", "in 40 min", "in 1 h 05 min".
pub fn in_time(ms: i64) -> String {
    let min = (ms as f64 / 60_000.0).round() as i64;
    match min {
        m if m < 1 => "now".into(),
        m if m < 60 => format!("in {m} min"),
        m => format!("in {} h {:02} min", m / 60, m % 60),
    }
}

/// "here", "800 m ahead", "4.2 km ahead", "12 km ahead".
pub fn ahead(m: f64) -> String {
    if m < 300.0 { "here".into() } else { format!("{} ahead", length(m)) }
}

/// "800 m", "4.2 km", "12 km".
fn length(m: f64) -> String {
    match m {
        m if m < 1_000.0 => format!("{:.0} m", (m / 100.0).round() * 100.0),
        m if m < 10_000.0 => format!("{:.1} km", m / 1000.0),
        m => format!("{:.0} km", m / 1000.0),
    }
}

/// "3 min", "40 s".
fn duration(s: f64) -> String {
    if s < 60.0 { format!("{:.0} s", s.max(1.0)) } else { format!("{:.0} min", s / 60.0) }
}

/// "14:00Z": a time of day in UTC.
fn hhmm(ms: i64) -> String {
    let secs = ms.div_euclid(1000);
    format!("{:02}:{:02}Z", secs.rem_euclid(86_400) / 3600, secs.rem_euclid(3600) / 60)
}

/// The window a zone is active in at `t`, said: "active 14:00–16:30Z", "active until 16:30Z", "active from 14:00Z".
fn window_at(windows: &[(i64, i64)], t: i64) -> Option<String> {
    let &(a, b) = windows.iter().find(|&&(a, b)| (a == 0 || t >= a) && (b == 0 || t < b))?;
    match (a, b) {
        (0, 0) => None,
        (0, b) => Some(format!("active until {}", hhmm(b))),
        (a, 0) => Some(format!("active from {}", hhmm(a))),
        (a, b) => Some(format!("active {}–{}", hhmm(a), hhmm(b))),
    }
}

/// Where and when, as a detail starts: "1,200 m · in 40 min · 12 km ahead".
fn place(s: &Sample, now: i64, with_alt: bool) -> Vec<String> {
    let mut out = Vec::new();
    if with_alt {
        out.push(format!("{} m", grouped(s.alt)));
    }
    out.push(in_time(s.t - now));
    out.push(ahead(s.along));
    out
}

fn finding(id: impl Into<String>, hard: bool, what: impl Into<String>, parts: Vec<String>, s: &Sample) -> Finding {
    Finding {
        id: id.into(),
        hard,
        what: what.into(),
        detail: parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(" · "),
        at: s.at,
        alt_m: s.alt,
        t_ms: s.t,
        along_m: s.along,
    }
}

/// A value read from every model held that gave one, and priced.
#[derive(Debug, Clone, Default, PartialEq)]
struct Read {
    /// (model, value).
    each: Vec<(usize, f64)>,
    priced: f64,
}

/// The mean plus `risk` × half the spread; one model's value as it is.
fn price(each: Vec<(usize, f64)>, risk: f64) -> Option<Read> {
    let priced = match each.as_slice() {
        [] => return None,
        [(_, v)] => *v,
        many => {
            let n = many.len() as f64;
            let mean = many.iter().map(|x| x.1).sum::<f64>() / n;
            let lo = many.iter().map(|x| x.1).fold(f64::INFINITY, f64::min);
            let hi = many.iter().map(|x| x.1).fold(f64::NEG_INFINITY, f64::max);
            mean + risk * (hi - lo) / 2.0
        }
    };
    Some(Read { each, priced })
}

/// The first breach of one weather limit, and the worst along the route.
struct Breach {
    first: Sample,
    read: Read,
    worst: f64,
}

/// Flies a piece of the route through the wind: its time, the state after, and whether fuel or charge ran out. Where
/// the model won't fly it otherwise (past its wind, which the weather says; outside its temperature), it is burnt as
/// calm; where it can't be flown at all, timed at its airspeed and the state kept.
fn fly(w: &Walk, s: &State, from: &Sample, to: LatLon, alt_to: f64, airspeed: f64) -> (f64, State, bool) {
    let d = distance_m(from.at, to);
    if d < 0.5 {
        return (0.0, *s, false);
    }
    let course = bearing_deg(from.at, to);
    let mid = destination(from.at, course, d / 2.0);
    let ceiling = w.model.limits.ceiling_m;
    // Above its ceiling the model's figures are worked out at the ceiling.
    let leg = Leg { distance_m: d, course_deg: course, alt_from_m: from.alt.min(ceiling), alt_to_m: alt_to.min(ceiling) };
    let air = w.winds.aloft(mid, (from.alt + alt_to) / 2.0, from.t).unwrap_or_default();
    let still = d / airspeed.max(1.0);
    match perf::leg(w.model, s, &leg, &air.wind, air.temp_c, airspeed) {
        Ok(f) => (f.time_s, f.end, false),
        Err(r) if r.what == "fuel" => (still, *s, true),
        Err(_) => match perf::leg(w.model, s, &leg, &Wind::default(), None, airspeed) {
            Ok(f) => (still, f.end, false),
            Err(r) => (still, *s, r.what == "fuel"),
        },
    }
}

/// Flies the route from its first point at `t0_ms`: a sample every `step` metres, where fuel or charge ran out if it
/// did, and the state at the end.
fn samples(w: &Walk, route: &[Waypoint], t0_ms: i64, step: f64) -> (Vec<Sample>, Option<Sample>, State) {
    let mut state = w.start;
    let mut ran_out: Option<Sample> = None;
    let mut cur = Sample { at: route[0].at, alt: route[0].alt_m, t: t0_ms, along: 0.0 };
    let mut out = vec![cur];
    for pair in route.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        let length = distance_m(a.at, b.at);
        let n = ((length / step.max(1.0)).ceil() as usize).max(1);
        let course = bearing_deg(a.at, b.at);
        for k in 1..=n {
            let f = k as f64 / n as f64;
            let at = destination(a.at, course, length * f);
            let alt = a.alt_m + (b.alt_m - a.alt_m) * f;
            let (dt_s, next, out_of) = fly(w, &state, &cur, at, alt, b.airspeed_mps);
            let s = Sample { at, alt, t: cur.t + (dt_s * 1000.0).round() as i64, along: cur.along + length / n as f64 };
            if ran_out.is_none() {
                if out_of {
                    ran_out = Some(s);
                } else {
                    state = next;
                }
            }
            out.push(s);
            cur = s;
        }
    }
    (out, ran_out, state)
}

/// What a route takes, flown as the walk flies it (step 6.1): its time, the fuel or energy it uses, the seconds inside
/// any threat's reach, and whether it runs out on the way.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Flight {
    pub time_s: f64,
    pub fuel_used: f64,
    pub exposed_s: f64,
    pub ran_out: bool,
}

/// Flies `route` from its first point at `t0_ms`, as `walk` does. With fuel limits off (`Model::endless`) the fuel is
/// still counted, from a full load, so two routes can be compared by it.
pub fn flight(w: &Walk, route: &[Waypoint], t0_ms: i64) -> Flight {
    if route.len() < 2 {
        return Flight::default();
    }
    let mut counted = w.model.clone();
    counted.endless = false;
    let full = Walk { model: &counted, start: counted.full(w.start.stores), ..*w };
    let w = if w.model.endless { &full } else { w };
    let c = w.constraints;
    let (flown, ran_out, end_state) = samples(w, route, t0_ms, c.step);
    let mut exposed_s = 0.0;
    let mut prev: Option<(i64, bool)> = None;
    for s in &flown {
        let inside = c.at(c.frame.to_sd(s.at), s.alt, s.t).exposed > 0;
        if let Some((t, was)) = prev {
            let dt = (s.t - t) as f64 / 1000.0;
            exposed_s += dt * (was as u8 as f64 + inside as u8 as f64) / 2.0;
        }
        prev = Some((s.t, inside));
    }
    let end = flown.last().expect("a sample");
    Flight {
        time_s: (end.t - t0_ms) as f64 / 1000.0,
        fuel_used: (w.model.left(&w.start) - w.model.left(&end_state)).max(0.0),
        exposed_s,
        ran_out: ran_out.is_some(),
    }
}

/// Walks `route` (flown from its first point at `t0_ms`; `now_ms` is when it is said) and returns what it meets,
/// hard limits first, each then by how far ahead.
pub fn walk(w: &Walk, route: &[Waypoint], t0_ms: i64, now_ms: i64) -> Vec<Finding> {
    let c = w.constraints;
    let mut out: Vec<Finding> = Vec::new();
    if route.is_empty() {
        return out;
    }
    let (flown, ran_out, end_state) = samples(w, route, t0_ms, c.step);
    let end = *flown.last().expect("a sample");

    let mut met: Vec<(What, Option<u32>)> = Vec::new();
    // Per threat volume: seconds inside its reach, and where it was first met.
    let mut exposure: Vec<(u32, f64, Sample)> = Vec::new();
    // Terrain not held: metres of it, and where it starts.
    let mut unheld: Option<(f64, Sample)> = None;
    let mut breaches: [Option<Breach>; 4] = [None, None, None, None];
    let mut last_wx = f64::NEG_INFINITY;
    let mut prev: Option<(Sample, Here)> = None;
    for s in &flown {
        let mut here = c.at(c.frame.to_sd(s.at), s.alt, s.t);
        // Where it is now, under the floor, is where it climbs out from (the planner climbs on the spot at A): not
        // a finding of the route. The rest is read there at the floor, so a zone or a threat it is in is still said.
        if s.along < 1.0
            && here.blocked.as_ref().is_some_and(|b| b.what == What::Terrain)
            && let Some(f) = here.floor
        {
            here = c.at(c.frame.to_sd(s.at), f, s.t);
        }
        if let Some(b) = here.blocked {
            let key = (b.what, b.vol);
            if !met.contains(&key) {
                met.push(key);
                out.push(blocked(w, c, b, s, now_ms, &here));
            }
        }
        if !here.terrain_held {
            let step = prev.as_ref().map_or(0.0, |(p, _)| s.along - p.along);
            match &mut unheld {
                Some((m, _)) => *m += step,
                None => unheld = Some((step, *s)),
            }
        }
        // Seconds inside each threat's reach, by the trapezoid rule between samples.
        if let Some((p, ph)) = &prev {
            let dt = (s.t - p.t) as f64 / 1000.0;
            for h in [ph, &here] {
                let (Some(k), true) = (h.first_exposed, h.exposed > 0) else { continue };
                match exposure.iter_mut().find(|e| e.0 == k) {
                    Some(e) => e.1 += dt / 2.0,
                    None => exposure.push((k, dt / 2.0, if ph.exposed > 0 { *p } else { *s })),
                }
            }
        }
        if s.along - last_wx >= WEATHER_EVERY_M || s.along >= end.along {
            last_wx = s.along;
            weather(w, s, &mut breaches);
        }
        prev = Some((*s, here));
    }

    for (k, secs, s) in exposure.into_iter().filter(|e| e.1 >= 1.0) {
        let speed = c.threat_speed(k);
        let mut parts = place(&s, now_ms, false);
        if speed > 0.0 {
            parts.push(format!("where it could be by then, at {speed:.0} m/s"));
        }
        out.push(finding(format!("exposure-{}", c.vol_id(k)), false, format!("{} inside {}'s reach", duration(secs), c.name(k)), parts, &s));
    }
    out.extend(said(w, &breaches, now_ms));
    if let Some((m, s)) = unheld {
        let span = if m >= end.along - 300.0 { "the whole route".to_string() } else { format!("{} of it from {}", length(m), ahead(s.along)) };
        out.push(finding("terrain-held", false, "Terrain not held", vec![span], &s));
    }
    let placeholder = if w.fuel_trusted { "" } else { "placeholder model" };
    let full = w.model.left(&w.model.full(w.start.stores));
    if let Some(s) = ran_out {
        let what = if w.model.unit() == perf::Unit::Kg { "Out of fuel" } else { "Out of charge" };
        let short = format!("{what} {} short of B", length(end.along - s.along));
        out.push(finding("reserve", w.fuel_trusted, short, vec![in_time(s.t - now_ms), placeholder.into()], &s));
    } else if full > 0.0 {
        let share = w.model.left(&end_state) / full;
        if share < w.reserve_at_b - 1e-6 {
            let parts = vec![format!("minimum {:.0}%", w.reserve_at_b * 100.0), placeholder.into()];
            out.push(finding("reserve", w.fuel_trusted, format!("Reserve at B {:.0}%", share * 100.0), parts, &end));
        }
    }
    out.sort_by(|a, b| b.hard.cmp(&a.hard).then(a.along_m.total_cmp(&b.along_m)));
    out
}

const ICE_WORDS: [&str; 5] = ["none", "trace", "light", "moderate", "severe"];
const TURB_WORDS: [&str; 5] = ["none", "light", "moderate", "severe", "extreme"];

/// The weather breaches, said.
fn said(w: &Walk, breaches: &[Option<Breach>; 4], now_ms: i64) -> Vec<Finding> {
    let names: Vec<&str> = w.forecasts.iter().map(|f| f.name.as_str()).collect();
    let mut out = Vec::new();
    for (i, b) in breaches.iter().enumerate() {
        let Some(b) = b else { continue };
        let stale: Vec<String> = b
            .read
            .each
            .iter()
            .filter(|(m, _)| w.forecasts[*m].stale)
            .map(|(m, _)| format!("{} {:.0} h old", names[*m], w.forecasts[*m].age_h))
            .collect();
        let l = &w.limits;
        let (id, what, limit_said, limit) = match i {
            0 => ("wind", format!("Wind {:.0} m/s", b.read.priced), format!("limit {:.0}", l.wind.value), l.wind),
            1 => ("gust", format!("Gust {:.0} m/s", b.read.priced), format!("limit {:.0}", l.gust.value), l.gust),
            2 => (
                "icing",
                format!("Icing {}", ICE_WORDS[ice_of_index(b.read.priced.round().clamp(0.0, 3.0) as u8) as usize]),
                format!("tolerance {}", ICE_WORDS[(l.icing.value as usize).min(4)]),
                l.icing,
            ),
            _ => (
                "turbulence",
                format!("Turbulence {}", TURB_WORDS[turb_of_edr(b.read.priced) as usize]),
                format!("tolerance {}", TURB_WORDS[(l.turbulence.value as usize).min(4)]),
                l.turbulence,
            ),
        };
        let mut parts = place(&b.first, now_ms, true);
        parts.push(limit_said);
        if i < 2 && b.worst > b.read.priced + 1.0 {
            parts.push(format!("up to {:.0}", b.worst));
        }
        // Two models either side of the limit: both named.
        if i < 2 && b.read.each.len() > 1 && b.read.each.iter().any(|(_, v)| *v <= limit.value) {
            parts.push(b.read.each.iter().map(|(m, v)| format!("{} {v:.0}", names[*m])).collect::<Vec<_>>().join(" · "));
        }
        if !limit.hard {
            parts.push("placeholder limit".into());
        }
        let fresh = stale.is_empty();
        parts.extend(stale);
        out.push(finding(id, limit.hard && fresh, what, parts, &b.first));
    }
    out
}

/// A hard limit of the compile, said.
fn blocked(w: &Walk, c: &Constraints, b: Block, s: &Sample, now: i64, here: &Here) -> Finding {
    let inside = s.along < 1.0;
    let mut parts = place(s, now, false);
    let (id, what, hard) = match (b.what, b.vol) {
        (What::Terrain, _) => {
            parts.insert(0, format!("{} m", grouped(s.alt)));
            parts.push(format!("floor {} m", grouped(here.floor.unwrap_or(0.0))));
            ("terrain".to_string(), "Below the terrain floor".to_string(), true)
        }
        (What::Ceiling, _) => {
            parts.insert(0, format!("{} m", grouped(s.alt)));
            let tag = if w.limits.ceiling.hard { "" } else { " (placeholder)" };
            parts.push(format!("ceiling {} m{tag}", grouped(c.params.ceiling)));
            ("ceiling".to_string(), "Above the ceiling".to_string(), w.limits.ceiling.hard)
        }
        (What::OutsideKeepIn, _) => {
            let what = if inside { "Outside every keep-in" } else { "Leaves the keep-in" };
            ("keep-in".to_string(), what.to_string(), true)
        }
        (_, Some(v)) => {
            if let Some(win) = window_at(c.windows(v), s.t) {
                parts.push(win);
            }
            let what = if inside { format!("Inside {}", c.name(v)) } else { format!("Enters {}", c.name(v)) };
            (format!("zone-{}", c.vol_id(v)), what, true)
        }
        (_, None) => (format!("{:?}", b.what).to_lowercase(), c.describe(&b), true),
    };
    finding(id, hard, what, parts, s)
}

/// Every model's weather at a sample, against the limits: the first breach of each, and the worst.
fn weather(w: &Walk, s: &Sample, breaches: &mut [Option<Breach>; 4]) {
    let reads: Vec<(usize, Wx)> = w.forecasts.iter().enumerate().filter_map(|(m, f)| f.wx.at(s.at, s.alt, s.t).map(|x| (m, x))).collect();
    if reads.is_empty() {
        return;
    }
    let risk = w.model_risk;
    let each = |f: fn(&Wx) -> Option<f64>| price(reads.iter().filter_map(|(m, x)| f(x).map(|v| (*m, v))).collect(), risk);
    let l = &w.limits;
    let found = [
        each(|x| Some(x.wind_mps)).filter(|r| r.priced > l.wind.value),
        each(|x| x.gust_mps).filter(|r| r.priced > l.gust.value),
        each(|x| Some(x.icing as f64)).filter(|r| ice_of_index(r.priced.round().clamp(0.0, 3.0) as u8) as f64 > l.icing.value),
        each(|x| x.edr.is_finite().then_some(x.edr)).filter(|r| turb_of_edr(r.priced) as f64 > l.turbulence.value),
    ];
    for (i, read) in found.into_iter().enumerate() {
        let Some(read) = read else { continue };
        match &mut breaches[i] {
            Some(b) => b.worst = b.worst.max(read.priced),
            None => {
                let worst = read.priced;
                breaches[i] = Some(Breach { first: *s, read, worst });
            }
        }
    }
}

#[cfg(test)]
mod tests;
