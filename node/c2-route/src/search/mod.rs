//! The time-dependent multi-label A* (ROUTE_PLANNING_PLAN step 4.1, the survey's architectures A and B): the engine
//! the Range, Fastest and Contested plans (steps 4.2–4.4) run on.
//!
//! - **The graph.** A state is a mesh point (`mesh`) at a level: one of the compile's cruise levels (`levels`), or
//!   the terrain-following floor (`floor_level`), whose height is the floor at each point. From a state it may fly a
//!   join to a neighbouring point at the same level (on the floor level, a ramp from one floor to the next), or
//!   change level where it is: one band up or down, or between the floor and the first level over it.
//! - **A join** is flown by `perf::leg` through the forecast (`AirGrid`) at the time the label is there, at the
//!   airspeed the tables give for its headwind, height, state and `cost_index` (`perf::tables`), within the
//!   settings' airspeeds. It is checked against the compiled constraints over its time (`Constraints::leg`): a hard
//!   limit closes it, and its costed terms and seconds inside a threat's reach are added.
//! - **A level change** is priced by the tables' climb and descent schedule (step 2.2): what it takes over cruising
//!   the same ground, in fuel and in time, since the joins before and after it cover the ground. A climb never costs
//!   less than its cruise, and a descent never gives back more than climbing the same band costs, so no cycle of
//!   climbs and descents can pay. In the route it is flown as a ramp ending at the point it was made at, at the
//!   schedule's angle, over the way the label came (`waypoints` builds it the same way): changes made one after
//!   another at a point make one ramp. The ramp is checked against the compile along that way before the change is
//!   taken, and may not reach back into the previous change's ramp; one that reaches back to A is climbed there on
//!   the spot (every vehicle here lifts vertically).
//! - **The labels.** A label is one way of getting to a state: its cost, its fuel or charge left, the seconds it has
//!   spent inside threats' reach and seen by them, and its time. The cost is fuel (kg, or Wh) plus `cost_index` on
//!   each minute, the compiled cost terms, the exposure past its allowance at `exposure_cost`, `level_change_cost` on
//!   each change and `turn_cost` on each 90° of turn.
//! - **Pruning.** A label is dropped when another at the same state is no worse on every count: cost, fuel left,
//!   exposure and visibility, and, where time is in the state, time (`time_in_state`). Counts within `Tolerance`
//!   are the same. Past `MAX_LABELS` at a state, the costliest goes. A label that can't reach B with `reserve_at_b`
//!   left, by the heuristic's lower bound on fuel, is dropped too.
//! - **The heuristic** (`Heuristic`): a lower bound on the cost to B, inflated by `heuristic_inflation`. At 1 the
//!   first label to reach B is the cheapest route on the mesh.
//! - **The budget.** Past `budget` the cheapest route found so far is returned, marked as not proven.
//!
//! Time in the state (`time_in_state`): as a label only, a cheaper label prunes a later one even if arriving later
//! could have met a kinder wind (first in, first out). With time in the state, a label also has to arrive no later
//! to prune another. `auto` puts time in the state only in the bands `FIFO_BANDS` lists: those where the test on
//! archived runs found the two differ (the plan's step 4.1 records it).

mod air;
mod heuristic;
mod options;
mod plan;
mod profile;
pub mod refine;
mod report;
pub mod track;
pub mod stored;
pub mod explain;
pub mod sweep;

pub use air::AirGrid;
pub use report::report;
pub use heuristic::Heuristic;
pub use options::{describe, describe_with, fmt_ci, options, options_kept, route_only, Costs, Described, Options, Point};
pub use plan::{ends_outside, ends_refused, plan, plan_with, vehicle, window, Corridor, Plan, Request, Try};
pub use profile::waypoints;

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use std::sync::OnceLock;
use std::time::Instant;

use crate::compile::{Block, Constraints, Profile, What};
use crate::geo::{short_leg, LatLon, Sd};
use crate::mesh::Mesh;
use crate::perf::tables::{self, Tables};
use crate::perf::{self, air as atmos, Leg, Model, State, Wind};
use crate::settings::{Effective, Value};

/// The most labels kept at one state.
pub const MAX_LABELS: usize = 8;
/// The altitude bands (m MSL, from–to) where time goes in the state under `time_in_state = auto`: where first in,
/// first out was found to fail on archived runs (step 4.1's test).
pub const FIFO_BANDS: &[(f64, f64)] = &[];
const NONE: u32 = u32::MAX;
/// The level of the start's own label, before it has taken one.
const START: u16 = u16::MAX;
/// How a label got where it is.
const JOIN: u8 = 0;
const CHANGE: u8 = 1;
const BEGIN: u8 = 2;
/// The longest piece of a ramp checked at once, metres.
const RAMP_PIECE_M: f64 = 500.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExposureMode {
    /// No join inside a threat's reach. Where no route avoids it, step 4.3 offers the least exposed.
    Avoid,
    /// Exposure past the allowance is a cost.
    Minimise,
    Ignore,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeInState {
    Off,
    /// In `FIFO_BANDS` only.
    Auto,
    On,
}

/// How close two counts may be and still count as the same, for pruning.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tolerance {
    pub cost: f64,
    pub left: f64,
    pub seconds: f64,
    pub time_ms: i64,
}

impl Tolerance {
    pub fn exact() -> Tolerance {
        Tolerance { cost: 0.0, left: 0.0, seconds: 0.0, time_ms: 0 }
    }

    /// A ten-thousandth of a full load in cost, a thousandth in what is left, a second, half a minute.
    pub fn for_model(m: &Model) -> Tolerance {
        let full = m.left(&m.full(0));
        Tolerance { cost: 1e-4 * full, left: 1e-3 * full, seconds: 1.0, time_ms: 30_000 }
    }
}

/// The settings the search reads, the vehicle's figures in place of `none`.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// kg (or Wh) a minute: the setting times the model's `ci_unit`.
    pub cost_index: f64,
    pub level_change_cost: f64,
    /// A 90° turn.
    pub turn_cost: f64,
    pub exposure_mode: ExposureMode,
    pub exposure_allowance_s: f64,
    /// A second past the allowance.
    pub exposure_cost: f64,
    /// A second seen outside every reach (`compile::Here::visible`).
    pub visibility_cost: f64,
    /// A second within a line-of-sight threat's detection range the ground doesn't hide, × the leg's own burn.
    pub masking_bonus: f64,
    /// Fuel (kg) or energy (Wh) to have left at B.
    pub reserve: f64,
    pub airspeed_min: f64,
    pub airspeed_max: f64,
    pub climb_mps: f64,
    pub descent_mps: f64,
    pub inflation: f64,
    pub budget_ms: f64,
    pub time_in_state: TimeInState,
    pub tolerance: Tolerance,
    pub max_labels: usize,
    /// The latest a route worth having can still be flying (`plan::horizon`), ms since the epoch: the heuristic's
    /// tailwind is taken over the hours to it (`AirGrid::until`). None: every hour of the window.
    pub horizon_ms: Option<i64>,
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

impl Settings {
    /// From a plan's settings (`settings::resolve`): the vehicle's figures where a setting is the vehicle's, and a
    /// limit set looser than the vehicle held to the vehicle.
    pub fn from_settings(e: &Effective, m: &Model) -> Settings {
        let n = |k: &str, d: f64| num(e, k).unwrap_or(d);
        let l = &m.limits;
        Settings {
            // Set in minutes of cruise burn, priced in the model's unit.
            cost_index: n("cost_index", 0.05) * tables::ci_unit(m),
            level_change_cost: n("level_change_cost", 0.2),
            turn_cost: n("turn_cost", 0.02),
            exposure_mode: match text(e, "exposure_mode") {
                Some("minimise") => ExposureMode::Minimise,
                Some("ignore") => ExposureMode::Ignore,
                _ => ExposureMode::Avoid,
            },
            exposure_allowance_s: n("exposure_allowance_s", 0.0),
            exposure_cost: n("exposure_cost", 50.0),
            visibility_cost: n("visibility_cost", 0.0),
            masking_bonus: n("masking_bonus", 0.0),
            // With fuel limits off none is kept.
            reserve: if crate::settings::fuel_on(e) { n("reserve_at_b", 15.0) / 100.0 * m.left(&m.full(0)) } else { f64::NEG_INFINITY },
            airspeed_min: num(e, "airspeed_min").map_or(l.airspeed_min_mps, |v| v.max(l.airspeed_min_mps)),
            airspeed_max: num(e, "airspeed_max").map_or(l.airspeed_max_mps, |v| v.min(l.airspeed_max_mps)),
            climb_mps: num(e, "max_climb_rate").map_or(l.climb_mps, |v| v.min(l.climb_mps)),
            descent_mps: num(e, "max_descent_rate").map_or(l.descent_mps, |v| v.min(l.descent_mps)),
            inflation: n("heuristic_inflation", 1.2).max(1.0),
            budget_ms: n("budget", 8000.0),
            time_in_state: match text(e, "time_in_state") {
                Some("off") => TimeInState::Off,
                Some("on") => TimeInState::On,
                _ => TimeInState::Auto,
            },
            tolerance: Tolerance::for_model(m),
            max_labels: MAX_LABELS,
            horizon_ms: None,
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// Level changes

/// What a level change takes over cruising the same ground: fuel (kg) or energy (Wh), seconds, and the ground it
/// covers while changing and how long that takes.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Change {
    pub used: f64,
    pub time_s: f64,
    pub distance_m: f64,
    pub flown_s: f64,
    /// What cruising the ground it covers would take, fuel (or energy) and seconds: what `used` and `time_s` are
    /// over. Where the ground isn't there (a change at A flown on the spot) it is added back.
    pub cruise_used: f64,
    pub cruise_s: f64,
}

impl Change {
    pub fn cost(&self, cost_index: f64) -> f64 {
        self.used + cost_index * self.time_s / 60.0
    }
}

/// The cruise at a height, in still air on a standard day: its airspeed and metres a unit.
fn cruise(m: &Model, t: &Tables, s: &State, alt: f64, ci: f64) -> Option<(f64, f64)> {
    let a = atmos::at(alt, None);
    let v = t.best_speed(m, s, alt, 0.0, ci).or_else(|| tables::best_speed(m, s, &a, 0.0, ci).map(|b| b.0))?;
    Some((v, perf::specific_range(m, s, &a, v, 0.0)?))
}

/// One piece of a climb or descent between two heights within a band of the tables, over its cruise. A rate set
/// lower than the schedule's stretches it.
#[allow(clippy::too_many_arguments)]
fn piece(m: &Model, t: &Tables, s: &State, lo: f64, hi: f64, up: bool, ci: f64, rate: f64) -> Option<Change> {
    let mut seg = if up { t.climb(m, s, lo, hi) } else { t.descent(m, s, hi, lo) }?;
    if seg.time_s <= 0.0 {
        return Some(Change::default());
    }
    let natural = (hi - lo) / seg.time_s;
    if rate < natural {
        let k = natural / rate.max(0.1);
        seg.time_s *= k;
        seg.distance_m *= k;
        seg.used *= k;
    }
    let (v, sr) = cruise(m, t, s, (lo + hi) / 2.0, ci)?;
    Some(Change {
        used: seg.used - seg.distance_m / sr,
        time_s: seg.time_s - seg.distance_m / v,
        distance_m: seg.distance_m,
        flown_s: seg.time_s,
        cruise_used: seg.distance_m / sr,
        cruise_s: seg.distance_m / v,
    })
}

/// How many `level_change_cost`s a level change from one height to another (m MSL) is charged: the `band_step` lines it
/// crosses, at least one. The cruise levels are `cruise_step` apart (500 m) and some sit just clear of a zone, so a
/// change is priced by the height it covers, as it was when every level was a band apart: a 500 m climb as two, a
/// climb through a level just over a zone's top as the bands it crosses.
pub fn levels_crossed(from: f64, to: f64, band_step: f64) -> f64 {
    let s = band_step.max(1.0);
    ((from / s).floor() - (to / s).floor()).abs().max(1.0)
}

/// A level change from one height to another (m MSL) at a state: a piece at a time on the tables' altitudes. A
/// climb is never cheaper than its cruise; a descent never gives back more than climbing the same piece costs.
/// None where some piece can't be flown.
pub fn level_change(m: &Model, t: &Tables, s: &State, from: f64, to: f64, set: &Settings) -> Option<Change> {
    if (to - from).abs() < 1.0 {
        return Some(Change::default());
    }
    let up = to > from;
    let (lo, hi) = (from.min(to), from.max(to));
    let mut cuts = vec![lo];
    cuts.extend(t.alts.iter().copied().filter(|&a| a > lo + 1e-6 && a < hi - 1e-6));
    cuts.push(hi);
    let ci = set.cost_index;
    let mut out = Change::default();
    for w in cuts.windows(2) {
        let climb = piece(m, t, s, w[0], w[1], true, ci, set.climb_mps)
            .map(|c| Change { used: c.used.max(0.0), time_s: c.time_s.max(0.0), ..c });
        let p = if up {
            climb?
        } else {
            let d = piece(m, t, s, w[0], w[1], false, ci, set.descent_mps)?;
            let c = climb.unwrap_or_default();
            Change { used: d.used.max(-c.used), time_s: d.time_s.max(-c.time_s), ..d }
        };
        out.used += p.used;
        out.time_s += p.time_s;
        out.distance_m += p.distance_m;
        out.flown_s += p.flown_s;
        out.cruise_used += p.cruise_used;
        out.cruise_s += p.cruise_s;
    }
    Some(out)
}

/// The state after using `used` (kg or Wh) more, or less where it is negative (a descent's saving).
fn burn(m: &Model, s: &State, used: f64) -> State {
    match m.battery() {
        None => State { fuel_kg: s.fuel_kg - used, ..*s },
        Some(b) => {
            let want = m.left(s) - used;
            let (mut lo, mut hi) = (b.soc_min - 0.05, b.soc_max + 0.05);
            for _ in 0..40 {
                let mid = 0.5 * (lo + hi);
                if b.energy_wh(mid, 25.0) < want {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            State { soc: 0.5 * (lo + hi), ..*s }
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The search

/// What the search plans from.
pub struct Problem<'a> {
    pub model: &'a Model,
    pub tables: &'a Tables,
    pub start: State,
    /// At A, m MSL.
    pub alt_m: f64,
    pub depart_ms: i64,
}

/// A level a route is at: a cruise level's index, or the terrain-following floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Start,
    Cruise(u16),
    Floor,
}

/// One state of the route found, in order: a mesh point at a level, as reached.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Visit {
    pub node: u32,
    pub at: LatLon,
    pub sd: Sd,
    pub alt_m: f64,
    pub level: Level,
    pub t_ms: i64,
    /// The airspeed of the join flown to it; 0 for a level change.
    pub airspeed_mps: f64,
    /// Fuel (kg) or energy (Wh) left.
    pub left: f64,
    pub cost: f64,
    pub exposed_s: f64,
    /// A level change made here: the ground it takes (metres) and the time it is flown in (s), at the schedule.
    pub change_m: f64,
    pub change_s: f64,
}

/// What a route costs, by term.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Cost {
    pub total: f64,
    /// Fuel (kg) or energy (Wh).
    pub fuel: f64,
    pub time_s: f64,
    /// The compiled cost terms (zones, hazards).
    pub soft: f64,
    pub exposure: f64,
    /// Seen by line-of-sight threats: `visibility_cost` and `masking_bonus`.
    pub seen: f64,
    pub levels: f64,
    pub turns: f64,
    pub changes: u32,
    pub exposed_s: f64,
    pub visible_s: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub visits: Vec<Visit>,
    pub cost: Cost,
    /// The search finished within its budget: at inflation 1 the cheapest route on the mesh.
    pub proven: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Stats {
    /// Labels taken off the queue and expanded.
    pub expanded: usize,
    /// Labels made.
    pub labels: usize,
    /// Joins and level changes priced.
    pub priced: usize,
    /// Labels dropped as dominated, over the cap, or unable to keep the reserve.
    pub dominated: usize,
    pub capped: usize,
    pub infeasible: usize,
    pub ms: f64,
    /// About what the labels and their index took, bytes.
    pub bytes: usize,
    pub budget_hit: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Outcome {
    pub found: Option<Found>,
    pub stats: Stats,
    /// Why no route was found: the hard limit that closed most joins, or the budget.
    pub why_none: Option<String>,
    /// Under `avoid`, the threat whose reach refused the most joins; the search's `why_none` names it when that is
    /// what left no route.
    pub avoided: Option<u32>,
    /// How far it got, found or not: for reading why it didn't (`report`).
    pub progress: Progress,
    /// Where this was the greedy retry (`Corridor::search`), the search as set before it.
    pub first: Option<Box<Outcome>>,
}

/// Each join's `Profile` (`Mesh::first_join` order), worked out the first time a search flies it, and shared by
/// every search across the corridor: what it crosses is the same for every search's settings. Held once per corridor,
/// not once per search (the options and sweeps search a corridor side by side: over 5,800 km each search's own copy
/// was half a gigabyte).
pub struct Profiles(Vec<OnceLock<Profile>>);

impl Profiles {
    pub fn new(joins: usize) -> Profiles {
        Profiles((0..joins).map(|_| OnceLock::new()).collect())
    }

    /// Join `j`'s, from `u` to `v`.
    fn get<'a>(&'a self, c: &Constraints, mesh: &Mesh, j: usize, u: u32, v: u32) -> &'a Profile {
        self.0[j].get_or_init(|| c.profile(mesh.nodes[u as usize].at, mesh.nodes[v as usize].at))
    }
}

/// Expansions between two `Sample`s.
pub const SAMPLE_EVERY: usize = 8192;

/// The search at one moment.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Sample {
    pub ms: f64,
    pub expanded: usize,
    pub labels: usize,
    /// Labels waiting on the queue.
    pub open: usize,
    /// The least cost-plus-estimate on the queue: what the cheapest route can still cost at least, inflated.
    pub f: f64,
    /// The least distance left to B along the mesh of any label expanded so far, metres.
    pub closest_m: f64,
}

/// How far a search got, kept whether it found a route or not.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Progress {
    pub inflation: f64,
    pub budget_ms: f64,
    /// A's distance to B along the mesh (round what closes it), metres; infinite where B can't be reached.
    pub start_m: f64,
    /// The way to the label expanded that got closest to B along the mesh, and the metres it had left.
    pub closest: Option<Found>,
    pub closest_m: f64,
    /// Labels expanded at each mesh point, every level together.
    pub at_point: Vec<u32>,
    /// Labels expanded at each level: the cruise levels, then the floor.
    pub at_level: Vec<u32>,
    /// The mesh's states: points × levels.
    pub states: usize,
    /// What refused joins and level changes (`Constraints::describe`), and how many, most first.
    pub refused: Vec<(String, u32)>,
    /// Under `avoid`, the joins each threat's reach refused, most first.
    pub avoided: Vec<(String, u32)>,
    /// Every `SAMPLE_EVERY` expansions, and the last.
    pub samples: Vec<Sample>,
}

#[derive(Debug, Clone, Copy)]
struct Label {
    cost: f64,
    left: f64,
    used: f64,
    t: i64,
    state: State,
    alt: f64,
    soft: f64,
    levels: f64,
    turns: f64,
    exposed: f32,
    visible: f32,
    /// The cost of being seen so far (`Cost::seen`).
    seen: f32,
    heading: f32,
    airspeed: f32,
    change_m: f32,
    change_s: f32,
    changes: u16,
    /// How it got here: `JOIN`, `CHANGE` or `BEGIN`.
    kind: u8,
    level: u16,
    node: u32,
    prev: u32,
    /// The next label at the same state.
    next: u32,
    dead: bool,
}

#[derive(PartialEq)]
struct Open {
    f: f64,
    h: f64,
    id: u32,
}

impl Eq for Open {}

impl Ord for Open {
    fn cmp(&self, o: &Self) -> Ordering {
        o.f.total_cmp(&self.f).then(o.h.total_cmp(&self.h)).then(o.id.cmp(&self.id))
    }
}

impl PartialOrd for Open {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

/// Whether `a` is no worse than `b` on every count, within the tolerance; in cost, no worse at all. A label within
/// the tolerance of a cheaper one but costlier must never drop it: label after label, across a thousand points,
/// those small losses add up (a long flight's step climbs were lost that way).
fn dominates(a: &Label, b: &Label, tol: &Tolerance, time: bool) -> bool {
    a.cost <= b.cost
        && a.left >= b.left - tol.left
        && a.exposed as f64 <= b.exposed as f64 + tol.seconds
        && a.visible as f64 <= b.visible as f64 + tol.seconds
        && (!time || a.t <= b.t + tol.time_ms)
}

/// What filing a label did.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Filed {
    kept: Option<u32>,
    /// Labels dropped as dominated: the new one, or those it beat.
    dropped: usize,
    made: bool,
    capped: bool,
}

/// Files `new` among the labels at its state (a list through `next`, from `head`), unless one there is no worse;
/// marks dead those it is no worse than, and the costliest past `cap`. Its id, if kept.
fn file(labels: &mut Vec<Label>, head: &mut u32, mut new: Label, tol: &Tolerance, time: bool, cap: usize) -> Filed {
    let mut out = Filed::default();
    let mut i = *head;
    while i != NONE {
        let o = &labels[i as usize];
        if !o.dead && dominates(o, &new, tol, time) {
            out.dropped = 1;
            return out;
        }
        i = o.next;
    }
    let id = labels.len() as u32;
    let mut alive = 1;
    let mut costliest = (new.cost, id);
    i = *head;
    while i != NONE {
        let o = &mut labels[i as usize];
        if !o.dead {
            if dominates(&new, o, tol, time) {
                o.dead = true;
                out.dropped += 1;
            } else {
                alive += 1;
                if o.cost > costliest.0 {
                    costliest = (o.cost, i);
                }
            }
        }
        i = o.next;
    }
    new.next = *head;
    *head = id;
    labels.push(new);
    out.made = true;
    out.kept = Some(id);
    if alive > cap {
        labels[costliest.1 as usize].dead = true;
        out.capped = true;
        if costliest.1 == id {
            out.kept = None;
        }
    }
    out
}

/// Along-track wind for a course, m/s (a tailwind positive).
fn tailwind(w: &Wind, course_deg: f64) -> f64 {
    let (s, c) = course_deg.to_radians().sin_cos();
    w.east_mps * s + w.north_mps * c
}

/// The turn from one heading to another, degrees, 0–180.
fn turn(from: f64, to: f64) -> f64 {
    ((to - from + 540.0).rem_euclid(360.0) - 180.0).abs()
}

struct Search<'a> {
    mesh: &'a Mesh,
    c: &'a Constraints,
    air: &'a AirGrid,
    h: &'a Heuristic,
    p: &'a Problem<'a>,
    s: &'a Settings,
    /// Levels a point has: the cruise levels, then the floor's.
    nl: usize,
    floors: Vec<Option<f64>>,
    /// How high each point's fine levels reach (`Constraints::fine_cap`).
    caps: Vec<f64>,
    time_on: Vec<bool>,
    labels: Vec<Label>,
    heads: Vec<u32>,
    open: BinaryHeap<Open>,
    stats: Stats,
    blocked: HashMap<(What, Option<u32>), u32>,
    best_goal: Option<u32>,
    /// A starts inside a threat's reach, or B is inside one at every height it has: avoiding is impossible, so
    /// exposure is minimised.
    start_exposed: bool,
    /// Joins `avoid` refused, by the threat met first.
    avoided: HashMap<u32, u32>,
    /// The label expanded closest to B along the mesh, and its distance left.
    closest: Option<(u32, f64)>,
    at_point: Vec<u32>,
    at_level: Vec<u32>,
    samples: Vec<Sample>,
    profiles: &'a Profiles,
    /// Each join's highest terrain floor anywhere along it (`Constraints::floor_max_along`), once worked out: NaN not
    /// yet, -∞ where none is held.
    floor_along: Vec<f64>,
}

impl<'a> Search<'a> {
    /// Join `j`'s `Profile`, from `u` to `v`, worked out the first time any search across the corridor flies it.
    fn profile(&self, j: usize, u: u32, v: u32) -> &'a Profile {
        self.profiles.get(self.c, self.mesh, j, u, v)
    }

    /// Join `j`'s highest terrain floor anywhere along it, erring high; -∞ where none is held.
    fn floor_along(&mut self, j: usize, u: u32, v: u32) -> f64 {
        if self.floor_along[j].is_nan() {
            let (a, b) = (self.mesh.nodes[u as usize].at, self.mesh.nodes[v as usize].at);
            self.floor_along[j] = self.c.floor_max_along(a, b).unwrap_or(f64::NEG_INFINITY);
        }
        self.floor_along[j]
    }

    fn floor_index(&self) -> Option<u16> {
        self.c.floor_level.then_some(self.c.levels.len() as u16)
    }

    /// A level's height at a point; None where the point doesn't have it (under the floor, no floor held, or a fine
    /// level over the ground near it: `Constraints::has_level`).
    fn level_alt(&self, node: u32, k: u16) -> Option<f64> {
        let floor = self.floors[node as usize];
        if (k as usize) < self.c.levels.len() {
            if !self.c.has_level(k as usize, self.caps[node as usize]) {
                return None;
            }
            let a = self.c.levels[k as usize];
            return (floor.is_none_or(|f| a >= f - 1e-6)).then_some(a);
        }
        floor.filter(|&f| f <= self.c.params.ceiling + 1e-6)
    }

    /// The next cruise level a point has over (`up`) or under level `k`: where a level change from `k` goes.
    fn next_level(&self, node: u32, k: u16, up: bool) -> Option<u16> {
        let nc = self.c.levels.len() as u16;
        if up {
            (k + 1..nc).find(|&j| self.level_alt(node, j).is_some())
        } else {
            (0..k).rev().find(|&j| self.level_alt(node, j).is_some())
        }
    }

    fn time_in_state(&self, alt: f64) -> bool {
        match self.s.time_in_state {
            TimeInState::Off => false,
            TimeInState::On => true,
            TimeInState::Auto => FIFO_BANDS.iter().any(|&(a, b)| alt >= a && alt < b),
        }
    }

    fn exposure_cost(&self, seconds: f64) -> f64 {
        match self.s.exposure_mode {
            ExposureMode::Ignore => 0.0,
            _ => self.s.exposure_cost * (seconds - self.s.exposure_allowance_s).max(0.0),
        }
    }

    fn insert(&mut self, new: Label) -> Option<u32> {
        let st = new.node as usize * self.nl + new.level as usize;
        let time = self.time_on[new.level as usize];
        let f = file(&mut self.labels, &mut self.heads[st], new, &self.s.tolerance, time, self.s.max_labels);
        self.stats.dominated += f.dropped;
        self.stats.labels += f.made as usize;
        self.stats.capped += f.capped as usize;
        f.kept
    }

    fn push(&mut self, new: Label) {
        let hf = self.h.fuel(new.node);
        if new.left - hf < self.s.reserve - 1e-9 {
            self.stats.infeasible += 1;
            return;
        }
        let h = self.h.cost(self.p.model, new.node, new.level, &new.state);
        if !h.is_finite() {
            self.stats.infeasible += 1;
            return;
        }
        let Some(id) = self.insert(new) else { return };
        if new.node == self.mesh.b && self.best_goal.is_none_or(|g| new.cost < self.labels[g as usize].cost) {
            self.best_goal = Some(id);
        }
        self.open.push(Open { f: new.cost + self.s.inflation * h, h, id });
    }

    fn block(&mut self, b: Block) {
        *self.blocked.entry((b.what, b.vol)).or_default() += 1;
    }

    /// Whether the ramp of a level change to `alt` made where label `from` is, `d_new` metres long, clears every hard
    /// limit: flown ending there over the way the label came, together with the changes made there just before it.
    /// Err(None) where it would reach back into an earlier change's ramp. Ok with the metres of it that reach back
    /// past A, flown there on the spot.
    fn ramp_clear(&mut self, from: u32, alt: f64, d_new: f64) -> Result<f64, Option<Block>> {
        let mut i = from;
        let mut total = d_new;
        while self.labels[i as usize].kind == CHANGE {
            total += self.labels[i as usize].change_m as f64;
            i = self.labels[i as usize].prev;
        }
        let alt0 = self.labels[i as usize].alt;
        if total < 1.0 || (alt - alt0).abs() < 1.0 {
            return Ok(0.0);
        }
        let up = alt > alt0;
        let grade = (alt - alt0) / total;
        // `back` metres before the point: the ramp's height, and what the way there is flown at with it.
        let flown = |back: f64, old: f64| {
            let r = alt - grade * back;
            if up { old.max(r) } else { old.min(r) }
        };
        let mut back = 0.0;
        let mut j = i;
        while back < total - 1e-6 {
            let lj = self.labels[j as usize];
            match lj.kind {
                // It reaches A: the rest is climbed there on the spot.
                BEGIN => return Ok(total - back),
                CHANGE => return Err(None),
                _ => {}
            }
            let p = self.labels[lj.prev as usize];
            let mesh = self.mesh;
            let (np, nj) = (&mesh.nodes[p.node as usize], &mesh.nodes[lj.node as usize]);
            let len = short_leg(np.ll, nj.ll).0.max(1e-6);
            let cover = (total - back).min(len);
            // A join that meets only the terrain and the ceiling, flown within the window: where the ramp over it
            // stays over its highest floor anywhere and under the ceiling, no piece of it can be refused.
            let jn = mesh.join_of(p.node, lj.node);
            let pr = jn.map(|k| self.profile(k, p.node, lj.node));
            let quiet = pr.is_some_and(|p| p.quiet);
            if quiet && self.c.in_window(p.t) && self.c.in_window(lj.t) {
                let (ra, rb) = (alt - grade * back, alt - grade * (back + cover));
                let (old_lo, old_hi) = (p.alt.min(lj.alt), p.alt.max(lj.alt));
                // Climbing, it flies the higher of the way and the ramp; descending, the lower.
                let lo = if up { old_lo } else { old_lo.min(ra).min(rb) };
                let hi = old_hi.max(ra).max(rb);
                let floor = jn.map_or(f64::INFINITY, |k| self.floor_along(k, p.node, lj.node));
                if lo >= floor && hi <= self.c.params.ceiling {
                    back += len;
                    j = lj.prev;
                    continue;
                }
            }
            let pieces = (cover / RAMP_PIECE_M).ceil().max(1.0) as usize;
            // A point `x` metres back from the change, on this join (from `lj` back toward `p`).
            let at = |x: f64| {
                let f = 1.0 - (x - back) / len;
                let sd = Sd::new(np.at.s + (nj.at.s - np.at.s) * f, np.at.d + (nj.at.d - np.at.d) * f);
                let old = p.alt + (lj.alt - p.alt) * f;
                let t = p.t + ((lj.t - p.t) as f64 * f).round() as i64;
                (sd, flown(x, old), old, t)
            };
            for k in 0..pieces {
                let (x0, x1) = (back + cover * k as f64 / pieces as f64, back + cover * (k + 1) as f64 / pieces as f64);
                let (s0, a0, o0, t0) = at(x0);
                let (s1, a1, o1, t1) = at(x1);
                if (a0 - o0).abs() < 0.5 && (a1 - o1).abs() < 0.5 {
                    continue;
                }
                let lc = match pr {
                    Some(p) => self.c.leg_near(&p.vols, s1, a1, t1, s0, a0, t0),
                    None => self.c.leg(s1, a1, t1, s0, a0, t0),
                };
                if let Some((b, _)) = lc.blocked {
                    return Err(Some(b));
                }
            }
            back += len;
            j = lj.prev;
        }
        Ok(0.0)
    }

    /// A level change where the label is, to level `k`.
    fn change(&mut self, from: u32, l: &Label, k: u16) {
        let Some(alt) = self.level_alt(l.node, k) else { return };
        if (alt - l.alt).abs() < 1.0 && l.level != START {
            return;
        }
        self.stats.priced += 1;
        let m = self.p.model;
        let Some(mut x) = level_change(m, self.p.tables, &l.state, l.alt, alt, self.s) else { return };
        let at = self.mesh.nodes[l.node as usize].at;
        if let Some(b) = self.c.at(at, alt, l.t).blocked {
            self.block(b);
            return;
        }
        match self.ramp_clear(from, alt, x.distance_m) {
            Ok(short) => {
                // What reaches back past A is flown there on the spot: no cruise saved over ground it doesn't have.
                if short > 0.0 && x.distance_m > 0.0 {
                    let f = (short / x.distance_m).min(1.0);
                    x.used += f * x.cruise_used;
                    x.time_s += f * x.cruise_s;
                }
            }
            Err(Some(b)) => {
                self.block(b);
                return;
            }
            Err(None) => return,
        }
        let state = burn(m, &l.state, x.used);
        let counted = l.level != START && (alt - l.alt).abs() >= 1.0;
        let levels = if counted { self.s.level_change_cost * levels_crossed(l.alt, alt, self.c.params.band_step) } else { 0.0 };
        self.push(Label {
            cost: l.cost + x.cost(self.s.cost_index) + levels,
            left: m.left(&state),
            used: l.used + x.used,
            t: l.t + (x.time_s * 1000.0).round() as i64,
            state,
            alt,
            levels: l.levels + levels,
            airspeed: 0.0,
            change_m: x.distance_m as f32,
            change_s: x.flown_s as f32,
            changes: l.changes + counted as u16,
            kind: CHANGE,
            level: k,
            prev: from,
            next: NONE,
            dead: false,
            ..*l
        });
    }

    /// A join from where the label is to point `v` at the same level.
    fn join(&mut self, from: u32, l: &Label, v: u32, jn: usize) {
        let Some(alt_v) = self.level_alt(v, l.level) else { return };
        self.stats.priced += 1;
        let m = self.p.model;
        let (pu, pv) = (&self.mesh.nodes[l.node as usize], &self.mesh.nodes[v as usize]);
        let (pu_at, pv_at) = (pu.at, pv.at);
        // On the ellipsoid, by the local radii: a join is a few kilometres at most (GEODESY_PLAN step 4).
        let (d, course) = short_leg(pu.ll, pv.ll);
        let mid = Sd::new((pu_at.s + pv_at.s) / 2.0, (pu_at.d + pv_at.d) / 2.0);
        let mid_alt = (l.alt + alt_v) / 2.0;
        let a = self.air.at(mid, mid_alt, l.t);
        let head = -tailwind(&a.wind, course);
        let Some(v_air) = self
            .p
            .tables
            .best_speed(m, &l.state, mid_alt, head, self.s.cost_index)
            .or_else(|| {
                tables::best_speed(m, &l.state, &atmos::at(mid_alt, a.temp_c), head, self.s.cost_index).map(|b| b.0)
            })
            .map(|v| v.clamp(self.s.airspeed_min, self.s.airspeed_max))
        else {
            return;
        };
        let leg = Leg { distance_m: d, course_deg: course, alt_from_m: mid_alt, alt_to_m: mid_alt };
        let Ok(flown) = perf::leg(m, &l.state, &leg, &a.wind, a.temp_c, v_air) else { return };
        let (mut used, mut time, mut state) = (flown.used, flown.time_s, flown.end);
        let dh = alt_v - l.alt;
        if dh.abs() >= 1.0 {
            // Following the floor: the ramp's rate, and what it takes over the level join.
            let rate = dh / time.max(1e-6);
            if rate > self.s.climb_mps + 1e-6 || -rate > self.s.descent_mps + 1e-6 {
                return;
            }
            let Some(x) = level_change(m, self.p.tables, &state, l.alt, alt_v, self.s) else { return };
            used += x.used;
            time += x.time_s;
            state = burn(m, &state, x.used);
        }
        let t1 = l.t + (time * 1000.0).round() as i64;
        let pr = self.profile(jn, l.node, v);
        let lc = self.c.leg_profile(pr, l.alt, l.t, alt_v, t1);
        if let Some((b, _)) = lc.blocked {
            self.block(b);
            return;
        }
        if self.s.exposure_mode == ExposureMode::Avoid && lc.exposed_s > 0.0 && !self.start_exposed {
            if let Some(k) = lc.first_exposed {
                *self.avoided.entry(k).or_default() += 1;
            }
            return;
        }
        let exposed = l.exposed as f64 + lc.exposed_s;
        let seen = self.s.visibility_cost * lc.visible_s + self.s.masking_bonus * used / time.max(1e-6) * lc.unhidden_s;
        let turns = if l.heading.is_finite() { self.s.turn_cost * turn(l.heading as f64, course) / 90.0 } else { 0.0 };
        let cost = l.cost
            + used
            + self.s.cost_index * time / 60.0
            + lc.cost
            + (self.exposure_cost(exposed) - self.exposure_cost(l.exposed as f64))
            + seen
            + turns;
        self.push(Label {
            cost,
            left: m.left(&state),
            used: l.used + used,
            t: t1,
            state,
            alt: alt_v,
            soft: l.soft + lc.cost,
            turns: l.turns + turns,
            exposed: exposed as f32,
            visible: l.visible + lc.visible_s as f32,
            seen: l.seen + seen as f32,
            heading: course as f32,
            airspeed: v_air as f32,
            change_m: 0.0,
            change_s: 0.0,
            kind: JOIN,
            node: v,
            prev: from,
            next: NONE,
            dead: false,
            ..*l
        });
    }

    fn expand(&mut self, id: u32) {
        let l = self.labels[id as usize];
        self.stats.expanded += 1;
        let left_m = self.h.dist[l.node as usize];
        if self.closest.is_none_or(|(_, m)| left_m < m) {
            self.closest = Some((id, left_m));
        }
        self.at_point[l.node as usize] += 1;
        if let Some(n) = self.at_level.get_mut(l.level as usize) {
            *n += 1;
        }
        if l.level == START {
            for k in 0..self.nl as u16 {
                self.change(id, &l, k);
            }
            return;
        }
        // Level changes where it is.
        let nc = self.c.levels.len() as u16;
        if let Some(fl) = self.floor_index()
            && l.level == fl
        {
            // From the floor to the first level over it.
            if let Some(k) = (0..nc).find(|&k| self.level_alt(l.node, k).is_some()) {
                self.change(id, &l, k);
            }
        } else {
            // To the next level the point has, up and down.
            if let Some(k) = self.next_level(l.node, l.level, true) {
                self.change(id, &l, k);
            }
            let down = self.next_level(l.node, l.level, false);
            if let Some(k) = down {
                self.change(id, &l, k);
            }
            if let Some(fl) = self.floor_index()
                && self.floors[l.node as usize].is_some()
                && down.is_none()
            {
                // The lowest level a point has goes down to its floor.
                self.change(id, &l, fl);
            }
        }
        let first = self.mesh.first_join(l.node);
        for (i, &v) in self.mesh.neighbours(l.node).iter().enumerate() {
            if v == l.node {
                continue;
            }
            self.join(id, &l, v, first + i);
        }
    }

    fn found(&self, goal: u32, proven: bool) -> Found {
        let mut chain = Vec::new();
        let mut i = goal;
        while i != NONE {
            chain.push(i);
            i = self.labels[i as usize].prev;
        }
        chain.reverse();
        let visits: Vec<Visit> = chain
            .iter()
            .map(|&i| {
                let l = &self.labels[i as usize];
                let n = &self.mesh.nodes[l.node as usize];
                Visit {
                    node: l.node,
                    at: n.ll,
                    sd: n.at,
                    alt_m: l.alt,
                    level: match l.level {
                        START => Level::Start,
                        k if k as usize == self.c.levels.len() => Level::Floor,
                        k => Level::Cruise(k),
                    },
                    t_ms: l.t,
                    airspeed_mps: l.airspeed as f64,
                    left: l.left,
                    cost: l.cost,
                    exposed_s: l.exposed as f64,
                    change_m: l.change_m as f64,
                    change_s: l.change_s as f64,
                }
            })
            .collect();
        let g = &self.labels[goal as usize];
        Found {
            visits,
            cost: Cost {
                total: g.cost,
                fuel: g.used,
                time_s: (g.t - self.p.depart_ms) as f64 / 1000.0,
                soft: g.soft,
                exposure: self.exposure_cost(g.exposed as f64),
                seen: g.seen as f64,
                levels: g.levels,
                turns: g.turns,
                changes: g.changes as u32,
                exposed_s: g.exposed as f64,
                visible_s: g.visible as f64,
            },
            proven,
        }
    }

    fn why_none(&self) -> String {
        // B out of reach of A on the mesh at all: what closes the way. Else what closed the most joins.
        let cut = if self.h.dist[self.mesh.a as usize].is_finite() { None } else { self.h.closed_by };
        let most = self.blocked.iter().max_by_key(|(k, n)| (**n, k.1)).map(|(&(what, vol), n)| (Block { what, vol }, *n));
        // Ways turned away as inside a threat's reach close it as surely as a refusal does: said where they're the most.
        let avoided = self.avoided.iter().max_by_key(|(k, n)| (**n, **k)).map(|(&k, &n)| (k, n));
        if cut.is_none()
            && let Some((k, n)) = avoided
            && most.is_none_or(|(_, m)| n > m)
        {
            let name = Some(self.c.name(k)).filter(|s| !s.is_empty()).unwrap_or("a threat");
            return format!("No route: every way on is inside {name}'s reach");
        }
        match cut.or(most.map(|m| m.0)) {
            Some(b) => {
                let d = self.c.describe(&b);
                let mut said = d.chars();
                let first = said.next().map(|c| c.to_lowercase().to_string()).unwrap_or_default();
                format!("No route: {first}{}", said.as_str())
            }
            None => "No route within its fuel and reserve".into(),
        }
    }
}

/// Searches `mesh` (built over `c`'s corridor) for the cheapest route from A to B by the settings, through `air`,
/// with `h` built for them.
pub fn search(mesh: &Mesh, c: &Constraints, air: &AirGrid, h: &Heuristic, p: &Problem, s: &Settings) -> Outcome {
    search_with(mesh, c, air, h, p, s, &Profiles::new(mesh.joins()))
}

/// `search`, with the joins' profiles the corridor's other searches share.
pub fn search_with(mesh: &Mesh, c: &Constraints, air: &AirGrid, h: &Heuristic, p: &Problem, s: &Settings, profiles: &Profiles) -> Outcome {
    let began = Instant::now();
    let nl = c.levels.len() + c.floor_level as usize;
    let mut sr = Search {
        mesh,
        c,
        air,
        h,
        p,
        s,
        nl,
        floors: mesh.nodes.iter().map(|n| c.floor(n.at)).collect(),
        caps: mesh.nodes.iter().map(|n| c.fine_cap(n.at)).collect(),
        time_on: Vec::new(),
        labels: Vec::new(),
        heads: vec![NONE; mesh.len() * nl.max(1)],
        open: BinaryHeap::new(),
        stats: Stats::default(),
        blocked: HashMap::new(),
        best_goal: None,
        start_exposed: false,
        avoided: HashMap::new(),
        closest: None,
        at_point: vec![0; mesh.len()],
        at_level: vec![0; nl],
        samples: Vec::new(),
        profiles,
        floor_along: vec![f64::NAN; mesh.joins()],
    };
    let sample = |sr: &Search, f: f64| Sample {
        ms: began.elapsed().as_secs_f64() * 1000.0,
        expanded: sr.stats.expanded,
        labels: sr.stats.labels,
        open: sr.open.len(),
        f,
        closest_m: sr.closest.map_or(f64::INFINITY, |c| c.1),
    };
    // Inside a threat's reach at every height a point has: nowhere there to be out of it.
    let exposed_at_all = |sr: &Search, node: u32| {
        let at = mesh.nodes[node as usize].at;
        let mut alts = (0..nl as u16).filter_map(|k| sr.level_alt(node, k)).peekable();
        alts.peek().is_some() && alts.all(|a| c.at(at, a, p.depart_ms).exposed > 0)
    };
    // A is judged at its own height and at every level it can leave on: a start under the ground there is masked by
    // it, yet every way out is in view.
    let a_at = mesh.nodes[mesh.a as usize].at;
    sr.start_exposed = c.at(a_at, p.alt_m, p.depart_ms).exposed > 0
        || exposed_at_all(&sr, mesh.a)
        || exposed_at_all(&sr, mesh.b);
    sr.time_on = (0..nl)
        .map(|k| match c.levels.get(k) {
            Some(&a) => sr.time_in_state(a),
            None => sr.time_in_state(c.params.floor_agl),
        })
        .collect();
    let start = Label {
        cost: 0.0,
        left: p.model.left(&p.start),
        used: 0.0,
        t: p.depart_ms,
        state: p.start,
        alt: p.alt_m,
        soft: 0.0,
        levels: 0.0,
        turns: 0.0,
        exposed: 0.0,
        visible: 0.0,
        seen: 0.0,
        heading: f32::NAN,
        airspeed: 0.0,
        change_m: 0.0,
        change_s: 0.0,
        changes: 0,
        kind: BEGIN,
        level: START,
        node: mesh.a,
        prev: NONE,
        next: NONE,
        dead: false,
    };
    let mut outcome_goal = None;
    let mut last_f = 0.0;
    if nl > 0 {
        sr.labels.push(start);
        sr.open.push(Open { f: 0.0, h: 0.0, id: 0 });
        while let Some(o) = sr.open.pop() {
            let l = sr.labels[o.id as usize];
            if l.dead {
                continue;
            }
            last_f = o.f;
            if l.node == mesh.b && l.level != START {
                outcome_goal = Some((o.id, true));
                break;
            }
            if sr.stats.expanded.is_multiple_of(128) && began.elapsed().as_secs_f64() * 1000.0 > s.budget_ms {
                sr.stats.budget_hit = true;
                break;
            }
            if sr.stats.expanded > 0 && sr.stats.expanded.is_multiple_of(SAMPLE_EVERY) {
                let x = sample(&sr, o.f);
                sr.samples.push(x);
            }
            sr.expand(o.id);
        }
    }
    let x = sample(&sr, last_f);
    sr.samples.push(x);
    if outcome_goal.is_none() && sr.stats.budget_hit {
        outcome_goal = sr.best_goal.map(|g| (g, false));
    }
    sr.stats.ms = began.elapsed().as_secs_f64() * 1000.0;
    sr.stats.bytes = sr.labels.capacity() * std::mem::size_of::<Label>()
        + sr.heads.capacity() * 4
        + sr.open.capacity() * std::mem::size_of::<Open>();
    let found = outcome_goal.map(|(g, proven)| sr.found(g, proven));
    let why_none = match (&found, sr.stats.budget_hit) {
        (Some(_), _) => None,
        (None, true) => Some(format!("No route found within the budget, {:.0} ms", s.budget_ms)),
        (None, false) => Some(sr.why_none()),
    };
    let avoided = sr.avoided.iter().max_by_key(|(k, n)| (**n, **k)).map(|(&k, _)| k);
    let mut refused: Vec<(String, u32)> = sr.blocked.iter().map(|(&(what, vol), &n)| (c.describe(&Block { what, vol }), n)).collect();
    refused.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut avoided_by: Vec<(String, u32)> = sr
        .avoided
        .iter()
        .map(|(&k, &n)| (Some(c.name(k)).filter(|n| !n.is_empty()).unwrap_or("a threat").to_string(), n))
        .collect();
    avoided_by.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let progress = Progress {
        inflation: s.inflation,
        budget_ms: s.budget_ms,
        start_m: h.dist[mesh.a as usize],
        closest: sr.closest.map(|(id, _)| sr.found(id, false)),
        closest_m: sr.closest.map_or(f64::INFINITY, |c| c.1),
        at_point: std::mem::take(&mut sr.at_point),
        at_level: std::mem::take(&mut sr.at_level),
        states: mesh.len() * nl,
        refused,
        avoided: avoided_by,
        samples: std::mem::take(&mut sr.samples),
    };
    Outcome { found, stats: sr.stats, why_none, avoided, progress, first: None }
}

#[cfg(test)]
mod tests;
