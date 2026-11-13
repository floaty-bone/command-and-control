//! Reach (ROUTE_PLANNING_PLAN step 3.3): how far an asset can go on what it has left, through the wind at its
//! planned altitude, and what any point costs it to get to.
//!
//! - **`Flyer`** flies straight hops at a height, a segment at a time, each through the wind at its middle, by the
//!   performance model (`perf::leg`): at a fixed airspeed, or at the best-range speed for that segment's headwind
//!   (chosen among `SPEEDS` airspeeds, kept by headwind and height for the flyer's life, at the state it was first
//!   asked at: it lightens as it burns, so the speed errs a little fast).
//! - **`ring`** is the reach drawn for the selected asset: a ray every `360 / rays` degrees from where it is, each
//!   flown out until what is left, less the reserve (and less the way home, when it must come back), runs out. Fuel
//!   and the wind only: what is in the way is the field's and the divert table's to say. In still air at a fixed
//!   speed it is a circle; in a uniform wind the same circle carried downwind by the wind times the endurance.
//! - **`field`** is a label-setting Dijkstra over a mesh at the planned altitude, raised over the terrain floor
//!   where that is higher. Outward (`Way::Out`) it is time-dependent: each node is reached with the state and time
//!   it got there with, and the wind is taken at that time. Backward (`Way::Back`, toward B or a landing site: the
//!   search's heuristic, step 4.1) the time at a node isn't known until a route is, so the wind is taken at the
//!   start time plus the straight distance from the frame's A at the flyer's still-air speed, and every hop is
//!   priced at the start state (heavier than it will be, so it errs high). A join that meets a hard limit
//!   (`Constraints::leg`) isn't taken; climbs are not priced (step 4.1 prices them).

use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};

use crate::compile::Constraints;
use crate::geo::{bearing_deg, destination, distance_m, LatLon};
use crate::mesh::{Mesh, Spec, MAX_NODES, MAX_WIDTH};
use crate::perf::{self, air, Leg, Model, Refused, State, Wind};

/// The airspeeds the best-range speed is chosen among, evenly from a quarter of its top speed (or its least) to
/// its top.
pub const SPEEDS: usize = 24;
/// The furthest a ring's ray goes, metres.
pub const MAX_RING_M: f64 = 2_000_000.0;
/// The widest disc a field is worked out over, metres of radius: the mesh's widest corridor.
pub const MAX_DISC_M: f64 = MAX_WIDTH / 2.0;

/// The air at a point, height and time, as the reach needs it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Aloft {
    pub wind: Wind,
    /// °C; None for the standard's.
    pub temp_c: Option<f64>,
    /// The forecast's gust, where it gives one (near the surface).
    pub gust_mps: Option<f64>,
}

/// The forecast's wind: None where not held (taken as calm, at the standard temperature).
pub trait Winds: Sync {
    fn aloft(&self, at: LatLon, alt_m: f64, t_ms: i64) -> Option<Aloft>;

    /// `aloft` for the planner's air grid (`search::AirGrid`), which reads only the wind and the temperature: the
    /// gust may be left out (None), where reading it costs. The grid of a long corridor asks ~40 M times.
    fn wind_and_temp(&self, at: LatLon, alt_m: f64, t_ms: i64) -> Option<Aloft> {
        self.aloft(at, alt_m, t_ms)
    }
}

/// The same air everywhere: for tests, and for an asset whose node holds no forecast (calm).
pub struct Uniform(pub Aloft);

impl Winds for Uniform {
    fn aloft(&self, _: LatLon, _: f64, _: i64) -> Option<Aloft> {
        Some(self.0)
    }
}

/// No forecast held.
pub struct Calm;

impl Winds for Calm {
    fn aloft(&self, _: LatLon, _: f64, _: i64) -> Option<Aloft> {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Speed {
    /// The speed that goes furthest for each segment's headwind.
    BestRange,
    /// A true airspeed, m/s.
    Fixed(f64),
}

/// One straight hop flown.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hop {
    pub end: State,
    /// Fuel (kg) or energy (Wh).
    pub used: f64,
    pub time_s: f64,
}

/// Flies hops for one vehicle through one forecast.
pub struct Flyer<'a> {
    pub model: &'a Model,
    pub winds: &'a dyn Winds,
    pub speed: Speed,
    /// The planned altitude, m MSL.
    pub alt_m: f64,
    /// The longest segment a hop is cut into, metres.
    pub segment_m: f64,
    speeds: Vec<f64>,
    best: RefCell<HashMap<(i64, i64), f64>>,
}

/// Along-track wind for a course, m/s (a tailwind positive).
fn along(w: &Wind, course_deg: f64) -> f64 {
    let (s, c) = course_deg.to_radians().sin_cos();
    w.east_mps * s + w.north_mps * c
}

impl<'a> Flyer<'a> {
    pub fn new(model: &'a Model, winds: &'a dyn Winds, speed: Speed, alt_m: f64) -> Flyer<'a> {
        let l = &model.limits;
        let lo = l.airspeed_min_mps.max(0.25 * l.airspeed_max_mps).max(1.0);
        let hi = l.airspeed_max_mps.max(lo);
        let speeds = (0..SPEEDS).map(|k| lo + (hi - lo) * k as f64 / (SPEEDS - 1) as f64).collect();
        Flyer {
            model,
            winds,
            speed,
            alt_m,
            segment_m: 5_000.0,
            speeds,
            best: RefCell::new(HashMap::new()),
        }
    }

    /// The airspeed for a segment into `headwind` at `alt`.
    pub fn airspeed(&self, s: &State, alt: f64, temp_c: Option<f64>, headwind: f64) -> f64 {
        match self.speed {
            Speed::Fixed(v) => v,
            Speed::BestRange => {
                let key = ((alt / 50.0).round() as i64, (headwind * 2.0).round() as i64);
                if let Some(&v) = self.best.borrow().get(&key) {
                    return v;
                }
                let a = air::at(alt, temp_c);
                let v = self
                    .speeds
                    .iter()
                    .filter_map(|&v| perf::specific_range(self.model, s, &a, v, headwind).map(|r| (v, r)))
                    .max_by(|x, y| x.1.total_cmp(&y.1))
                    .map_or(*self.speeds.last().expect("speeds"), |(v, _)| v);
                self.best.borrow_mut().insert(key, v);
                v
            }
        }
    }

    /// The speed it goes at in still air at its altitude, m/s: for times estimated before a route is known.
    pub fn still_air_mps(&self, s: &State) -> f64 {
        self.airspeed(s, self.alt_m, None, 0.0)
    }

    /// A straight hop at the flyer's altitude.
    pub fn hop(&self, from: LatLon, to: LatLon, start: &State, t_ms: i64) -> Result<Hop, Refused> {
        self.hop_at(from, to, start, t_ms, self.alt_m)
    }

    /// A straight hop at `alt` (m MSL), along the great circle, a segment at a time.
    pub fn hop_at(&self, from: LatLon, to: LatLon, start: &State, t_ms: i64, alt: f64) -> Result<Hop, Refused> {
        let d = distance_m(from, to);
        let mut out = Hop { end: *start, used: 0.0, time_s: 0.0 };
        if d < 1.0 {
            return Ok(out);
        }
        let n = (d / self.segment_m.max(100.0)).ceil().max(1.0) as usize;
        let seg = d / n as f64;
        let course0 = bearing_deg(from, to);
        for i in 0..n {
            let p0 = destination(from, course0, seg * i as f64);
            let p1 = destination(from, course0, seg * (i + 1) as f64);
            let mid = destination(from, course0, seg * (i as f64 + 0.5));
            let course = bearing_deg(p0, p1);
            let t = t_ms + (out.time_s * 1000.0) as i64;
            let a = self.winds.aloft(mid, alt, t).unwrap_or_default();
            let v = self.airspeed(&out.end, alt, a.temp_c, -along(&a.wind, course));
            let leg = Leg { distance_m: seg, course_deg: course, alt_from_m: alt, alt_to_m: alt };
            let f = perf::leg(self.model, &out.end, &leg, &a.wind, a.temp_c, v)?;
            out.end = f.end;
            out.used += f.used;
            out.time_s += f.time_s;
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The ring

/// The reach drawn round an asset.
#[derive(Debug, Clone, PartialEq)]
pub struct Ring {
    /// One point a ray, clockwise from north, closed where it comes round.
    pub points: Vec<LatLon>,
    /// How far each ray went, metres.
    pub far_m: Vec<f64>,
    /// Out and home again with the reserve, rather than out only.
    pub returns: bool,
}

/// What `left` is past the reserve after the way home from `p` (or, with no home, `left` itself).
fn slack(f: &Flyer, p: LatLon, s: &State, t_ms: i64, home: Option<LatLon>, reserve: f64) -> f64 {
    match home {
        None => f.model.left(s) - reserve,
        Some(h) => f.hop(p, h, s, t_ms).map_or(f64::NEG_INFINITY, |b| f.model.left(&b.end) - reserve),
    }
}

/// The reach from `from` with `start` left, keeping `reserve` (kg or Wh), out and home again when `home` is given:
/// a ray every `360 / rays` degrees.
pub fn ring(f: &Flyer, from: LatLon, home: Option<LatLon>, start: &State, t_ms: i64, reserve: f64, rays: usize) -> Ring {
    let rays = rays.max(8);
    let spare = f.model.left(start) - reserve;
    // A step a thirtieth of the still-air range.
    let still = air::at(f.alt_m, None);
    let per_unit = perf::specific_range(f.model, start, &still, f.still_air_mps(start), 0.0).unwrap_or(1000.0);
    let step = (spare.max(0.0) * per_unit / 30.0).clamp(500.0, 20_000.0);
    let seg = Flyer { segment_m: step, speeds: f.speeds.clone(), best: RefCell::new(f.best.borrow().clone()), ..*f };
    let first = slack(&seg, from, start, t_ms, home, reserve);
    let mut far = Vec::with_capacity(rays);
    for k in 0..rays {
        let course = 360.0 * k as f64 / rays as f64;
        if spare <= 0.0 || first < 0.0 {
            far.push(0.0);
            continue;
        }
        let (mut r, mut s, mut t, mut prev) = (0.0, *start, t_ms, first);
        let mut here = from;
        loop {
            let next = destination(from, course, r + step);
            let Ok(h) = seg.hop(here, next, &s, t) else { break };
            let t1 = t + (h.time_s * 1000.0) as i64;
            let now = slack(&seg, next, &h.end, t1, home, reserve);
            if now < 0.0 {
                if now.is_finite() {
                    r += step * prev / (prev - now);
                }
                break;
            }
            (r, s, t, prev, here) = (r + step, h.end, t1, now, next);
            if r >= MAX_RING_M {
                break;
            }
        }
        far.push(r);
    }
    let mut points: Vec<LatLon> =
        far.iter().enumerate().map(|(k, &r)| destination(from, 360.0 * k as f64 / rays as f64, r)).collect();
    points.push(points[0]);
    Ring { points, far_m: far, returns: home.is_some() }
}

// ---------------------------------------------------------------------------------------------------------------
// The field

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Way {
    /// From the origin outward: what each node costs to get to.
    Out,
    /// Toward the origin: what it costs to get there from each node.
    Back,
}

/// What each mesh node costs.
#[derive(Debug, Clone)]
pub struct Field {
    pub way: Way,
    /// Fuel (kg) or energy (Wh), from the origin (Out) or to it (Back); infinite where it can't.
    pub used: Vec<f64>,
    /// The state it gets there with (Out), or the start state (Back).
    pub state: Vec<State>,
    /// When it is there (Out) or the time the wind was taken at (Back), ms since the epoch.
    pub time_ms: Vec<i64>,
    /// The height it is flown at there, m MSL.
    pub alt: Vec<f64>,
    /// The node before it on the way (toward the origin for Back); `u32::MAX` for the origin and nodes not reached.
    pub prev: Vec<u32>,
}

impl Field {
    pub fn reached(&self, n: u32) -> bool {
        self.used[n as usize].is_finite()
    }
}

#[derive(PartialEq)]
struct Open(f64, u32);

impl Eq for Open {}

impl Ord for Open {
    fn cmp(&self, o: &Self) -> Ordering {
        o.0.total_cmp(&self.0).then(o.1.cmp(&self.1))
    }
}

impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// The height a join between two points is flown at: the planned altitude, or the floor at either end or its
/// middle where that is higher; None over the ceiling.
fn join_alt(c: &Constraints, want: f64, a: crate::geo::Sd, b: crate::geo::Sd) -> Option<f64> {
    let mid = crate::geo::Sd::new((a.s + b.s) / 2.0, (a.d + b.d) / 2.0);
    let alt = [a, mid, b].iter().filter_map(|&p| c.floor(p)).fold(want, f64::max);
    (alt <= c.params.ceiling + 1e-6).then_some(alt)
}

/// The field over `mesh` from (or to) `origin`, starting with `start` at `t_ms`. Outward, nothing past `budget` is
/// expanded.
pub fn field(mesh: &Mesh, c: &Constraints, f: &Flyer, start: &State, origin: u32, way: Way, t_ms: i64, budget: f64) -> Field {
    let n = mesh.len();
    let mut out = Field {
        way,
        used: vec![f64::INFINITY; n],
        state: vec![*start; n],
        time_ms: vec![t_ms; n],
        alt: vec![f.alt_m; n],
        prev: vec![u32::MAX; n],
    };
    let o = origin as usize;
    out.used[o] = 0.0;
    out.alt[o] = c.floor(mesh.nodes[o].at).map_or(f.alt_m, |fl| fl.max(f.alt_m));
    let speed = f.still_air_mps(start).max(1.0);
    let a_ll = mesh.frame.a;
    let mut done = vec![false; n];
    let mut heap = BinaryHeap::new();
    heap.push(Open(0.0, origin));
    while let Some(Open(cost, u)) = heap.pop() {
        let ui = u as usize;
        if done[ui] {
            continue;
        }
        done[ui] = true;
        if way == Way::Out && cost > budget {
            continue;
        }
        for &v in mesh.neighbours(u) {
            let vi = v as usize;
            if done[vi] {
                continue;
            }
            let (pu, pv) = (&mesh.nodes[ui], &mesh.nodes[vi]);
            let Some(alt) = join_alt(c, f.alt_m, pu.at, pv.at) else { continue };
            let (hop, t0, t1) = match way {
                Way::Out => {
                    let Ok(h) = f.hop_at(pu.ll, pv.ll, &out.state[ui], out.time_ms[ui], alt) else { continue };
                    let t0 = out.time_ms[ui];
                    (h, t0, t0 + (h.time_s * 1000.0) as i64)
                }
                Way::Back => {
                    // Flown from v to u, at the time it would be at v going straight from A.
                    let tv = t_ms + (distance_m(a_ll, pv.ll) / speed * 1000.0) as i64;
                    let Ok(h) = f.hop_at(pv.ll, pu.ll, start, tv, alt) else { continue };
                    (h, tv, tv + (h.time_s * 1000.0) as i64)
                }
            };
            let next = cost + hop.used;
            if next >= out.used[vi] {
                continue;
            }
            let blocked = match way {
                Way::Out => c.leg(pu.at, alt, t0, pv.at, alt, t1).blocked,
                Way::Back => c.leg(pv.at, alt, t0, pu.at, alt, t1).blocked,
            };
            if blocked.is_some() {
                continue;
            }
            out.used[vi] = next;
            out.prev[vi] = u;
            out.alt[vi] = alt;
            match way {
                Way::Out => {
                    out.state[vi] = hop.end;
                    out.time_ms[vi] = t1;
                }
                Way::Back => out.time_ms[vi] = t0,
            }
            heap.push(Open(next, v));
        }
    }
    out
}

/// The mesh for a disc of `radius_m` round one point (a hover frame's corridor): coarse at a fortieth of the
/// radius (1–8 km), a quarter of that within twice it of the centre and every outline it is given.
pub fn disc_spec(radius_m: f64) -> Spec {
    let lateral = (radius_m / 40.0).clamp(1000.0, 8000.0);
    Spec {
        lateral,
        fine: lateral / 4.0,
        fine_radius: lateral * 2.0,
        open: lateral,
        width: 2.0 * radius_m.min(MAX_DISC_M),
        tube: None,
        max_nodes: MAX_NODES,
    }
}

#[cfg(test)]
mod tests;
