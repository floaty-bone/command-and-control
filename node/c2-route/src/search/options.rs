//! A planned route and its options (ROUTE_PLANNING_PLAN step 4.2): Range and Fastest through the wind.
//!
//! - **The route** is the search's answer for the plan's own settings, described for the wire: each turn and level
//!   point with when it is reached, what is left, the lowest it may fly there, and why the route turns or changes
//!   level there.
//! - **Arrive at.** With `arrive_at` set, the cost index is found by bisection so the route reaches B on time,
//!   within `arrival_tolerance`. Still early at a cost index of 0, it holds the difference where `hold_allowed`
//!   lets it (outside every threat's reach, under `outside_reach`). Late even at 5, it says by how much.
//! - **The options.** The same corridor searched at other cost indices (1 and 0, or whichever of 0, 1 and 5 differ
//!   from the plan's own), kept when they differ by at least a percent in time or fuel; and always the direct
//!   line, flown at its best altitude: the same search on a corridor one metre wide.
//!
//! The searches after the first run side by side, one thread each.

use super::plan::{plan_with, Corridor, Plan, Request};
use super::{tailwind, ExposureMode, Found, Level, Outcome, Settings};
use crate::compile::{Block, Constraints, What};
use crate::geo::{bearing_deg, distance_m, LatLon, Sd};
use crate::perf::tables;
use crate::settings::{Effective, Value};

/// The cost indices options are drawn from, in the order they are offered.
const OPTION_CIS: [f64; 3] = [1.0, 0.0, 5.0];
/// The most options besides the direct line.
const MAX_OPTIONS: usize = 2;
/// The routes listed besides the plan's when `options` isn't set: both other cost indices, Direct, and under avoid
/// what allowing exposure saves.
const DEFAULT_OPTIONS: f64 = 4.0;
/// An option differing from the route by less than this share in both time and fuel isn't worth a line.
const DIFFERENT: f64 = 0.01;
/// The bisection's steps on the cost index.
const BISECTIONS: usize = 6;
/// A height change smaller than this, metres, is not a level change.
const LEVEL_M: f64 = 30.0;
/// A turn smaller than this, degrees, is not a turn.
const TURN_DEG: f64 = 3.0;
/// The exposure option's allowance where `exposure_allowance_s` is 0, seconds.
const ALLOW_S: f64 = 30.0;
/// How a refusal for exposure starts: the browser offers to fly the least exposed route on it.
pub const NO_AVOIDING_ROUTE: &str = "No route avoids";

/// One point of a described route.
#[derive(Debug, Clone, PartialEq)]
pub struct Point {
    pub at: LatLon,
    pub alt_m: f64,
    pub t_ms: i64,
    pub airspeed_mps: f64,
    /// Fuel (kg) or energy (Wh) left.
    pub left: f64,
    /// The lowest it may fly here, m MSL; 0 where the terrain isn't held.
    pub min_safe_alt_m: f64,
    /// Inside a threat's reach, or seen by a line-of-sight threat outside it, from here to the next point.
    pub exposed: bool,
    pub visible: bool,
    pub why: String,
}

/// What a route costs, by term (the model's unit).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Costs {
    pub total: f64,
    pub terms: Vec<(&'static str, f64)>,
    pub time_s: f64,
    pub fuel_used: f64,
    /// Percent of a full load left at B.
    pub reserve_at_b: f64,
    pub exposed_s: f64,
    pub visible_s: f64,
    /// The share of the time within line-of-sight threats' detection ranges the ground hides, 0–1; 1 where none
    /// is met.
    pub hidden_share: f64,
}

/// A route found, described.
#[derive(Debug, Clone, PartialEq)]
pub struct Described {
    pub label: String,
    /// Why it has no points: the direct line closed ("Enters R-12").
    pub note: String,
    /// The settings it differs from the plan's in.
    pub settings: Vec<(&'static str, f64)>,
    pub points: Vec<Point>,
    pub cost: Costs,
    pub proven: bool,
    /// The limits it is at or within 10% of (step 4.4, `explain`).
    pub binding: Vec<super::explain::Binding>,
    /// What the MINCO refinement (`refine`) did: "MINCO: 2.3% cheaper (…)", or why the search's route was kept;
    /// empty with `refine` off.
    pub refine: String,
    /// The share of the search's route's cost the refinement saved, where it was taken.
    pub refined_saving: Option<f64>,
}

/// A plan's answer: the route, or why there is none; its options; and what it says about the arrival time.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub route: Option<Described>,
    /// Why no route was found.
    pub why_none: Option<String>,
    /// None was found because the budget ran out, not because none exists.
    pub out_of_time: bool,
    pub options: Vec<Described>,
    /// "Holds 4 min to arrive at 14:20", "12 min late at the top cost index".
    pub note: String,
    /// The cost index the route was planned at (the setting's unit).
    pub cost_index: f64,
    /// The first search's tries, for the benchmark and the log.
    pub plan: Plan,
}

fn num(e: &Effective, key: &str) -> Option<f64> {
    match e.get(key) {
        Some(Value::Num(n)) => Some(*n),
        _ => None,
    }
}

fn text<'a>(e: &'a Effective, key: &str) -> Option<&'a str> {
    match e.get(key) {
        Some(Value::Text(t)) => Some(t),
        _ => None,
    }
}

fn minutes(s: f64) -> String {
    let m = (s / 60.0).round() as i64;
    if m >= 60 { format!("{}:{:02}", m / 60, m % 60) } else { format!("{m} min") }
}

/// "41 kg", "6.2 kg", "380 Wh".
fn amount(x: f64, unit: crate::perf::Unit) -> String {
    match unit {
        crate::perf::Unit::Kg if x < 10.0 => format!("{x:.1} kg"),
        crate::perf::Unit::Kg => format!("{x:.0} kg"),
        crate::perf::Unit::Wh => format!("{x:.0} Wh"),
    }
}

fn grouped(m: f64) -> String {
    crate::check::grouped(m)
}

/// What closes a way, in a few words.
fn named(c: &Constraints, b: &Block) -> String {
    if let Some(v) = b.vol {
        let n = c.name(v);
        if !n.is_empty() {
            return n.to_string();
        }
    }
    match b.what {
        What::Terrain => "high ground",
        What::Ceiling => "the ceiling",
        What::KeepOut => "a keep-out",
        What::OutsideKeepIn => "the keep-in's edge",
        What::Convective => "storms",
        What::Icing => "icing",
        What::Turbulence => "turbulence",
        What::Hazard => "a hazard",
        What::Wind => "the wind limit",
        What::Gust => "the gust limit",
    }
    .to_string()
}

/// The route found, described (`describe_with`) under the request's own settings.
pub fn describe(f: &Found, k: &Corridor, r: &Request, label: &str) -> Described {
    describe_with(f, k, r, &Settings::from_settings(r.settings, r.model), label)
}

/// The route found under search settings `set`, refined by MINCO where that is flyable and cheaper
/// (`refine::refine`), as points with times, what is left and why.
pub fn describe_with(f: &Found, k: &Corridor, r: &Request, set: &Settings, label: &str) -> Described {
    let wps = super::waypoints(f);
    let at = timeline(f, &wps);
    match super::refine::refine(&wps, &at, k, r, set, f.cost.total) {
        Ok(rf) => described_refined(f, k, r, rf, label),
        Err(why) => {
            let mut d = described(f, k, r, wps, label);
            if why != "off" {
                d.refine = format!("MINCO kept the search's route: {why}");
            }
            d
        }
    }
}

/// A refined route described: its points flown and priced by `refine::price`, and why each is there.
fn described_refined(f: &Found, k: &Corridor, r: &Request, rf: super::refine::Refined, label: &str) -> Described {
    let c = &k.c;
    let floor_level = f.visits.iter().any(|v| v.level == Level::Floor);
    let mut out: Vec<Point> = rf
        .waypoints
        .iter()
        .enumerate()
        .map(|(i, w)| {
            let t = rf.t_ms[i];
            let here = c.at(c.frame.to_sd(w.at), w.alt_m, t);
            Point {
                at: w.at,
                alt_m: w.alt_m,
                t_ms: t,
                airspeed_mps: w.airspeed_mps,
                left: rf.left[i],
                min_safe_alt_m: here.floor.unwrap_or(0.0),
                exposed: here.exposed > 0,
                visible: here.visible,
                why: String::new(),
            }
        })
        .collect();
    for i in 1..out.len() {
        out[i].left = out[i].left.min(out[i - 1].left);
    }
    let said = why_smooth(&out, k, floor_level);
    for (p, w) in out.iter_mut().zip(said) {
        p.why = w;
    }
    let hidden_share = threat_states(&mut out, c);
    let full = r.model.left(&r.model.full(0));
    let left_b = rf.left.last().copied().unwrap_or(0.0);
    // The search's terms, each moved by what the refinement changed across the ground (its ends are the search's).
    let fc = &f.cost;
    let (b, a) = (&rf.before, &rf.after);
    let fuel = fc.fuel + a.fuel - b.fuel;
    let soft = fc.soft + a.soft - b.soft;
    let exposure = (fc.exposure + a.exposure - b.exposure).max(0.0);
    let seen = fc.seen + a.seen - b.seen;
    let levels = fc.levels + a.levels - b.levels;
    let turns = fc.turns + a.turns - b.turns;
    let total = fc.total + a.total - b.total;
    let time = total - fuel - soft - exposure - seen - levels - turns;
    Described {
        label: label.to_string(),
        note: String::new(),
        settings: Vec::new(),
        points: out,
        cost: Costs {
            total,
            terms: vec![
                ("fuel", fuel),
                ("time", time.max(0.0)),
                ("hazards", soft),
                ("exposure", exposure),
                ("visibility", seen),
                ("level_changes", levels),
                ("turns", turns),
            ],
            time_s: fc.time_s + a.time_s - b.time_s,
            fuel_used: fuel,
            reserve_at_b: if full > 0.0 { 100.0 * left_b / full } else { 0.0 },
            exposed_s: (fc.exposed_s + a.exposed_s - b.exposed_s).max(0.0),
            visible_s: (fc.visible_s + a.visible_s - b.visible_s).max(0.0),
            hidden_share,
        },
        proven: f.proven,
        binding: Vec::new(),
        refine: rf.said(),
        refined_saving: Some(rf.saving),
    }
    .explained(c, r)
}

/// When the search's route is at each of its waypoints and what it has left there: each placed in time and fuel by
/// how far along the search's own states it lies.
fn timeline(f: &Found, wps: &[crate::check::Waypoint]) -> Vec<(i64, f64)> {
    // How far along each state is, and its time and what is left.
    let mut along_v = Vec::with_capacity(f.visits.len());
    let mut x = 0.0;
    for (i, v) in f.visits.iter().enumerate() {
        if i > 0 && v.node != f.visits[i - 1].node {
            x += distance_m(f.visits[i - 1].at, v.at);
        }
        along_v.push(x);
    }
    let at_along = |x: f64| -> (i64, f64) {
        let v = &f.visits;
        let k = along_v.partition_point(|&a| a < x - 1e-6);
        if k == 0 {
            return (v[0].t_ms, v[0].left);
        }
        if k >= v.len() {
            let l = v.last().expect("a visit");
            return (l.t_ms, l.left);
        }
        let (a, b) = (&v[k - 1], &v[k]);
        let span = along_v[k] - along_v[k - 1];
        let f = if span > 1e-6 { ((x - along_v[k - 1]) / span).clamp(0.0, 1.0) } else { 1.0 };
        (a.t_ms + ((b.t_ms - a.t_ms) as f64 * f).round() as i64, a.left + (b.left - a.left) * f)
    };
    let n = wps.len();
    let mut x = 0.0;
    wps.iter()
        .enumerate()
        .map(|(i, w)| {
            if i > 0 {
                x += distance_m(wps[i - 1].at, w.at);
            }
            if i + 1 == n {
                let l = f.visits.last().expect("a visit");
                (l.t_ms, l.left)
            } else {
                at_along(x)
            }
        })
        .collect()
}

/// The search's own route described: `waypoints`' turns and level points, each placed in time and fuel by how far
/// along the search's own states it lies.
fn described(f: &Found, k: &Corridor, r: &Request, wps: Vec<crate::check::Waypoint>, label: &str) -> Described {
    let c = &k.c;
    let at = timeline(f, &wps);
    let floor_level = f.visits.iter().any(|v| v.level == Level::Floor);
    let n = wps.len();
    let mut out: Vec<Point> = Vec::with_capacity(n);
    for (i, w) in wps.iter().enumerate() {
        let (t, left) = at[i];
        let sd = c.frame.to_sd(w.at);
        let here = c.at(sd, w.alt_m, t);
        out.push(Point {
            at: w.at,
            alt_m: w.alt_m,
            t_ms: t,
            airspeed_mps: w.airspeed_mps,
            left,
            min_safe_alt_m: here.floor.unwrap_or(0.0),
            exposed: here.exposed > 0,
            visible: here.visible,
            why: String::new(),
        });
    }
    // A descent's saving is priced against cruising the same ground, so what is left can read a little higher after
    // one: shown, it never rises.
    for i in 1..out.len() {
        out[i].left = out[i].left.min(out[i - 1].left);
    }
    // Why each point is there.
    for i in 0..out.len() {
        out[i].why = if i == 0 {
            "From here".into()
        } else if i + 1 == out.len() {
            "Arrives".into()
        } else {
            why(&out, i, k, floor_level)
        };
    }
    let hidden_share = threat_states(&mut out, c);
    let full = r.model.left(&r.model.full(0));
    let left_b = f.visits.last().map_or(0.0, |v| v.left);
    let fc = &f.cost;
    let ci = fc.total - fc.fuel - fc.soft - fc.exposure - fc.seen - fc.levels - fc.turns;
    Described {
        label: label.to_string(),
        note: String::new(),
        settings: Vec::new(),
        points: out,
        cost: Costs {
            total: fc.total,
            terms: vec![
                ("fuel", fc.fuel),
                ("time", ci.max(0.0)),
                ("hazards", fc.soft),
                ("exposure", fc.exposure),
                ("visibility", fc.seen),
                ("level_changes", fc.levels),
                ("turns", fc.turns),
            ],
            time_s: fc.time_s,
            fuel_used: fc.fuel,
            reserve_at_b: if full > 0.0 { 100.0 * left_b / full } else { 0.0 },
            exposed_s: fc.exposed_s,
            visible_s: fc.visible_s,
            hidden_share,
        },
        proven: f.proven,
        binding: Vec::new(),
        refine: String::new(),
        refined_saving: None,
    }
    .explained(c, r)
}

impl Described {
    /// With its binding limits worked out against the compile, under the request's settings with its own over them.
    pub fn explained(mut self, c: &Constraints, r: &Request) -> Described {
        self.binding = super::explain::binding(&self, c, r);
        self
    }
}

/// Walks the route at the compile's step: each point's state is that of the stretch after it, a point is added
/// wherever being inside a threat's reach or seen outside it changes along a leg ("Into SAM-1's reach"), and the
/// share of the time within line-of-sight threats' detection ranges the ground hides is returned (1 where none is
/// met).
fn threat_states(p: &mut Vec<Point>, c: &Constraints) -> f64 {
    let (mut in_view, mut hidden) = (0.0, 0.0);
    let mut out: Vec<Point> = Vec::with_capacity(p.len());
    for i in 0..p.len() {
        let Some(next) = p.get(i + 1).cloned() else {
            out.push(p[i].clone());
            break;
        };
        let a = p[i].clone();
        let (s0, s1) = (c.frame.to_sd(a.at), c.frame.to_sd(next.at));
        let course = Sd::new(s1.s - s0.s, s1.d - s0.d);
        let course = (course.s.hypot(course.d) > 1e-6).then_some(course);
        let n = ((s0.dist(s1) / c.step).ceil() as usize).max(1);
        let dt_s = (next.t_ms - a.t_ms) as f64 / 1000.0 / n as f64;
        let state = |f: f64| {
            let sd = Sd::new(s0.s + (s1.s - s0.s) * f, s0.d + (s1.d - s0.d) * f);
            let alt = a.alt_m + (next.alt_m - a.alt_m) * f;
            let t = a.t_ms + ((next.t_ms - a.t_ms) as f64 * f).round() as i64;
            (sd, alt, t, c.at_course(sd, alt, t, course))
        };
        let (_, _, _, h0) = state(0.0);
        let mut first = a.clone();
        first.exposed = h0.exposed > 0;
        first.visible = h0.visible && h0.exposed == 0;
        let mut now = (first.exposed, first.visible);
        out.push(first);
        let mut prev = h0;
        for k in 1..n {
            let f = k as f64 / n as f64;
            let (sd, alt, t, h) = state(f);
            in_view += (prev.in_view as u8 + h.in_view as u8) as f64 / 2.0 * dt_s;
            hidden += ((prev.in_view && !prev.unhidden) as u8 + (h.in_view && !h.unhidden) as u8) as f64 / 2.0 * dt_s;
            prev = h;
            let st = (h.exposed > 0, h.visible && h.exposed == 0);
            if st == now {
                continue;
            }
            let name = |v: Option<u32>| v.map(|v| c.name(v).to_string()).filter(|n| !n.is_empty()).unwrap_or_else(|| "a threat".into());
            let why = match (now, st) {
                (_, (true, _)) => format!("Into {}'s reach", name(h.first_exposed)),
                ((true, _), (false, true)) => format!("Out of reach, in sight of {}", name(h.first_visible)),
                ((true, _), _) => "Out of reach".to_string(),
                (_, (false, true)) => format!("In sight of {}", name(h.first_visible)),
                _ => "Out of sight".to_string(),
            };
            now = st;
            out.push(Point {
                at: c.frame.to_latlon(sd),
                alt_m: alt,
                t_ms: t,
                airspeed_mps: next.airspeed_mps,
                left: a.left + (next.left - a.left) * f,
                min_safe_alt_m: h.floor.unwrap_or(0.0),
                exposed: st.0,
                visible: st.1,
                why,
            });
        }
        let (_, _, _, h1) = state(1.0);
        in_view += (prev.in_view as u8 + h1.in_view as u8) as f64 / 2.0 * dt_s;
        hidden += ((prev.in_view && !prev.unhidden) as u8 + (h1.in_view && !h1.unhidden) as u8) as f64 / 2.0 * dt_s;
    }
    *p = out;
    if in_view > 0.0 { (hidden / in_view).clamp(0.0, 1.0) } else { 1.0 }
}

/// Why the route turns or changes level at point `i`.
fn why(p: &[Point], i: usize, k: &Corridor, floor_level: bool) -> String {
    let c = &k.c;
    let mut parts: Vec<String> = Vec::new();
    let (prev, here, next) = (&p[i - 1], &p[i], &p[i + 1]);
    let dh = here.alt_m - prev.alt_m;
    let course = bearing_deg(here.at, next.at);
    if dh.abs() >= LEVEL_M {
        let verb = if dh > 0.0 { "Climbs" } else { "Descends" };
        let floor = here.min_safe_alt_m > 0.0 && (here.alt_m - here.min_safe_alt_m).abs() < LEVEL_M;
        if floor && floor_level {
            parts.push(format!("{verb} with the ground"));
        } else {
            // What the new height gains on the way ahead: the tailwind there against at the height it left.
            let sd = c.frame.to_sd(here.at);
            let gain = tailwind(&k.air.at(sd, here.alt_m, here.t_ms).wind, course)
                - tailwind(&k.air.at(sd, prev.alt_m, here.t_ms).wind, course);
            let kt = gain / 0.514_444;
            let reason = if kt >= 2.0 {
                format!(": {kt:.0} kt more tailwind")
            } else if kt <= -2.0 && dh > 0.0 {
                ": burns less up there".to_string()
            } else if kt <= -2.0 {
                format!(": {:.0} kt less headwind", -kt)
            } else if dh > 0.0 {
                ": burns less up there".to_string()
            } else {
                String::new()
            };
            parts.push(format!("{verb} to {} m{reason}", grouped(here.alt_m)));
        }
    }
    let inbound = bearing_deg(prev.at, here.at);
    let bend = ((course - inbound + 540.0).rem_euclid(360.0) - 180.0).abs();
    if bend >= TURN_DEG && distance_m(prev.at, here.at) > 1.0 {
        // Cutting the corner, or going straight for B from the point before: what would close it.
        let (s0, s2) = (c.frame.to_sd(prev.at), c.frame.to_sd(next.at));
        let cut = c.leg(s0, prev.alt_m, prev.t_ms, s2, next.alt_m, next.t_ms);
        let b = p.last().expect("a point");
        let straight = c.leg(s0, prev.alt_m, prev.t_ms, c.frame.to_sd(b.at), prev.alt_m, b.t_ms);
        let reason = if let Some((blk, _)) = cut.blocked.or(straight.blocked) {
            format!("Round {}", named(c, &blk))
        } else if cut.exposed_s > 0.5 && !here.exposed {
            "Out of a threat's reach".to_string()
        } else if cut.cost > 1e-6 {
            "Round a hazard".to_string()
        } else {
            let sd = c.frame.to_sd(here.at);
            let w = k.air.at(sd, here.alt_m, here.t_ms).wind;
            if (w.east_mps.powi(2) + w.north_mps.powi(2)).sqrt() >= 3.0 { "For the wind" } else { "Turns" }.to_string()
        };
        parts.push(reason);
    }
    if parts.is_empty() { "Changes speed".to_string() } else { parts.join(" · ") }
}

/// Why each point of a smooth (refined) route is there. Its points follow curves and climbs a little at a time, so
/// they are read as manoeuvres: a curve (a run of points that each turn) is explained once from where it starts to
/// where it ends, as `why` explains one turn, and every point of it says so; a climb or descent says where it is
/// going, and its last point why (as `why`); a point that only changes speed says that.
fn why_smooth(p: &[Point], k: &Corridor, floor_level: bool) -> Vec<String> {
    let n = p.len();
    let mut out = vec![String::new(); n];
    if n == 0 {
        return out;
    }
    out[0] = "From here".into();
    if n == 1 {
        return out;
    }
    out[n - 1] = "Arrives".into();
    let bend = |i: usize| -> f64 {
        if distance_m(p[i - 1].at, p[i].at) <= 1.0 || distance_m(p[i].at, p[i + 1].at) <= 1.0 {
            return 0.0;
        }
        let (a, b) = (bearing_deg(p[i - 1].at, p[i].at), bearing_deg(p[i].at, p[i + 1].at));
        ((b - a + 540.0).rem_euclid(360.0) - 180.0).abs()
    };
    // Curves: runs of points that each turn at least a little.
    let mut i = 1;
    while i + 1 < n {
        if bend(i) < 0.5 {
            i += 1;
            continue;
        }
        let mut j = i;
        while j + 2 < n && bend(j + 1) >= 0.5 {
            j += 1;
        }
        let total: f64 = (i..=j).map(bend).sum();
        if total >= TURN_DEG {
            // The curve as one turn: from the point before it, through its sharpest, to the point after it.
            let apex = (i..=j).max_by(|&x, &y| bend(x).total_cmp(&bend(y))).unwrap_or(i);
            let view = [p[i - 1].clone(), Point { alt_m: p[i - 1].alt_m, ..p[apex].clone() }, p[j + 1].clone()];
            let reason = why(&view, 1, k, floor_level);
            for w in &mut out[i..=j] {
                *w = reason.clone();
            }
        }
        i = j + 1;
    }
    // Climbs and descents: each run says where it goes; its last point says why.
    let dir = |a: &Point, b: &Point| {
        let dh = b.alt_m - a.alt_m;
        if dh.abs() < 1.0 { 0 } else if dh > 0.0 { 1 } else { -1 }
    };
    let mut i = 1;
    while i < n {
        let d = dir(&p[i - 1], &p[i]);
        if d == 0 {
            i += 1;
            continue;
        }
        let start = i - 1;
        let mut j = i;
        while j + 1 < n && dir(&p[j], &p[j + 1]) == d {
            j += 1;
        }
        if (p[j].alt_m - p[start].alt_m).abs() >= LEVEL_M && j + 1 < n {
            let verb = if d > 0 { "Climbs" } else { "Descends" };
            for w in out.iter_mut().take(j).skip(start + 1) {
                if w.is_empty() {
                    *w = format!("{verb} to {} m", grouped(p[j].alt_m));
                }
            }
            let view = [Point { at: p[start].at, ..p[start].clone() }, Point { at: p[j].at, ..p[j].clone() }, p[j + 1].clone()];
            let level = why(&view, 1, k, floor_level);
            let level = level.split(" · ").next().unwrap_or_default().to_string();
            out[j] = if out[j].is_empty() { level } else if level.starts_with("Climbs") || level.starts_with("Descends") { format!("{level} · {}", out[j]) } else { out[j].clone() };
        }
        i = j + 1;
    }
    for w in out.iter_mut().take(n - 1).skip(1) {
        if w.is_empty() {
            *w = "Changes speed".into();
        }
    }
    out
}

/// The search's settings at another cost index (the setting's unit).
fn at_ci(base: &Settings, r: &Request, ci: f64) -> Settings {
    Settings { cost_index: ci * tables::ci_unit(r.model), ..base.clone() }
}

fn found(o: &Outcome) -> Option<&Found> {
    o.found.as_ref()
}

/// Whether two routes differ enough to show both.
fn differs(a: &Described, b: &Described) -> bool {
    let rel = |x: f64, y: f64| if y.abs() > 1e-9 { ((x - y) / y).abs() } else { (x - y).abs() };
    rel(a.cost.time_s, b.cost.time_s) >= DIFFERENT || rel(a.cost.fuel_used, b.cost.fuel_used) >= DIFFERENT
}

/// Moves the arrival `early_s` later with a hold at the last point outside every threat's reach before B, where the
/// plan allows one: the points after it later, and what it burns (its cruise burn, a fair bound for a loiter) taken
/// from what is left. None where no point may hold.
fn hold(d: &mut Described, early_s: f64, allowed: &str, burn_per_min: f64, full: f64) -> Option<usize> {
    if allowed == "no" || d.points.len() < 2 {
        return None;
    }
    let last = d.points.len() - 1;
    let j = (0..last).rev().find(|&j| allowed == "yes" || !d.points[j].exposed)?;
    let used = burn_per_min * early_s / 60.0;
    let mut held = d.points[j].clone();
    held.t_ms += (early_s * 1000.0).round() as i64;
    held.left -= used;
    held.why = format!("Holds {} to arrive on time", minutes(early_s));
    for p in &mut d.points[j + 1..] {
        p.t_ms += (early_s * 1000.0).round() as i64;
        p.left -= used;
    }
    d.points.insert(j + 1, held);
    d.cost.time_s += early_s;
    d.cost.fuel_used += used;
    if full > 0.0 {
        d.cost.reserve_at_b = 100.0 * d.points.last().map_or(0.0, |p| p.left) / full;
    }
    Some(j + 1)
}

/// The route for a plan, and its options.
pub fn options(r: &Request) -> Options {
    options_kept(r).0
}

/// The route alone, without its options (a bid's, FLEET_PLAN step 1): what it costs, quickly.
pub fn route_only(r: &Request) -> Options {
    options_with(r, false).0
}

/// `options`, and the corridor the route was searched in (for the development mesh viewer, `crate::view`).
pub fn options_kept(r: &Request) -> (Options, Option<Corridor>) {
    options_with(r, true)
}

fn options_with(r: &Request, with_options: bool) -> (Options, Option<Corridor>) {
    let base = Settings::from_settings(r.settings, r.model);
    let unit = tables::ci_unit(r.model);
    let own_ci = base.cost_index / unit;
    let (plan, corridor) = plan_with(r, &base);
    let first = plan.outcome().cloned();
    let mut out = Options { route: None, why_none: None, out_of_time: false, options: Vec::new(), note: String::new(), cost_index: own_ci, plan };
    let (Some(k), Some(first)) = (corridor, first) else {
        out.why_none = Some(out.plan.refused.clone().unwrap_or_else(|| "No corridor".into()));
        return (out, None);
    };
    let Some(f) = found(&first).cloned() else {
        out.out_of_time = first.stats.budget_hit;
        out.why_none = Some(first.why_none.clone().unwrap_or_else(|| "No route".into()));
        // Nothing avoids every reach: the least exposed route, said in the refusal, for a person to fly or not.
        if !first.stats.budget_hit && base.exposure_mode == ExposureMode::Avoid && first.avoided.is_some() {
            let least = Settings { exposure_mode: ExposureMode::Minimise, ..base.clone() };
            let (_, _, o) = k.search(r, &least);
            if let Some(g) = found(&o) {
                let name = first.avoided.map(|v| k.c.name(v).to_string()).filter(|n| !n.is_empty());
                out.why_none = Some(format!(
                    "{NO_AVOIDING_ROUTE} {}: the least exposed is {:.0} s inside it ({}, {})",
                    name.map_or("every threat's reach".to_string(), |n| format!("{n}'s reach")),
                    g.cost.exposed_s,
                    minutes(g.cost.time_s),
                    amount(g.cost.fuel, r.model.unit()),
                ));
            }
        }
        return (out, Some(k));
    };
    let mut route = describe_with(&f, &k, r, &base, "Best");
    let mut ci = own_ci;
    // Other cost indices with the settings otherwise the plan's: within the horizon the route found gives at each
    // (`Corridor::horizon_for`). Not the direct line (its own corridor) nor another exposure mode.
    let timed = |ci: f64| k.horizon_for(r, &at_ci(&base, r, ci));
    // Arrive at: the cost index that gets there on time.
    if let Some(due) = num(r.settings, "arrive_at").filter(|t| *t > 0.0) {
        let tol_ms = num(r.settings, "arrival_tolerance").unwrap_or(60.0) * 1000.0;
        let run = |ci: f64| -> Option<Described> {
            let st = timed(ci);
            let (_, _, o) = k.search(r, &st);
            found(&o).map(|f| describe_with(f, &k, r, &st, "On time"))
        };
        let arrive = |d: &Described| d.points.last().map_or(0, |p| p.t_ms) as f64;
        let ends: Vec<(f64, Option<Described>)> =
            std::thread::scope(|s| [0.0, 5.0].map(|x| s.spawn(move || (x, run(x)))).map(|h| h.join().expect("a search")).into());
        match (&ends[0].1, &ends[1].1) {
            (Some(slow), Some(fast)) => {
                let (t_slow, t_fast) = (arrive(slow), arrive(fast));
                if t_slow < due - tol_ms {
                    // Early even at its most economical: a hold, if one is allowed.
                    let mut d = slow.clone();
                    let early = (due - t_slow) / 1000.0;
                    let allowed = text(r.settings, "hold_allowed").unwrap_or("yes");
                    if hold(&mut d, early, allowed, unit, r.model.left(&r.model.full(0))).is_some() {
                        out.note = format!("Holds {} to arrive on time", minutes(early));
                    } else {
                        out.note = format!("{} early: no hold allowed", minutes(early));
                    }
                    route = d;
                    ci = 0.0;
                } else if t_fast > due + tol_ms {
                    out.note = format!("{} late at the top cost index", minutes((t_fast - due) / 1000.0));
                    route = fast.clone();
                    ci = 5.0;
                } else {
                    let (mut lo, mut hi) = (0.0, 5.0);
                    let mut best = if (t_slow - due).abs() <= (t_fast - due).abs() { (0.0, slow.clone()) } else { (5.0, fast.clone()) };
                    for _ in 0..BISECTIONS {
                        if (arrive(&best.1) - due).abs() <= tol_ms {
                            break;
                        }
                        let mid = 0.5 * (lo + hi);
                        let Some(d) = run(mid) else { break };
                        let t = arrive(&d);
                        if t > due {
                            lo = mid;
                        } else {
                            hi = mid;
                        }
                        if (t - due).abs() < (arrive(&best.1) - due).abs() {
                            best = (mid, d);
                        }
                    }
                    let off = (arrive(&best.1) - due) / 1000.0;
                    if off.abs() * 1000.0 > tol_ms {
                        out.note = format!("{} {}", minutes(off.abs()), if off > 0.0 { "late" } else { "early" });
                    }
                    ci = best.0;
                    route = best.1;
                }
            }
            _ => out.note = "Arrival time not planned: no route at one end of the cost index".into(),
        }
        route.label = "On time".into();
        route.settings = vec![("cost_index", ci)];
    }
    out.cost_index = ci;
    // Exposed though avoiding: A or B is inside a reach.
    if base.exposure_mode == ExposureMode::Avoid && route.cost.exposed_s >= 0.5 {
        let end = |p: &Point| if p.exposed { k.c.at(k.c.frame.to_sd(p.at), p.alt_m, p.t_ms).first_exposed } else { None };
        let at = |p: &Point, alt: f64| k.c.at(k.c.frame.to_sd(p.at), alt, p.t_ms).first_exposed;
        // A at its own height, and at the height it leaves on: a start under the ground is masked by it.
        let a = route.points.first().and_then(|p| {
            end(p).or_else(|| route.points.get(1).and_then(|q| q.exposed.then(|| at(p, q.alt_m)).flatten()))
        });
        let b = route.points.last().and_then(end);
        let said = match (a, b) {
            (_, Some(v)) => format!("B is inside {}'s reach", k.c.name(v)),
            (Some(v), None) => format!("Starts inside {}'s reach", k.c.name(v)),
            _ => "Inside a threat's reach".to_string(),
        };
        let line = format!("{said}: {:.0} s exposed", route.cost.exposed_s);
        out.note = if out.note.is_empty() { line } else { format!("{} · {line}", out.note) };
    }
    let refined_note = match route.refined_saving {
        Some(saved) => Some(format!("Smoothed (MINCO): {}", super::refine::saving_said(saved))),
        None if route.refine.contains("refine_accept") => Some("Not smoothed (MINCO): costs more than refine_accept allows".into()),
        None if !route.refine.is_empty() => Some("Not smoothed (MINCO): no flyable smooth route found".into()),
        None => None,
    };
    if let Some(line) = refined_note {
        out.note = if out.note.is_empty() { line } else { format!("{} · {line}", out.note) };
    }
    // How many other routes to list (`options`): 0, the plan alone.
    let wanted = num(r.settings, "options").unwrap_or(DEFAULT_OPTIONS).max(0.0).round() as usize;
    if !with_options || wanted == 0 {
        out.route = Some(route.explained(&k.c, r));
        return (out, Some(k));
    }
    // The options, side by side, as many as asked for in this order: other cost indices on the same corridor, the
    // direct line, and under avoid what allowing some exposure would save.
    let cis: Vec<f64> =
        OPTION_CIS.iter().copied().filter(|x| (x - ci).abs() > 0.05).take(MAX_OPTIONS.min(wanted)).collect();
    let with_direct = wanted > cis.len();
    let with_allow = wanted > cis.len() + with_direct as usize;
    let (variants, direct) = std::thread::scope(|s| {
        let hs: Vec<_> = cis
            .iter()
            .map(|&x| {
                let k = &k;
                let st = timed(x);
                s.spawn(move || {
                    let (_, _, o) = k.search(r, &st);
                    found(&o).map(|f| {
                        let mut d = describe_with(f, k, r, &st, &format!("ci {}", fmt_ci(x)));
                        d.settings = vec![("cost_index", x)];
                        d
                    })
                })
            })
            .collect();
        let d = s.spawn(|| {
            if !with_direct {
                return None;
            }
            let (k1, _) = Corridor::build(r, 1.0).ok()?;
            let st = at_ci(&base, r, ci);
            let (_, _, o) = k1.search(r, &st);
            Some(match found(&o) {
                Some(f) => describe_with(f, &k1, r, &st, "Direct"),
                // Listed all the same, with what closes it.
                None => Described {
                    label: "Direct".into(),
                    note: o.why_none.clone().unwrap_or_else(|| "No route".into()).trim_start_matches("No route: ").to_string(),
                    settings: Vec::new(),
                    points: Vec::new(),
                    cost: Costs::default(),
                    proven: false,
                    binding: Vec::new(),
                    refine: String::new(),
                    refined_saving: None,
                },
            })
        });
        // Under avoid: what allowing some exposure would save. Shown, not flown: flying it is a person's order.
        let allow = (with_allow && base.exposure_mode == ExposureMode::Avoid && k.c.has_threats()).then(|| {
            let secs = if base.exposure_allowance_s > 0.0 { base.exposure_allowance_s } else { ALLOW_S };
            let k = &k;
            let st = Settings { exposure_mode: ExposureMode::Minimise, exposure_allowance_s: secs, ..at_ci(&base, r, ci) };
            s.spawn(move || {
                let (_, _, o) = k.search(r, &st);
                found(&o).map(|f| {
                    let mut d = describe_with(f, k, r, &st, &format!("allow {secs:.0} s"));
                    d.settings = vec![("exposure_allowance_s", secs)];
                    d
                })
            })
        });
        let mut v: Vec<Option<Described>> = hs.into_iter().map(|h| h.join().expect("a search")).collect();
        if let Some(h) = allow {
            // Listed only where it is exposed and saves something.
            v.push(h.join().expect("a search").filter(|d| d.cost.exposed_s >= 0.5));
        }
        (v, d.join().expect("a search"))
    });
    for d in variants.into_iter().flatten() {
        if differs(&d, &route) {
            out.options.push(d);
        }
    }
    if let Some(d) = direct {
        out.options.push(d);
    }
    // Their binding limits again, now each has its own settings and the route its hold (step 4.4).
    let route = route.explained(&k.c, r);
    let opts = std::mem::take(&mut out.options);
    out.options = opts.into_iter().map(|d| if d.points.is_empty() { d } else { d.explained(&k.c, r) }).collect();
    out.route = Some(route);
    (out, Some(k))
}

/// A cost index as the options name it: "1.0", "0", "0.3".
pub fn fmt_ci(x: f64) -> String {
    if x == 0.0 { "0".into() } else if (x - x.round()).abs() < 1e-9 { format!("{x:.1}") } else { format!("{x}") }
}
