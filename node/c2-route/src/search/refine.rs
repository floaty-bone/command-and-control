//! The route refined in continuous space and time (ROUTE_PLANNING_NEXT §3, §5): the A*'s route taken as the first
//! guess of a MINCO trajectory (`crate::minco`, Wang et al., IEEE T-RO 2022) optimised for the same cost the search
//! prices (fuel, the cost index on time) plus its smoothness, within what the vehicle can fly and the air the A*
//! found clear. The A* stays: it finds the corridor and the topology (which side of the zone, which gap); this
//! removes the mesh's error (its zigzags and corner-cutting, its 250 m level steps), rides the wind it straddled,
//! and sets speed and height along the route instead of taking them from the tables.
//!
//! 1. **Priced the same.** `price` flies a polyline through the wind and the vehicle's model (`perf::leg`, legs of
//!    at most 2 km) and checks it against the compile (`Constraints::leg`), summing the search's terms: fuel, the
//!    cost index on each minute, hazards, exposure past its allowance, being seen, level changes and turns. The
//!    mesh's route is priced by it too, so the two are compared on one scale.
//! 2. **String-pulled.** The route's points are joined straight where the straight way is clear (the terrain, every
//!    hard limit; a threat's reach or a costed term only where the route itself is in one) and no steeper than the
//!    route climbs.
//! 3. **A safe corridor**, as GCOPTER's: about each straight stretch, a box as wide and as high as it stays clear
//!    (probed outwards, doubling then bisected, up to `refine_lateral` and `refine_vertical`), heights in it as the
//!    stretch's own, the terrain floor apart (a penalty of its own).
//! 4. **MINCO.** Each stretch cut into pieces of about `refine_piece`; the waypoints between them and every piece's
//!    duration are the variables. The cost: fuel burnt (the model's flow at the airspeed, climb rate and height each
//!    sample flies through the wind), the cost index on time, `refine_smoothness` on the jerk (or snap), and cubic
//!    penalties on leaving a box, the floor or the ceiling, airspeed and climb rate past their limits, and a bank,
//!    load factor or `refine_accel` past the vehicle's. L-BFGS, within `refine_budget`.
//! 5. **Flown as points.** The trajectory sampled every 100 m and thinned to within `refine_tolerance` (half of it
//!    in height, 3 m/s in airspeed): the polyline that is flown and checked.
//! 6. **Kept only if flyable.** The polyline priced (1): taken where it breaks nothing, keeps the reserve, is no more
//!    exposed, and costs no more than `refine_accept` over the search's route (whose corners are priced as turned on
//!    the spot). Otherwise tried again with tighter boxes and heavier penalties, and past that the search's route
//!    kept.

use std::time::Instant;

use super::plan::{Corridor, Request};
use super::{burn, turn, ExposureMode, Settings};
use crate::check::Waypoint;
use crate::compile::{Constraints, What};
use crate::geo::{leg as geo_leg, LatLon, Sd};
use crate::minco::{self, Lbfgs, Minco, V3};
use crate::perf::{self, air as atmos, Leg, Lift, Model, State};
use crate::settings::{Effective, Value};

/// The longest leg flown through one wind when pricing, metres.
const SUB_LEG_M: f64 = 2_000.0;
/// Samples a piece for the cost.
const SAMPLES: usize = 12;
/// The most pieces: a long route's are longer.
const MAX_PIECES: usize = 160;
/// The trajectory is sampled this often before thinning, metres.
const OUT_STEP_M: f64 = 100.0;
/// Kept over the terrain floor, metres, on the first try.
const FLOOR_MARGIN_M: f64 = 15.0;
/// Tries, each with tighter boxes and heavier penalties.
const ATTEMPTS: usize = 3;
/// Kept clear of a keep-out's buffer or a threat's reach, metres.
const CLEARANCE_M: f64 = 60.0;
/// The first box probe, metres.
const FIRST_PROBE_M: f64 = 25.0;
/// The penalties' weight on the first try, per second of a unit breach: the cost is in seconds of the route's own.
const PENALTY: f64 = 200.0;

/// `C2_REFINE_DEBUG` set: each try said on stderr.
fn debug() -> bool {
    std::env::var_os("C2_REFINE_DEBUG").is_some()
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

/// The refinement's settings (`settings::TABLE`, the search group).
#[derive(Debug, Clone, PartialEq)]
pub struct Refine {
    pub on: bool,
    /// MINCO's order: 3 minimises jerk, 4 snap.
    pub order: usize,
    pub smoothness: f64,
    pub budget_ms: f64,
    pub iterations: usize,
    pub piece_m: f64,
    pub lateral_m: f64,
    pub vertical_m: f64,
    pub tolerance_m: f64,
    pub accel_mps2: f64,
    /// The most the refined route may cost over the search's, a share: the search's corners are priced as turned on
    /// the spot, which no fixed wing can fly, so a smooth route may cost a little more and still be the one to fly.
    pub accept: f64,
}

impl Refine {
    pub fn from_settings(e: &Effective) -> Refine {
        let n = |k: &str, d: f64| num(e, k).unwrap_or(d);
        Refine {
            on: text(e, "refine") != Some("off"),
            order: if text(e, "refine_order") == Some("snap") { 4 } else { 3 },
            smoothness: n("refine_smoothness", 0.01).max(0.0),
            budget_ms: n("refine_budget", 3000.0).max(0.0),
            iterations: n("refine_iterations", 500.0).max(1.0) as usize,
            piece_m: n("refine_piece", 5000.0).max(200.0),
            lateral_m: n("refine_lateral", 3000.0).max(0.0),
            vertical_m: n("refine_vertical", 1500.0).max(0.0),
            tolerance_m: n("refine_tolerance", 20.0).max(1.0),
            accel_mps2: n("refine_accel", 2.0).max(0.1),
            accept: n("refine_accept", 3.0).max(0.0) / 100.0,
        }
    }
}

/// A polyline flown and priced as the search prices its joins.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Priced {
    /// What it breaks, where it can't be flown.
    pub refused: Option<String>,
    pub total: f64,
    pub fuel: f64,
    pub time_s: f64,
    pub soft: f64,
    pub exposure: f64,
    pub seen: f64,
    pub levels: f64,
    pub turns: f64,
    pub exposed_s: f64,
    pub visible_s: f64,
    /// At each point: when, what is left, and the state.
    pub t_ms: Vec<i64>,
    pub left: Vec<f64>,
    pub states: Vec<State>,
}

fn lerp_sd(a: Sd, b: Sd, f: f64) -> Sd {
    Sd::new(a.s + (b.s - a.s) * f, a.d + (b.d - a.d) * f)
}

/// Flies a whole route from the request's start and prices it: `price_from`, the exposure past its allowance, and
/// the reserve kept at B.
pub fn price(wps: &[Waypoint], k: &Corridor, r: &Request, set: &Settings) -> Priced {
    let mut out = price_from(wps, r.start, r.depart_ms, k, r, set);
    if out.refused.is_some() {
        return out;
    }
    let exposure = match set.exposure_mode {
        ExposureMode::Ignore => 0.0,
        _ => set.exposure_cost * (out.exposed_s - set.exposure_allowance_s).max(0.0),
    };
    out.total += exposure - out.exposure;
    out.exposure = exposure;
    if out.left.last().is_some_and(|&l| l < set.reserve - 1e-9) {
        out.refused = Some("Below its reserve at B".into());
        out.total = f64::INFINITY;
    }
    out
}

/// Flies a polyline from `state` at `t0_ms` and prices it as the search prices its joins, its exposure at
/// `exposure_cost` a second (a part of a route has no allowance of its own). A leg straight up or down is flown at
/// the climb or descent limit: a rotorcraft's by its model, a jet's in the hover (a VTOL's take-off and landing).
pub fn price_from(wps: &[Waypoint], state: State, t0_ms: i64, k: &Corridor, r: &Request, set: &Settings) -> Priced {
    let c = &k.c;
    let m = r.model;
    let jet = matches!(m.lift, Lift::Jet(_));
    let mut state = state;
    let mut out = Priced::default();
    let mut t = t0_ms;
    out.t_ms.push(t);
    out.left.push(m.left(&state));
    out.states.push(state);
    let mut prev_course: Option<f64> = None;
    let (mut turned, mut climbed) = (0.0, 0.0);
    let refuse = |mut out: Priced, why: String| {
        out.refused = Some(why);
        out.total = f64::INFINITY;
        out
    };
    for i in 1..wps.len() {
        let (a, b) = (wps[i - 1], wps[i]);
        let (dist, course) = geo_leg(a.at, b.at);
        let dh = b.alt_m - a.alt_m;
        if dist < 1.0 {
            // Straight up or down where it is.
            let rate = if dh >= 0.0 { set.climb_mps } else { set.descent_mps };
            let secs = dh.abs() / rate.max(0.1);
            let air = k.air.at(c.frame.to_sd(a.at), (a.alt_m + b.alt_m) / 2.0, t);
            let flown = if jet {
                perf::hover(m, &state, secs, (a.alt_m + b.alt_m) / 2.0, air.temp_c)
            } else {
                let leg = Leg { distance_m: 0.0, course_deg: 0.0, alt_from_m: a.alt_m, alt_to_m: b.alt_m };
                perf::leg(m, &state, &leg, &air.wind, air.temp_c, 0.0)
            };
            let flown = match flown {
                Ok(f) => f,
                Err(e) => return refuse(out, e.why),
            };
            let t1 = t + (flown.time_s * 1000.0).round() as i64;
            let p = c.frame.to_sd(a.at);
            let lc = c.leg(p, a.alt_m, t, p, b.alt_m, t1);
            if let Some((blk, _)) = lc.blocked {
                return refuse(out, c.describe(&blk));
            }
            out.fuel += flown.used;
            out.time_s += flown.time_s;
            out.soft += lc.cost;
            out.exposed_s += lc.exposed_s;
            out.visible_s += lc.visible_s;
            state = flown.end;
            t = t1;
            out.t_ms.push(t);
            out.left.push(m.left(&state));
            out.states.push(state);
            continue;
        }
        if b.airspeed_mps < set.airspeed_min - 0.5 || b.airspeed_mps > set.airspeed_max + 0.5 {
            return refuse(out, format!("{:.0} m/s is outside {:.0}-{:.0} m/s", b.airspeed_mps, set.airspeed_min, set.airspeed_max));
        }
        let (sa, sb) = (c.frame.to_sd(a.at), c.frame.to_sd(b.at));
        let n = ((dist / SUB_LEG_M).ceil() as usize).max(1);
        let mut ll0 = a.at;
        let mut end_course = course;
        for j in 0..n {
            let (f0, f1) = (j as f64 / n as f64, (j + 1) as f64 / n as f64);
            let (p0, p1) = (lerp_sd(sa, sb, f0), lerp_sd(sa, sb, f1));
            let ll1 = if j + 1 == n { b.at } else { c.frame.to_latlon(p1) };
            let (d, crs) = if n == 1 { (dist, course) } else { geo_leg(ll0, ll1) };
            let (alt0, alt1) = (a.alt_m + dh * f0, a.alt_m + dh * f1);
            let mid = lerp_sd(p0, p1, 0.5);
            let air = k.air.at(mid, (alt0 + alt1) / 2.0, t);
            let leg = Leg { distance_m: d, course_deg: crs, alt_from_m: alt0, alt_to_m: alt1 };
            let flown = match perf::leg(m, &state, &leg, &air.wind, air.temp_c, b.airspeed_mps) {
                Ok(f) => f,
                Err(e) => return refuse(out, e.why),
            };
            let rate = if flown.time_s > 0.0 { (alt1 - alt0) / flown.time_s } else { 0.0 };
            if rate > set.climb_mps + 0.05 || -rate > set.descent_mps + 0.05 {
                return refuse(out, format!("Climbs at {rate:.1} m/s, past its limit"));
            }
            let t1 = t + (flown.time_s * 1000.0).round() as i64;
            let lc = c.leg(p0, alt0, t, p1, alt1, t1);
            if let Some((blk, _)) = lc.blocked {
                return refuse(out, c.describe(&blk));
            }
            out.fuel += flown.used;
            out.time_s += flown.time_s;
            out.soft += lc.cost;
            out.exposed_s += lc.exposed_s;
            out.visible_s += lc.visible_s;
            out.seen += set.visibility_cost * lc.visible_s
                + set.masking_bonus * flown.used / flown.time_s.max(1e-6) * lc.unhidden_s;
            state = flown.end;
            t = t1;
            if d >= 1.0 {
                if j == 0
                    && let Some(pc) = prev_course
                {
                    turned += turn(pc, crs);
                }
                end_course = (geo_leg(ll1, ll0).1 + 180.0).rem_euclid(360.0);
            }
            ll0 = ll1;
        }
        prev_course = Some(end_course);
        // A level change is priced a band at a time, as the search's: by the metre climbed or descended across the
        // ground (not on the spot, as the search's change at A isn't).
        climbed += dh.abs();
        out.t_ms.push(t);
        out.left.push(m.left(&state));
        out.states.push(state);
    }
    out.turns = set.turn_cost * turned / 90.0;
    out.levels = set.level_change_cost * climbed / c.params.band_step.max(1.0);
    out.exposure = match set.exposure_mode {
        ExposureMode::Ignore => 0.0,
        _ => set.exposure_cost * out.exposed_s,
    };
    out.total =
        out.fuel + set.cost_index * out.time_s / 60.0 + out.soft + out.exposure + out.seen + out.levels + out.turns;
    out
}

// ---------------------------------------------------------------------------------------------------------------
// The safe corridor

/// A point of the route in the frame, with its height and time.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Node3 {
    p: Sd,
    h: f64,
    t: i64,
}

/// What a probe may not enter besides a hard limit: a threat's reach, a costed term (where the route stays out).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Strict {
    exposure: bool,
    soft: bool,
    /// A keep-out's soft band (`zone_soft_band`), apart from the weather's costed terms.
    zone: bool,
}

/// Whether a point is in a costed term other than a zone's soft band: the weather's.
fn weather_soft(h: &crate::compile::Here) -> bool {
    let s = h.soft;
    s.icing || s.turbulence || s.convection || s.precipitation || s.gust
}

/// Whether a straight way is clear, sampled every `step`: inside the corridor, no hard limit and, where strict, no
/// reach or costed term. With `terrain` false (a box's probe) it is read no lower than the floor, and keep-outs and
/// threats' reaches don't close it: those three are penalties of their own, by their distance (`Problem::density`),
/// so a box isn't cut to nothing beside a zone the route skirts.
#[allow(clippy::too_many_arguments)]
fn clear(c: &Constraints, a: Node3, b: Node3, dy: (Sd, f64), dz: f64, strict: Strict, terrain: bool, step: f64) -> bool {
    let (p0, p1) = (Sd::new(a.p.s + dy.0.s * dy.1, a.p.d + dy.0.d * dy.1), Sd::new(b.p.s + dy.0.s * dy.1, b.p.d + dy.0.d * dy.1));
    let len = p0.dist(p1);
    let n = ((len / step).ceil() as usize).max(1);
    let course = (len > 1e-6).then(|| Sd::new(p1.s - p0.s, p1.d - p0.d));
    for i in 0..=n {
        let f = i as f64 / n as f64;
        let p = lerp_sd(p0, p1, f);
        if !in_corridor(c, p) {
            if debug() && std::env::var_os("C2_REFINE_FAIL").is_some() && !terrain {
                eprintln!("      out of the corridor at {p:?}");
            }
            return false;
        }
        let mut h = a.h + dz + (b.h - a.h) * f;
        if !terrain && let Some(fl) = c.floor(p) {
            h = h.max(fl + 1.0);
        }
        let t = a.t + ((b.t - a.t) as f64 * f).round() as i64;
        let here = c.at_course(p, h, t, course);
        if debug() && std::env::var_os("C2_REFINE_PROBES").is_some() {
            eprintln!("      probe {p:?} h {h:.0} t {t}: blocked {:?} exposed {} soft {:?} rate {:.3}", here.blocked, here.exposed, here.soft, here.rate);
        }
        let fielded = !terrain;
        let soft = if fielded { weather_soft(&here) } else { here.soft.any() || here.rate > 0.0 };
        if here.blocked.is_some_and(|b| !(fielded && b.what == What::KeepOut))
            || (!fielded && strict.exposure && here.exposed > 0)
            || (strict.soft && soft)
        {
            if debug() && std::env::var_os("C2_REFINE_FAIL").is_some() && !terrain {
                eprintln!("      closed at {p:?} h {h:.0}: {:?} soft {soft} exposed {}", here.blocked, here.exposed);
            }
            return false;
        }
    }
    true
}

/// Whether a point is in the corridor, to a metre: a route the search ran along its edge is in it.
fn in_corridor(c: &Constraints, p: Sd) -> bool {
    c.tube.holds(p, 1.0)
}

/// Whether the way itself is in a threat's reach or a costed term anywhere.
fn touches(c: &Constraints, a: Node3, b: Node3, step: f64) -> Strict {
    let len = a.p.dist(b.p);
    let n = ((len / step).ceil() as usize).max(1);
    let course = (len > 1e-6).then(|| Sd::new(b.p.s - a.p.s, b.p.d - a.p.d));
    let (mut exposed, mut soft, mut zone) = (false, false, false);
    for i in 0..=n {
        let f = i as f64 / n as f64;
        let p = lerp_sd(a.p, b.p, f);
        let t = a.t + ((b.t - a.t) as f64 * f).round() as i64;
        let here = c.at_course(p, a.h + (b.h - a.h) * f, t, course);
        exposed |= here.exposed > 0;
        soft |= weather_soft(&here);
        zone |= here.soft.zone;
    }
    Strict { exposure: exposed, soft, zone }
}

/// How far `ok` holds from 0 out to `max`: doubling from `FIRST_PROBE_M`, then bisected three times.
fn reach(ok: impl Fn(f64) -> bool, max: f64) -> f64 {
    if max <= 0.0 {
        return 0.0;
    }
    let (mut good, mut x) = (0.0, FIRST_PROBE_M.min(max));
    let bad = loop {
        if !ok(x) {
            break x;
        }
        good = x;
        if x >= max {
            return max;
        }
        x = (2.0 * x).min(max);
    };
    let (mut lo, mut hi) = (good, bad);
    for _ in 0..3 {
        let mid = 0.5 * (lo + hi);
        if ok(mid) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo
}

/// The box about one straight stretch: across it (`side`, signed) and above and below its own heights, how far it
/// stays clear.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Box3 {
    a: Sd,
    ha: f64,
    hb: f64,
    len: f64,
    along: Sd,
    side: Sd,
    y: (f64, f64),
    z: (f64, f64),
    /// What the stretch itself keeps out of: a threat's reach is then a penalty about it.
    strict: Strict,
    /// The margin it keeps from keep-outs' soft bands and threats' reaches: what the stretch itself keeps, up to
    /// `CLEARANCE_M` (a route the search squeezed through a gap has less room than that).
    margin: f64,
}

impl Box3 {
    fn build(c: &Constraints, a: Node3, b: Node3, rs: &Refine, step: f64) -> Box3 {
        let len = a.p.dist(b.p);
        let along = if len > 1e-6 { Sd::new((b.p.s - a.p.s) / len, (b.p.d - a.p.d) / len) } else { Sd::new(1.0, 0.0) };
        let side = Sd::new(-along.d, along.s);
        // Strict where the stretch itself keeps out of reaches and costed terms.
        let t = touches(c, a, b, step);
        let strict = Strict { exposure: !t.exposure, soft: !t.soft, zone: !t.zone };
        let probe = |y: f64, z: f64| clear(c, a, b, (side, y), z, strict, false, step);
        let zh = reach(|z| probe(0.0, z), rs.vertical_m);
        let zl = -reach(|z| probe(0.0, -z), rs.vertical_m);
        let across = |sign: f64| reach(|y| probe(sign * y, zl) && probe(sign * y, 0.0) && probe(sign * y, zh), rs.lateral_m);
        let (yr, yl) = (across(1.0), -across(-1.0));
        // The least clearance the stretch keeps, past each soft band (a keep-out's) or reach (a threat's).
        let n = ((len / step).ceil() as usize).max(1);
        let mut margin = CLEARANCE_M;
        for i in 0..=n {
            let f = i as f64 / n as f64;
            let t_ = a.t + ((b.t - a.t) as f64 * f).round() as i64;
            for (_, threat, dist) in c.clearances(lerp_sd(a.p, b.p, f), a.h + (b.h - a.h) * f, t_) {
                let band = if !threat && strict.zone { c.params.zone_soft } else { 0.0 };
                if !threat || strict.exposure {
                    margin = margin.min((dist - band).max(0.0));
                }
            }
        }
        Box3 { a: a.p, ha: a.h, hb: b.h, len, along, side, y: (yl, yr), z: (zl, zh), strict, margin }
    }

    /// Shrunk by `k` (0–1) and a margin, for a later try.
    fn shrunk(&self, k: f64, margin: f64) -> Box3 {
        let s = |lo: f64, hi: f64| ((lo * k + margin).min(0.0), (hi * k - margin).max(0.0));
        Box3 { y: s(self.y.0, self.y.1), z: s(self.z.0, self.z.1), ..*self }
    }
}

/// The furthest point each point can be joined to straight, by bisection: the route string-pulled.
fn shortcut(c: &Constraints, pts: &[Node3], step: f64) -> Vec<usize> {
    let n = pts.len();
    // Each leg's grade, and whether it is in a reach or a costed term.
    let grade: Vec<f64> = pts.windows(2).map(|w| (w[1].h - w[0].h).abs() / w[0].p.dist(w[1].p).max(1e-6)).collect();
    let marks: Vec<Strict> = pts.windows(2).map(|w| touches(c, w[0], w[1], step)).collect();
    let ok = |i: usize, j: usize| -> bool {
        if j == i + 1 {
            return true;
        }
        let (a, b) = (pts[i], pts[j]);
        let horiz = a.p.dist(b.p);
        if horiz < 1.0 || (i..j).any(|l| pts[l].p.dist(pts[l + 1].p) < 1.0) {
            return false;
        }
        let steepest = (i..j).map(|l| grade[l]).fold(0.0, f64::max);
        if (b.h - a.h).abs() / horiz > steepest + 1e-9 {
            return false;
        }
        let strict = Strict {
            exposure: !(i..j).any(|l| marks[l].exposure),
            soft: !(i..j).any(|l| marks[l].soft || marks[l].zone),
            zone: !(i..j).any(|l| marks[l].zone),
        };
        clear(c, a, b, (Sd::new(0.0, 0.0), 0.0), 0.0, strict, true, step)
    };
    let mut out = vec![0];
    let mut i = 0;
    while i + 1 < n {
        let mut lo = i + 1;
        if ok(i, n - 1) {
            lo = n - 1;
        } else {
            let mut hi = n - 1;
            while hi - lo > 1 {
                let mid = (lo + hi) / 2;
                if ok(i, mid) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
        }
        out.push(lo);
        i = lo;
    }
    out
}

// ---------------------------------------------------------------------------------------------------------------
// The optimisation

/// One piece of the trajectory: its box, the state it starts in, and the frame's east and north there.
#[derive(Debug, Clone, Copy)]
struct Piece {
    bx: usize,
    state: State,
    east: Sd,
    north: Sd,
}

/// Everything the cost reads.
struct Problem<'a> {
    k: &'a Corridor,
    m: &'a Model,
    set: &'a Settings,
    rs: &'a Refine,
    boxes: Vec<Box3>,
    pieces: Vec<Piece>,
    /// Metres and seconds a unit.
    l: f64,
    tau0: f64,
    t0_ms: i64,
    /// The cost a second of the mesh's route: fuel and time are counted in seconds of it.
    sigma: f64,
    /// The effort's weight, so the first guess's effort is `smoothness` of its cost.
    w_effort: f64,
    rho: f64,
    floor_margin: f64,
    /// The burn a second where the model refuses a sample's flight (it is penalised elsewhere).
    fallback_rate: f64,
    head: [V3; 3],
    tail: [V3; 3],
    tally_on: bool,
    tally: std::cell::RefCell<Vec<(&'static str, f64, usize)>>,
    sample: std::cell::Cell<usize>,
}

/// A cubic penalty on a breach `x` (units of breach) and its derivative.
fn cubic(x: f64) -> (f64, f64) {
    if x > 0.0 { (x * x * x, 3.0 * x * x) } else { (0.0, 0.0) }
}

/// Adds a penalty `amount` (its value and slope, per unit of breach) along `dir` (the breach's gradient by
/// position, per `scale` metres) to a sample's cost and gradient.
fn penalise(f: &mut f64, gp: &mut V3, rho: f64, amount: (f64, f64), scale: f64, dir: [f64; 3]) {
    if amount.0 > 0.0 {
        *f += rho * amount.0;
        for d in 0..3 {
            gp[d] += rho * amount.1 / scale * dir[d];
        }
    }
}

/// What one sample costs a second, and its gradient by position, velocity and acceleration (metres, seconds).
struct Density {
    f: f64,
    gp: V3,
    gv: V3,
    ga: V3,
}

impl Problem<'_> {
    /// With `C2_REFINE_DEBUG`, what each part of the cost has added so far (cumulative within a sample).
    fn mark(&self, part: &'static str, f: f64) {
        if self.tally_on {
            let mut t = self.tally.borrow_mut();
            let before: f64 = t.iter().filter(|x| x.2 == self.sample.get()).map(|x| x.1).sum();
            t.push((part, f - before, self.sample.get()));
        }
    }

    fn minco(&self) -> Minco {
        Minco::new(self.rs.order, &self.head, &self.tail)
    }

    fn rate(&self, st: &State, v: f64, vs: f64, h: f64, temp: Option<f64>) -> Option<f64> {
        let air = atmos::at(h, temp);
        self.m.point(st, &air, v, vs).ok().map(|p| p.rate / 3600.0)
    }

    fn wind_sd(&self, pc: &Piece, p: Sd, h: f64, t: i64) -> (Sd, Option<f64>) {
        let a = self.k.air.at(p, h, t);
        let w = a.wind;
        (Sd::new(pc.east.s * w.east_mps + pc.north.s * w.north_mps, pc.east.d * w.east_mps + pc.north.d * w.north_mps), a.temp_c)
    }

    fn density(&self, i: usize, p: V3, v: V3, a: V3, t: i64) -> Density {
        let (set, pc) = (self.set, &self.pieces[i]);
        let bx = &self.boxes[pc.bx];
        let c = &self.k.c;
        let (mut f, mut gp, mut gv, mut ga) = (0.0, [0.0; 3], [0.0; 3], [0.0; 3]);
        let rho = self.rho;
        let here = Sd::new(p[0], p[1]);
        // The air: the wind and its gradient, for the airspeed.
        let (w, temp) = self.wind_sd(pc, here, p[2], t);
        let dx = 500.0;
        let (ws, _) = self.wind_sd(pc, Sd::new(p[0] + dx, p[1]), p[2], t);
        let (wd, _) = self.wind_sd(pc, Sd::new(p[0], p[1] + dx), p[2], t);
        let (wh, _) = self.wind_sd(pc, here, p[2] + 50.0, t);
        let dw = [
            [(ws.s - w.s) / dx, (ws.d - w.d) / dx],
            [(wd.s - w.s) / dx, (wd.d - w.d) / dx],
            [(wh.s - w.s) / 50.0, (wh.d - w.d) / 50.0],
        ];
        let (ux, uy) = (v[0] - w.s, v[1] - w.d);
        let airspeed = ux.hypot(uy).max(1e-6);
        let vs = v[2];
        // Fuel: the model's flow at the airspeed and the rate its energy height changes (the energy-height method:
        // climbing and speeding up both take thrust, vs + V·dV/dt / g), its gradient by finite differences, held to
        // the limits it is flown within.
        let (lo_v, hi_v) = (set.airspeed_min, set.airspeed_max);
        let vc = airspeed.clamp(lo_v, hi_v.max(lo_v));
        let g0 = atmos::G;
        let energy_rate = vs + (ux * a[0] + uy * a[1]) / g0;
        let span = set.climb_mps.max(set.descent_mps) * 2.0;
        let ec = energy_rate.clamp(-span, span);
        let mut g_air = 0.0;
        let mut g_vs = 0.0;
        let mut g_e = 0.0;
        match self.rate(&pc.state, vc, ec, p[2], temp) {
            Some(r0) => {
                let fd = |dv: f64, de: f64, dh: f64| self.rate(&pc.state, vc + dv, ec + de, p[2] + dh, temp).map(|r| r - r0);
                f += r0 / self.sigma;
                if airspeed > lo_v && airspeed < hi_v {
                    let step = if vc + 0.5 <= hi_v { 0.5 } else { -0.5 };
                    g_air += fd(step, 0.0, 0.0).map_or(0.0, |d| d / step) / self.sigma;
                }
                if energy_rate.abs() < span {
                    let step = if ec + 0.1 <= span { 0.1 } else { -0.1 };
                    g_e = fd(0.0, step, 0.0).map_or(0.0, |d| d / step) / self.sigma;
                }
                gp[2] += fd(0.0, 0.0, 20.0).map_or(0.0, |d| d / 20.0) / self.sigma;
            }
            None => f += self.fallback_rate / self.sigma,
        }
        self.mark("fuel", f);
        // The energy rate's gradient: by the climb rate, by the air velocity and acceleration, and by position through
        // the wind.
        g_vs += g_e;
        gv[0] += g_e * a[0] / g0;
        gv[1] += g_e * a[1] / g0;
        ga[0] += g_e * ux / g0;
        ga[1] += g_e * uy / g0;
        for (axis, dwa) in dw.iter().enumerate() {
            gp[axis] += -g_e * (a[0] * dwa[0] + a[1] * dwa[1]) / g0;
        }
        // Airspeed within its limits, with half a metre a second to spare.
        let (pl, dl) = cubic(lo_v + 0.5 - airspeed);
        let (ph, dh) = cubic(airspeed - (hi_v - 0.5));
        f += rho * (pl + ph);
        g_air += rho * (dh - dl);
        self.mark("airspeed", f);
        // The climb and descent rates, with 5% to spare.
        let (pc_, dc) = cubic((vs - 0.95 * set.climb_mps) / 0.5);
        let (pd, dd) = cubic((-vs - 0.95 * set.descent_mps) / 0.5);
        f += rho * (pc_ + pd);
        g_vs += rho * (dc - dd) / 0.5;
        // The airspeed's gradient: by velocity, and by position through the wind.
        gv[0] += g_air * ux / airspeed;
        gv[1] += g_air * uy / airspeed;
        for (axis, dwa) in dw.iter().enumerate() {
            gp[axis] += -g_air * (ux * dwa[0] + uy * dwa[1]) / airspeed;
        }
        self.mark("climb", f);
        // Level changes, a band at a time as the search prices them: by the metre climbed or descended.
        let k_level = set.level_change_cost / c.params.band_step.max(1.0) / self.sigma;
        let soft_vs = (vs * vs + 0.01).sqrt();
        f += k_level * soft_vs;
        g_vs += k_level * vs / soft_vs;
        gv[2] += g_vs;
        self.mark("levels", f);
        // Turns: `turn_cost` on each 90°, the heading's rate being the lateral acceleration over the speed.
        let k_turn = set.turn_cost / 90.0 * 180.0 / std::f64::consts::PI / self.sigma;
        let speed_h = v[0].hypot(v[1]);
        if k_turn > 0.0 && speed_h > 1.0 {
            let lat = (v[0] * a[1] - v[1] * a[0]) / speed_h;
            let soft = (lat * lat + 1e-4).sqrt();
            f += k_turn * soft / speed_h;
            let d_lat = k_turn * lat / (soft * speed_h);
            ga[0] += d_lat * (-v[1] / speed_h);
            ga[1] += d_lat * (v[0] / speed_h);
            let s2 = speed_h * speed_h;
            gv[0] += d_lat * (a[1] / speed_h - lat * v[0] / s2) - k_turn * soft * v[0] / (s2 * speed_h);
            gv[1] += d_lat * (-a[0] / speed_h - lat * v[1] / s2) - k_turn * soft * v[1] / (s2 * speed_h);
        }
        self.mark("turns", f);
        // Turns: the bank and load factor a level turn at this lateral acceleration takes.
        let lim = &self.m.limits;
        let g = atmos::G;
        let a_lat_max = 0.9 * g * lim.bank_deg.to_radians().tan().min((lim.load_factor_max.powi(2) - 1.0).max(0.0).sqrt());
        let speed = v[0].hypot(v[1]);
        if speed > 1.0 {
            let (tx, ty) = (v[0] / speed, v[1] / speed);
            let a_lat = (v[0] * a[1] - v[1] * a[0]) / speed;
            let (pl, dl) = cubic((a_lat.abs() - a_lat_max) / 0.5);
            if pl > 0.0 {
                let k = rho * dl / 0.5 * a_lat.signum();
                f += rho * pl;
                ga[0] += k * (-v[1] / speed);
                ga[1] += k * (v[0] / speed);
                gv[0] += k * (a[1] / speed - a_lat * v[0] / (speed * speed));
                gv[1] += k * (-a[0] / speed - a_lat * v[1] / (speed * speed));
            }
            let a_tan = a[0] * tx + a[1] * ty;
            let (pt, dt) = cubic((a_tan.abs() - self.rs.accel_mps2) / 0.5);
            if pt > 0.0 {
                let k = rho * dt / 0.5 * a_tan.signum();
                f += rho * pt;
                ga[0] += k * tx;
                ga[1] += k * ty;
                gv[0] += k * (a[0] - a_tan * tx) / speed;
                gv[1] += k * (a[1] - a_tan * ty) / speed;
            }
        } else {
            let ah = a[0].hypot(a[1]).max(1e-9);
            let (pl, dl) = cubic((ah - a_lat_max) / 0.5);
            f += rho * pl;
            ga[0] += rho * dl / 0.5 * a[0] / ah;
            ga[1] += rho * dl / 0.5 * a[1] / ah;
        }
        let (pz, dz) = cubic((a[2].abs() - self.rs.accel_mps2) / 0.5);
        f += rho * pz;
        ga[2] += rho * dz / 0.5 * a[2].signum();
        self.mark("accel", f);
        // The box: along, across, and above and below the stretch's own heights.
        let rel = Sd::new(p[0] - bx.a.s, p[1] - bx.a.d);
        let u = rel.s * bx.along.s + rel.d * bx.along.d;
        let y = rel.s * bx.side.s + rel.d * bx.side.d;
        penalise(&mut f, &mut gp, rho, cubic((y - bx.y.1) / 10.0), 10.0, [bx.side.s, bx.side.d, 0.0]);
        penalise(&mut f, &mut gp, rho, cubic((bx.y.0 - y) / 10.0), 10.0, [-bx.side.s, -bx.side.d, 0.0]);
        if bx.len > 1.0 {
            penalise(&mut f, &mut gp, rho, cubic(-u / 10.0), 10.0, [-bx.along.s, -bx.along.d, 0.0]);
            penalise(&mut f, &mut gp, rho, cubic((u - bx.len) / 10.0), 10.0, [bx.along.s, bx.along.d, 0.0]);
        }
        let frac = if bx.len > 1.0 { (u / bx.len).clamp(0.0, 1.0) } else { 0.0 };
        let slope = if bx.len > 1.0 && u > 0.0 && u < bx.len { (bx.hb - bx.ha) / bx.len } else { 0.0 };
        let z = p[2] - (bx.ha + (bx.hb - bx.ha) * frac);
        let dz_dp = [-slope * bx.along.s, -slope * bx.along.d, 1.0];
        penalise(&mut f, &mut gp, rho, cubic((z - bx.z.1) / 5.0), 5.0, dz_dp);
        penalise(&mut f, &mut gp, rho, cubic((bx.z.0 - z) / 5.0), 5.0, [-dz_dp[0], -dz_dp[1], -1.0]);
        self.mark("box", f);
        // Keep-outs (past their buffer) and, where the stretch keeps out of them, threats' reaches: by their distance,
        // with a margin, its gradient across the ground by finite differences.
        let near = c.clearances(here, p[2], t);
        for &(vol, threat, dist) in &near {
            if threat && !bx.strict.exposure {
                continue;
            }
            // Out of a keep-out's soft band too, where the stretch keeps out of it.
            let band = if !threat && bx.strict.zone { c.params.zone_soft } else { 0.0 };
            let breach = bx.margin + band - dist;
            if breach <= 0.0 {
                continue;
            }
            let e = 25.0;
            let at = |q: Sd| c.clearances(q, p[2], t).iter().find(|x| x.0 == vol).map_or(dist, |x| x.2);
            let ds = (at(Sd::new(p[0] + e, p[1])) - at(Sd::new(p[0] - e, p[1]))) / (2.0 * e);
            let dd = (at(Sd::new(p[0], p[1] + e)) - at(Sd::new(p[0], p[1] - e))) / (2.0 * e);
            penalise(&mut f, &mut gp, rho, cubic(breach / 10.0), 10.0, [-ds, -dd, 0.0]);
        }
        self.mark("clearance", f);
        // The terrain floor and the ceiling.
        if let Some(fl) = c.floor(here) {
            let breach = fl + self.floor_margin - p[2];
            if breach > -50.0 {
                let e = 100.0;
                let at = |s: f64, d: f64| c.floor(Sd::new(s, d)).unwrap_or(fl);
                let fs = (at(p[0] + e, p[1]) - at(p[0] - e, p[1])) / (2.0 * e);
                let fdd = (at(p[0], p[1] + e) - at(p[0], p[1] - e)) / (2.0 * e);
                penalise(&mut f, &mut gp, rho, cubic(breach / 5.0), 5.0, [fs, fdd, -1.0]);
            }
        }
        penalise(&mut f, &mut gp, rho, cubic((p[2] - c.params.ceiling) / 5.0), 5.0, [0.0, 0.0, 1.0]);
        self.mark("floor+ceiling", f);
        Density { f, gp, gv, ga }
    }

    /// The cost of variables `x` (scaled waypoints, then each piece's free time variable) and its gradient.
    fn cost(&self, mc: &mut Minco, x: &[f64], g: &mut [f64]) -> f64 {
        let m = self.pieces.len();
        let q: Vec<V3> = (0..m - 1).map(|i| [x[3 * i], x[3 * i + 1], x[3 * i + 2]]).collect();
        let taus = &x[3 * (m - 1)..];
        let t: Vec<f64> = taus.iter().map(|&tau| minco::duration(tau)).collect();
        mc.set(&q, &t);
        let n = mc.n;
        let mut gc = vec![[0.0; 3]; n * m];
        let mut gt = vec![0.0; m];
        let mut total = self.w_effort * mc.energy();
        mc.add_energy_grad(self.w_effort, &mut gc, &mut gt);
        // Time, at the cost index, in seconds of the route's cost.
        let per_s = self.set.cost_index / 60.0 / self.sigma;
        for i in 0..m {
            total += per_s * self.tau0 * t[i];
            gt[i] += per_s * self.tau0;
        }
        let (l, tau0) = (self.l, self.tau0);
        let mut b = [vec![0.0; n], vec![0.0; n], vec![0.0; n]];
        let mut elapsed = 0.0;
        for i in 0..m {
            let ti = t[i];
            for j in 0..=SAMPLES {
                let s = ti * j as f64 / SAMPLES as f64;
                let w = if j == 0 || j == SAMPLES { 0.5 } else { 1.0 } * ti / SAMPLES as f64;
                for (r, br) in b.iter_mut().enumerate() {
                    minco::basis(n, r, s, br);
                }
                let (p, v, a, jk) = (mc.eval(i, s, 0), mc.eval(i, s, 1), mc.eval(i, s, 2), mc.eval(i, s, 3));
                let sc = |x: V3, k: f64| [x[0] * k, x[1] * k, x[2] * k];
                let t_ms = self.t0_ms + ((elapsed + s) * tau0 * 1000.0).round() as i64;
                self.sample.set(self.sample.get() + 1);
                let d = self.density(i, sc(p, l), sc(v, l / tau0), sc(a, l / (tau0 * tau0)), t_ms);
                total += w * tau0 * d.f;
                let (gp, gv, ga) = (sc(d.gp, l), sc(d.gv, l / tau0), sc(d.ga, l / (tau0 * tau0)));
                for kk in 0..n {
                    let e = &mut gc[n * i + kk];
                    for dim in 0..3 {
                        e[dim] += w * tau0 * (b[0][kk] * gp[dim] + b[1][kk] * gv[dim] + b[2][kk] * ga[dim]);
                    }
                }
                let dot = |x: V3, y: V3| x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
                gt[i] += tau0 * d.f * w / ti + w * tau0 * (dot(gp, v) + dot(gv, a) + dot(ga, jk)) * j as f64 / SAMPLES as f64;
            }
            elapsed += ti;
        }
        let mut gq = vec![[0.0; 3]; m - 1];
        mc.propagate(&gc, &mut gt, &mut gq);
        for i in 0..m - 1 {
            g[3 * i..3 * i + 3].copy_from_slice(&gq[i]);
        }
        for i in 0..m {
            g[3 * (m - 1) + i] = gt[i] * minco::duration_grad(taus[i]);
        }
        total
    }
}

/// The refined route's points between its first and last moving point, from the optimised trajectory: sampled, then
/// thinned to within `tol` metres across, half of it in height and 3 m/s in airspeed.
fn thin(pb: &Problem, mc: &Minco, tol: f64) -> Vec<(Sd, f64, f64)> {
    let (l, tau0) = (pb.l, pb.tau0);
    // (place, height, airspeed of the stretch to it)
    let mut pts: Vec<(Sd, f64, f64)> = Vec::new();
    let mut elapsed = 0.0;
    for i in 0..mc.pieces() {
        let ti = mc.durations()[i];
        let len = {
            let (a, b) = (mc.eval(i, 0.0, 0), mc.eval(i, ti, 0));
            l * ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
        };
        let k = ((len / OUT_STEP_M).ceil() as usize).max(2);
        for j in usize::from(i > 0)..=k {
            let s = ti * j as f64 / k as f64;
            let (p, v) = (mc.eval(i, s, 0), mc.eval(i, s, 1));
            let sd = Sd::new(p[0] * l, p[1] * l);
            let t = pb.t0_ms + ((elapsed + s) * tau0 * 1000.0).round() as i64;
            let (w, _) = pb.wind_sd(&pb.pieces[i], sd, p[2] * l, t);
            let air = (v[0] * l / tau0 - w.s).hypot(v[1] * l / tau0 - w.d);
            pts.push((sd, p[2] * l, air));
        }
        elapsed += ti;
    }
    let tol_h = (tol / 2.0).max(5.0);
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    if let Some(k) = keep.last_mut() {
        *k = true;
    }
    let mut stack = vec![(0, pts.len() - 1)];
    while let Some((i, j)) = stack.pop() {
        if j <= i + 1 {
            continue;
        }
        let (a, b) = (pts[i], pts[j]);
        let len = a.0.dist(b.0);
        let mean_air = pts[i + 1..=j].iter().map(|p| p.2).sum::<f64>() / (j - i) as f64;
        let (mut worst, mut at) = (1.0, None);
        for (m, p) in pts.iter().enumerate().take(j).skip(i + 1) {
            let f = if len > 1e-6 {
                (((p.0.s - a.0.s) * (b.0.s - a.0.s) + (p.0.d - a.0.d) * (b.0.d - a.0.d)) / (len * len)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let on = lerp_sd(a.0, b.0, f);
            let e = (p.0.dist(on) / tol).max((p.1 - (a.1 + (b.1 - a.1) * f)).abs() / tol_h).max((p.2 - mean_air).abs() / 3.0);
            if e > worst {
                worst = e;
                at = Some(m);
            }
        }
        if let Some(m) = at {
            keep[m] = true;
            stack.push((i, m));
            stack.push((m, j));
        }
    }
    let idx: Vec<usize> = (0..pts.len()).filter(|&i| keep[i]).collect();
    idx.iter()
        .enumerate()
        .map(|(n, &i)| {
            let air = if n == 0 {
                pts[i].2
            } else {
                let from = idx[n - 1] + 1;
                pts[from..=i].iter().map(|p| p.2).sum::<f64>() / (i + 1 - from) as f64
            };
            (pts[i].0, pts[i].1, air)
        })
        .collect()
}

/// A route refined, and what it took.
#[derive(Debug, Clone, PartialEq)]
pub struct Refined {
    /// The whole route: what it climbs or descends on the spot at either end as the search had it, the part across
    /// the ground refined.
    pub waypoints: Vec<Waypoint>,
    /// When it is at each point, and what it has left there.
    pub t_ms: Vec<i64>,
    pub left: Vec<f64>,
    /// The part across the ground, the search's and the refined, priced alike (`price_from`).
    pub before: Priced,
    pub after: Priced,
    /// The share of the search's route's whole cost saved.
    pub saving: f64,
    pub iterations: usize,
    pub pieces: usize,
    pub tries: usize,
    pub ms: f64,
}

impl Refined {
    /// "MINCO: 2.3% cheaper (61 iterations, 24 pieces, 0.4 s)", or "1.1% dearer".
    pub fn said(&self) -> String {
        format!(
            "MINCO: {} ({} iterations, {} pieces, {:.1} s)",
            saving_said(self.saving),
            self.iterations,
            self.pieces,
            self.ms / 1000.0
        )
    }
}

/// "2.3% cheaper", "1.1% dearer", "the same cost".
pub fn saving_said(saving: f64) -> String {
    let pct = 100.0 * saving;
    if pct >= 0.05 {
        format!("{pct:.1}% cheaper")
    } else if pct <= -0.05 {
        format!("{:.1}% dearer", -pct)
    } else {
        "the same cost".into()
    }
}

/// The route's waypoints refined (the module's head), or why not: refinement off, nothing to refine, out of time,
/// no try flyable, or none cheaper than the search's route. `at` is when the search's route is at each waypoint and
/// what it has left there (`describe`'s timeline); `mesh_cost` its whole cost.
pub fn refine(
    wps: &[Waypoint],
    at: &[(i64, f64)],
    k: &Corridor,
    r: &Request,
    set: &Settings,
    mesh_cost: f64,
) -> Result<Refined, String> {
    let began = Instant::now();
    let rs = Refine::from_settings(r.settings);
    if !rs.on {
        return Err("off".into());
    }
    let deadline = began + std::time::Duration::from_secs_f64(rs.budget_ms / 1000.0);
    let late = || Instant::now() >= deadline;
    let c = &k.c;
    let model = r.model;
    // Only the part it flies across the ground: what it climbs or descends on the spot at either end stays.
    let moving = |i: usize| geo_leg(wps[i].at, wps[i + 1].at).0 >= 1.0;
    let Some(i0) = (0..wps.len().saturating_sub(1)).find(|&i| moving(i)) else {
        return Err("no way across the ground".into());
    };
    let i1 = (0..wps.len() - 1).rev().find(|&i| moving(i)).map_or(i0 + 1, |i| i + 1);
    let (t0, left0) = at[i0];
    let state0 = burn(model, &r.start, model.left(&r.start) - left0);
    let mid = &wps[i0..=i1];
    // The search's own route flies its climbs at the schedule's rate, which can be the limit itself: re-flown in
    // 2 km legs through each leg's wind it may read a hair past it, so it is priced with 2% to spare.
    let mut loose = model.clone();
    loose.limits.climb_mps *= 1.02;
    loose.limits.descent_mps *= 1.02;
    let loose_set = Settings { climb_mps: set.climb_mps * 1.02, descent_mps: set.descent_mps * 1.02, ..set.clone() };
    let base = price_from(mid, state0, t0, k, &Request { model: &loose, ..*r }, &loose_set);
    if let Some(no) = &base.refused {
        return Err(format!("the search's route can't be priced: {no}"));
    }
    let pts: Vec<Node3> =
        mid.iter().zip(&base.t_ms).map(|(w, &t)| Node3 { p: c.frame.to_sd(w.at), h: w.alt_m, t }).collect();
    let step = c.step.max(50.0);
    let probe_step = |len: f64| step.max(len / 400.0);
    let cut = shortcut(c, &pts, probe_step(c.frame.length));
    if late() {
        return Err("out of time".into());
    }
    let mut boxes: Vec<Box3> = Vec::with_capacity(cut.len());
    for w in cut.windows(2) {
        let (a, b) = (pts[w[0]], pts[w[1]]);
        boxes.push(Box3::build(c, a, b, &rs, probe_step(a.p.dist(b.p))));
        if late() {
            return Err("out of time".into());
        }
    }
    // The pieces: each stretch cut into pieces of about `refine_piece` (longer on a long route).
    let total_len: f64 = cut.windows(2).map(|w| pts[w[0]].p.dist(pts[w[1]].p)).sum();
    let piece_len = rs.piece_m.max(total_len / MAX_PIECES as f64);
    let mut q: Vec<V3> = Vec::new();
    let mut durs: Vec<f64> = Vec::new();
    let mut pieces: Vec<Piece> = Vec::new();
    let axes = |p: Sd| -> (Sd, Sd) {
        let at: LatLon = c.frame.to_latlon(p);
        (c.frame.velocity_sd(at, 90.0, 1.0), c.frame.velocity_sd(at, 0.0, 1.0))
    };
    for (bi, w) in cut.windows(2).enumerate() {
        let (a, b) = (pts[w[0]], pts[w[1]]);
        let len = a.p.dist(b.p);
        let kk = ((len / piece_len).ceil() as usize).max(1);
        let dur = ((b.t - a.t) as f64 / 1000.0).max(1.0);
        let state = base.states.get(w[0]).copied().unwrap_or(state0);
        for j in 0..kk {
            let f = j as f64 / kk as f64;
            let p = lerp_sd(a.p, b.p, f);
            if j > 0 || bi > 0 {
                q.push([p.s, p.d, a.h + (b.h - a.h) * f]);
            }
            durs.push(dur / kk as f64);
            let (east, north) = axes(p);
            pieces.push(Piece { bx: bi, state, east, north });
        }
    }
    let m = pieces.len();
    // Units: a mean piece's length and duration, so the durations are near 1.
    let l = (total_len / m as f64).max(1.0);
    let tau0 = (durs.iter().sum::<f64>() / m as f64).max(0.1);
    let (first, last) = (pts[cut[0]], pts[*cut.last().expect("a point")]);
    let (second, before_last) = (pts[cut[1]], pts[cut[cut.len() - 2]]);
    let vel = |a: Node3, b: Node3| -> V3 {
        let dt = ((b.t - a.t) as f64 / 1000.0).max(1e-3);
        [(b.p.s - a.p.s) / dt * tau0 / l, (b.p.d - a.p.d) / dt * tau0 / l, (b.h - a.h) / dt * tau0 / l]
    };
    let head = [[first.p.s / l, first.p.d / l, first.h / l], vel(first, second), [0.0; 3]];
    let tail = [[last.p.s / l, last.p.d / l, last.h / l], vel(before_last, last), [0.0; 3]];
    let used_s = base.time_s.max(1.0);
    let sigma = (base.total / used_s).max(1e-9);
    let mut x0: Vec<f64> = q.iter().flat_map(|p| [p[0] / l, p[1] / l, p[2] / l]).collect();
    x0.extend(durs.iter().map(|d| minco::tau_of(d / tau0)));
    let mut pb = Problem {
        k,
        m: model,
        set,
        rs: &rs,
        boxes: boxes.clone(),
        pieces,
        l,
        tau0,
        t0_ms: first.t,
        sigma,
        w_effort: 0.0,
        rho: PENALTY,
        floor_margin: FLOOR_MARGIN_M,
        fallback_rate: base.fuel / used_s,
        head,
        tail,
        tally_on: false,
        tally: Default::default(),
        sample: Default::default(),
    };
    // The effort weighed against the first guess's.
    let mut mc = pb.minco();
    {
        let qs: Vec<V3> = q.iter().map(|p| [p[0] / l, p[1] / l, p[2] / l]).collect();
        let ts: Vec<f64> = durs.iter().map(|d| d / tau0).collect();
        mc.set(&qs, &ts);
        let e0 = mc.energy();
        pb.w_effort = if e0 > 1e-12 { rs.smoothness * used_s / tau0 / e0 } else { 0.0 };
    }
    let clamp_air = |v: f64| v.clamp(set.airspeed_min, set.airspeed_max.max(set.airspeed_min));
    let mut why = String::new();
    let mut iterations = 0;
    for attempt in 0..ATTEMPTS {
        if late() {
            why = "out of time".into();
            break;
        }
        if attempt > 0 {
            let k = 0.7f64.powi(attempt as i32);
            pb.boxes = boxes.iter().map(|b| b.shrunk(k, 10.0 * attempt as f64)).collect();
            pb.rho = PENALTY * 10f64.powi(attempt as i32);
            pb.floor_margin = FLOOR_MARGIN_M + 20.0 * attempt as f64;
        }
        let mut x = x0.clone();
        let o = Lbfgs { max_iterations: rs.iterations, deadline: Some(deadline), ..Lbfgs::default() };
        let res = minco::lbfgs(&mut x, |x, g| pb.cost(&mut mc, x, g), &o);
        iterations += res.iterations;
        let mut scratch = vec![0.0; x.len()];
        pb.tally_on = debug();
        pb.tally.borrow_mut().clear();
        pb.cost(&mut mc, &x, &mut scratch);
        pb.tally_on = false;
        if debug() {
            let mut by: std::collections::BTreeMap<&str, f64> = Default::default();
            for (k, v, _) in pb.tally.borrow().iter() {
                *by.entry(k).or_default() += v;
            }
            eprintln!("  cost a sample, summed: {by:?}");
        }
        let thinned = thin(&pb, &mc, rs.tolerance_m);
        // Its ends are the search's own, exactly.
        let mut refined: Vec<Waypoint> = vec![wps[i0]];
        for (sd, h, air) in &thinned[1..thinned.len().saturating_sub(1)] {
            // Never over the ceiling, a flat limit the trajectory may graze between its samples.
            refined.push(Waypoint { at: c.frame.to_latlon(*sd), alt_m: h.min(c.params.ceiling), airspeed_mps: clamp_air(*air) });
        }
        let end_air = thinned.last().map_or(wps[i1].airspeed_mps, |p| p.2);
        refined.push(Waypoint { airspeed_mps: clamp_air(end_air), ..wps[i1] });
        let after = price_from(&refined, state0, t0, k, r, set);
        if debug() {
            eprintln!(
                "refine try {}: {:?} · {} pieces, {} stretches, boxes {:?}",
                attempt + 1,
                res,
                m,
                boxes.len(),
                pb.boxes.iter().map(|b| (b.len.round(), b.y.0.round(), b.y.1.round(), b.z.0.round(), b.z.1.round())).collect::<Vec<_>>()
            );
            let say = |p: &Priced| {
                format!(
                    "total {:.4} fuel {:.4} time {:.0}s soft {:.3} exp {:.3} seen {:.3} levels {:.3} turns {:.3} {:?}",
                    p.total, p.fuel, p.time_s, p.soft, p.exposure, p.seen, p.levels, p.turns, p.refused
                )
            };
            eprintln!("  search  {} · {} points", say(&base), mid.len());
            eprintln!("  refined {} · {} points", say(&after), refined.len());
            if std::env::var_os("C2_REFINE_POINTS").is_some() {
                for (name, list) in [("search", mid), ("refined", &refined[..])] {
                    eprintln!("  {name}:");
                    for w in list {
                        let sd = c.frame.to_sd(w.at);
                        let fl = c.floor(sd).unwrap_or(f64::NAN);
                        eprintln!("    s {:>8.0} d {:>7.0} h {:>6.0} floor {:>6.0} air {:>5.1}", sd.s, sd.d, w.alt_m, fl, w.airspeed_mps);
                    }
                }
            }
        }
        if let Some(no) = &after.refused {
            why = format!("try {} not flyable: {no}", attempt + 1);
            continue;
        }
        if set.exposure_mode != ExposureMode::Ignore && after.exposed_s > base.exposed_s + 0.5 {
            why = format!("try {} more exposed", attempt + 1);
            continue;
        }
        if after.total > base.total * (1.0 + rs.accept) {
            return Err(format!(
                "costs {:.1}% over the search's route, past refine_accept ({:.4} against {:.4})",
                100.0 * (after.total / base.total - 1.0),
                after.total,
                base.total
            ));
        }
        // The whole route: the search's ends, the refined middle, and after it the search's own end shifted by what
        // the middle gained or lost in time and fuel.
        let (t_end, left_end) = (*after.t_ms.last().expect("a time"), *after.left.last().expect("a left"));
        let (dt, dl) = (t_end - at[i1].0, left_end - at[i1].1);
        if at.last().is_some_and(|l| l.1 + dl < set.reserve - 1e-9) {
            why = "below its reserve at B".into();
            break;
        }
        let mut waypoints: Vec<Waypoint> = wps[..i0].to_vec();
        let (mut t_ms, mut left): (Vec<i64>, Vec<f64>) = at[..i0].iter().copied().unzip();
        waypoints.extend_from_slice(&refined);
        t_ms.extend_from_slice(&after.t_ms);
        left.extend_from_slice(&after.left);
        for i in i1 + 1..wps.len() {
            waypoints.push(wps[i]);
            t_ms.push(at[i].0 + dt);
            left.push(at[i].1 + dl);
        }
        let saving = if mesh_cost > 0.0 { (base.total - after.total) / mesh_cost } else { 0.0 };
        return Ok(Refined {
            waypoints,
            t_ms,
            left,
            before: base,
            after,
            saving,
            iterations,
            pieces: m,
            tries: attempt + 1,
            ms: began.elapsed().as_secs_f64() * 1000.0,
        });
    }
    Err(why)
}

#[cfg(test)]
mod tests;
