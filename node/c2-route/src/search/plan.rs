//! A plan from A to B (step 4.1): the compile, the mesh, the air and the heuristic built over a corridor, and the
//! search run on them. With `corridor_width = auto` the corridor starts at a quarter of the distance (at least
//! 20 km) and doubles while no route is found, until a route is, the corridor is wider than the fuel could reach
//! across, the widest (500 km) has been tried, or the budget is spent (one budget for all the tries).
//!
//! Adapted to the distance (2026-11-11): the mesh is as coarse as the route is long (`mesh::auto_lateral`, a
//! hundredth of the distance, refined round outlines as ever), so a long route is planned on about as many points as
//! a short one; where that finds no route the same corridor is tried at a short route's spacing. In wind, a quick
//! greedy route bounds how long a route worth having can fly (`horizon`) and the search as set bounds the wind only
//! to then. Over 900 km of forecast wind: 53,149 points and no route proven in 58 s before; 7,567 points and the
//! route proven in 8 s, cheaper than the 2 km mesh's.

use std::time::Instant;

use super::{heuristic, search_with, AirGrid, Cost, Heuristic, Outcome, Problem, Profiles, Settings};
use crate::compile::{Always, Constraints, Inputs, Params, Vehicle, Window, Zone, ZoneKind};
use crate::geo::{Frame, LatLon};
use crate::mesh::{self, Mesh, Spec};
use crate::perf::tables::{self, Tables};
use crate::perf::{Model, State};
use crate::reach::Winds;
use crate::settings::{Effective, Value};
use crate::tube::Tube;

/// Everything a plan is made from.
pub struct Request<'a> {
    pub a: LatLon,
    pub b: LatLon,
    /// Where it is at A, m MSL.
    pub alt_m: f64,
    pub depart_ms: i64,
    pub start: State,
    pub model: &'a Model,
    pub tables: &'a Tables,
    pub winds: &'a dyn Winds,
    pub inputs: Inputs<'a>,
    /// The plan's settings (`settings::resolve`).
    pub settings: &'a Effective,
}

/// One corridor tried, and what each part of it took (ms).
#[derive(Debug, Clone, PartialEq)]
pub struct Try {
    pub width_m: f64,
    /// How far its corridor's spine strays from the line A–B, metres: 0 for the straight corridor, more for a tube
    /// along the track pass's route (`track`).
    pub bent_m: f64,
    /// The mesh's spacing in the open and near outlines, metres (`lateral_spacing`, `fine_spacing`).
    pub lateral_m: f64,
    pub fine_m: f64,
    pub nodes: usize,
    pub joins: usize,
    pub levels: usize,
    /// Each level's height, m MSL: the cruise levels, then the floor's as NaN.
    pub alts: Vec<f64>,
    pub compile_ms: f64,
    pub mesh_ms: f64,
    pub air_ms: f64,
    pub heuristic_ms: f64,
    pub outcome: Outcome,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Every corridor tried, the last the answer's.
    pub tries: Vec<Try>,
    /// The mesh error, where one was refused (too many points).
    pub refused: Option<String>,
    /// The track pass, where it ran (`track`).
    pub track: Option<super::track::Track>,
}

impl Plan {
    pub fn outcome(&self) -> Option<&Outcome> {
        self.tries.last().map(|t| &t.outcome)
    }
}

/// The width of the strip the ends are checked against the keep-ins in: only A and B are read.
const ENDS_STRIP_M: f64 = 2_000.0;

/// Why an order can't be planned for where its ends are, said at once: A or B outside every keep-in, or within a
/// keep-in's buffer of its edge, where everything is closed (`compile` §keep-ins). Worked out from the keep-ins alone,
/// with no terrain or weather, in milliseconds, rather than found after the corridor is built (minutes on a long
/// route). B is checked only against keep-ins that are always active: when it is reached isn't known yet.
pub fn ends_refused(r: &Request) -> Option<String> {
    ends_outside(r.a, r.b, r.depart_ms, r.inputs.zones, r.settings, r.model)
}

/// `ends_refused` from the order alone, before anything is fetched for its plan.
pub fn ends_outside(a: LatLon, b: LatLon, depart_ms: i64, zones: &[Zone], settings: &Effective, model: &Model) -> Option<String> {
    let keep_ins: Vec<Zone> = zones.iter().filter(|z| z.kind == ZoneKind::KeepIn).cloned().collect();
    if keep_ins.is_empty() {
        return None;
    }
    let frame = Frame::new(a, b);
    let params = Params::from_settings(settings, &vehicle(model));
    let buffer = params.zone_buffer;
    let win = window(settings, model, depart_ms);
    let c = Constraints::compile(frame.clone(), ENDS_STRIP_M, params, win, Inputs { zones: &keep_ins, ..Default::default() });
    let dist = |m: f64| if m >= 1000.0 { format!("{:.1} km", m / 1000.0) } else { format!("{m:.0} m") };
    let say = |end: &str, p: LatLon, t: Option<i64>| -> Option<String> {
        let (inside, name) = c.keep_in_margin(frame.to_sd(p), t)?;
        if inside < 0.0 {
            Some(format!("{end} outside every keep-in: {name} is {} away", dist(-inside)))
        } else if inside < buffer {
            Some(format!("{end} {} inside {name}'s edge, within its {} buffer", dist(inside), dist(buffer)))
        } else {
            None
        }
    };
    say("Starts", a, Some(depart_ms)).or_else(|| say("Ends", b, None))
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// The vehicle's figures the compile takes in place of `none`.
pub fn vehicle(m: &Model) -> Vehicle {
    Vehicle { ceiling_m: m.limits.ceiling_m, wind_limit_mps: m.limits.wind_mps, gust_limit_mps: m.limits.gust_mps, rcs_m2: m.nav.rcs_m2 }
}

/// The times a flight from `depart_ms` may take: its longest flight (`max_flight_time`, or the vehicle's).
pub fn window(e: &Effective, m: &Model, depart_ms: i64) -> Window {
    let minutes = match e.get("max_flight_time") {
        _ if !crate::settings::fuel_on(e) => crate::settings::ENDLESS_FLIGHT_MIN,
        Some(Value::Num(n)) => n.min(m.limits.flight_time_min),
        _ => m.limits.flight_time_min,
    };
    Window { from_ms: depart_ms, to_ms: depart_ms + (minutes * 60_000.0) as i64 }
}

/// The share of a search's budget it has as set, before a greedy search takes the rest.
pub const FIRST_SHARE: f64 = 0.6;
/// The greedy search's heuristic inflation: past 3 it finds a route in a few hundred expansions on long corridors.
pub const GREEDY_INFLATION: f64 = 3.0;

/// The share of a search's budget the quick greedy search before it may take, in wind (`Corridor::search_timed`).
pub const QUICK_SHARE: f64 = 0.2;

/// The latest a route costing no more than `cost` (one found costs) with time priced at `cost_index` (a minute)
/// can still be flying, ms since the epoch: every second of a route costs at least the least the vehicle can burn a
/// second (`flow`, `tables::least_per_s`) and the cost index, and no other term is ever below nothing. No route worth
/// having is flying after it, so the heuristic need bound the wind only to then (`AirGrid::until`). None where it
/// can fly free.
pub fn horizon(r: &Request, flow: f64, cost_index: f64, cost: f64) -> Option<i64> {
    let per_s = flow + cost_index / 60.0;
    (per_s > 0.0 && cost.is_finite()).then(|| r.depart_ms + (cost / per_s * 1000.0).ceil() as i64)
}

/// A route found, for the horizon of other searches across its corridor: what it costs but for its time, and its
/// time (s). Flown as it is under another cost index it costs `rest + cost_index × time`, so no route cheaper there
/// flies longer than that allows (`Corridor::horizon_for`).
fn known(s: &Settings, c: &Cost) -> (f64, f64) {
    (c.total - s.cost_index * c.time_s / 60.0, c.time_s)
}

/// A corridor built for a plan: its compile, mesh and air, which every search across it shares.
pub struct Corridor {
    pub width_m: f64,
    pub c: Constraints,
    pub mesh: Mesh,
    pub air: AirGrid,
    /// Every join at every height and time, for the heuristic (`heuristic::always`): worked out by the first search.
    always: std::sync::OnceLock<Vec<Always>>,
    /// Each join's profile, worked out as the searches across it fly it and shared by them all.
    profiles: Profiles,
    /// The route found across it (`known`) and the least the vehicle burns a second, in wind: searches for other
    /// cost indices across it take their horizon from them (`horizon_for`).
    known: Option<(f64, f64)>,
    flow: f64,
}

impl Corridor {
    /// Builds one, `width` metres wide: with the time each part took (compile, mesh, air), or the mesh's refusal.
    pub fn build(r: &Request, width: f64) -> Result<(Corridor, [f64; 3]), String> {
        let frame = Frame::new(r.a, r.b);
        Corridor::build_with(r, &Tube::straight(frame.length, width), &Spec::from_settings(r.settings, width, frame.length))
    }

    /// One from parts already built (the track pass's, `track`).
    pub(super) fn from_parts(width_m: f64, c: Constraints, mesh: Mesh, air: AirGrid) -> Corridor {
        let profiles = Profiles::new(mesh.joins());
        Corridor { width_m, c, mesh, air, always: Default::default(), profiles, known: None, flow: 0.0 }
    }

    /// `build`, round `tube` (straight, or bent along the track pass's route), its mesh to `spec`.
    fn build_with(r: &Request, tube: &Tube, spec: &Spec) -> Result<(Corridor, [f64; 3]), String> {
        let frame = Frame::new(r.a, r.b);
        let params = Params::from_settings(r.settings, &vehicle(r.model));
        let win = window(r.settings, r.model, r.depart_ms);
        let width = 2.0 * tube.half;
        let t = Instant::now();
        let c = Constraints::compile_tube(frame.clone(), tube.clone(), params, win, r.inputs);
        let compile_ms = ms(t);
        let t = Instant::now();
        let spec = Spec { width, tube: (!tube.is_straight()).then(|| tube.clone()), ..spec.clone() };
        let mesh = Mesh::build_open(frame.clone(), &spec, &c.outlines(), Some(&c))?;
        let mesh_ms = ms(t);
        let t = Instant::now();
        let air = AirGrid::build_in(&frame, c.area, &c.tube, r.winds, c.params.ceiling, c.params.band_step, win, super::air::CELL_M);
        Ok((Corridor::from_parts(width, c, mesh, air), [compile_ms, mesh_ms, ms(t)]))
    }

    /// Its mesh rebuilt to `spec` (ms).
    fn remesh(&mut self, spec: &Spec) -> Result<f64, String> {
        let t = Instant::now();
        let tube = &self.c.tube;
        let spec = Spec { width: 2.0 * tube.half, tube: (!tube.is_straight()).then(|| tube.clone()), ..spec.clone() };
        self.mesh = Mesh::build_open(self.mesh.frame.clone(), &spec, &self.c.outlines(), Some(&self.c))?;
        self.always = Default::default();
        self.profiles = Profiles::new(self.mesh.joins());
        Ok(ms(t))
    }

    /// A search across it with these settings: its heuristic built for them (ms), the heuristic's least fuel a
    /// metre, and what it found.
    pub fn search(&self, r: &Request, settings: &Settings) -> (f64, f64, Outcome) {
        let t = Instant::now();
        let always = self.always.get_or_init(|| heuristic::always(&self.mesh, &self.c));
        let bounded = settings.horizon_ms.map(|until| self.air.until(until));
        let air = bounded.as_ref().unwrap_or(&self.air);
        let h = Heuristic::build_with(&self.mesh, &self.c, r.model, r.tables, air, &r.start, settings, always);
        let heuristic_ms = ms(t);
        let left = (settings.budget_ms - heuristic_ms).max(0.0);
        // Most of what is left for the search as set; if it finds nothing in that, the rest for a greedy one
        // (inflation at least 3): a good route fast, marked not proven, rather than none.
        let s = Settings { budget_ms: left * FIRST_SHARE, ..settings.clone() };
        let t = Instant::now();
        let first = search_with(&self.mesh, &self.c, air, &h, &problem(r), &s, &self.profiles);
        if first.found.is_some() || !first.stats.budget_hit {
            return (heuristic_ms, h.fuel_per_m, first);
        }
        let greedy = Settings { budget_ms: (left - ms(t)).max(0.0), inflation: settings.inflation.max(GREEDY_INFLATION), ..settings.clone() };
        let mut second = search_with(&self.mesh, &self.c, air, &h, &problem(r), &greedy, &self.profiles);
        if let Some(f) = &mut second.found {
            f.proven = false;
        }
        second.first = Some(Box::new(first));
        (heuristic_ms, h.fuel_per_m, second)
    }

    /// `settings` with the horizon the route found across it gives at their cost index (the plan's other settings
    /// the same), where it is in wind.
    pub fn horizon_for(&self, r: &Request, settings: &Settings) -> Settings {
        let until = self.known.and_then(|(rest, t)| {
            horizon(r, self.flow, settings.cost_index, rest + settings.cost_index * t / 60.0)
        });
        Settings { horizon_ms: until.or(settings.horizon_ms), ..settings.clone() }
    }

    /// `search`, in wind first a quick greedy one for the horizon its route's cost gives (`horizon`), then the
    /// search as set within it: the same route, its heuristic's tailwind taken over the hours a route worth having
    /// can still be flying instead of the whole window (over 900 km of wind the bound was 16% under the route, 6%
    /// within the horizon). The quick route is the answer where the second finds none.
    fn search_timed(&self, r: &Request, settings: &Settings, flow: &dyn std::ops::Deref<Target = f64>) -> (f64, f64, Outcome) {
        // Only on a long route: on a short one the window is already near its flight time, so the quick search's
        // own heuristic (built over again) costs more than the horizon saves (a 67 km order: 1 s more).
        let long = mesh::auto_lateral(self.mesh.frame.length) > mesh::LATERAL_M;
        if settings.horizon_ms.is_some() || self.air.max_wind_mps <= 0.0 || !long {
            return self.search(r, settings);
        }
        let t = Instant::now();
        let quick =
            Settings { budget_ms: settings.budget_ms * QUICK_SHARE, inflation: settings.inflation.max(GREEDY_INFLATION), ..settings.clone() };
        let (quick_ms, _, q) = self.search(r, &quick);
        let until = q.found.as_ref().and_then(|f| horizon(r, **flow, settings.cost_index, f.cost.total));
        let s = Settings { budget_ms: (settings.budget_ms - ms(t)).max(0.0), horizon_ms: until, ..settings.clone() };
        let (heuristic_ms, fuel_per_m, o) = self.search(r, &s);
        let o = if o.found.is_none() && q.found.is_some() { q } else { o };
        (quick_ms + heuristic_ms, fuel_per_m, o)
    }
}

fn problem<'a>(r: &Request<'a>) -> Problem<'a> {
    Problem { model: r.model, tables: r.tables, start: r.start, alt_m: r.alt_m, depart_ms: r.depart_ms }
}

pub fn plan(r: &Request) -> Plan {
    plan_with(r, &Settings::from_settings(r.settings, r.model)).0
}

/// A plan with these search settings, and the corridor its answer came from.
pub fn plan_with(r: &Request, settings: &Settings) -> (Plan, Option<Corridor>) {
    let began = Instant::now();
    let frame = Frame::new(r.a, r.b);
    let budget = settings.budget_ms;
    let widths = match mesh::corridor_width(r.settings) {
        Some(w) => vec![w],
        None => mesh::auto_widths(frame.length),
    };
    let mut out = Plan { tries: Vec::new(), refused: None, track: None };
    if let Some(why) = ends_refused(r) {
        out.refused = Some(why);
        return (out, None);
    }
    let mut last = None;
    // The least the vehicle burns a second, for the horizon: worked out once, the first time wind needs it.
    let flow = std::cell::LazyCell::new(|| tables::least_per_s(r.model, &r.tables.alts));
    // The corridors to try in turn: the straight ones, and first, where the track pass (`track`) found a route
    // straying far from the line, a tube along it.
    let mut corridors: Vec<Tube> = widths.iter().map(|&w| Tube::straight(frame.length, w)).collect();
    if super::track::wanted(r.settings, frame.length) {
        let t = super::track::run(r, settings, budget * super::track::TRACK_SHARE);
        let reach = Spec::from_settings(r.settings, 0.0, frame.length);
        if let Some(tube) = super::track::tube_for(&t, r.settings, frame.length, reach.open.max(reach.lateral)) {
            corridors.insert(0, tube);
        }
        out.track = Some(t);
    }
    'widths: for tube in corridors {
        let width = 2.0 * tube.half;
        let bent = !tube.is_straight();
        // The spacing for the distance (auto), and where that is coarser than a short route's and finds no route
        // (a gap narrower than its points round an outline), the same corridor again at a short route's.
        let set = Spec::from_settings(r.settings, width, frame.length);
        let short = Spec::from_settings(r.settings, width, 0.0);
        let (mut k, [mut compile_ms, mut mesh_ms, mut air_ms]) = match Corridor::build_with(r, &tube, &set) {
            Ok(k) => k,
            Err(e) => {
                out.refused = Some(e);
                break;
            }
        };
        let mut spec = set.clone();
        let (done, reach) = loop {
            let s = Settings { budget_ms: (budget - ms(began)).max(0.0), ..settings.clone() };
            let (heuristic_ms, fuel_per_m, outcome) = k.search_timed(r, &s, &flow);
            let done = outcome.found.is_some() || outcome.stats.budget_hit;
            // Calm: every hour's tailwind is nothing, so no horizon would help.
            if k.air.max_wind_mps > 0.0
                && let Some(f) = &outcome.found
            {
                k.known = Some(known(settings, &f.cost));
                k.flow = *flow;
            }
            // Wider than the fuel could reach across and back: no wider corridor can hold a route.
            let reach = if fuel_per_m > 0.0 {
                (r.model.left(&r.start) - settings.reserve).max(0.0) / fuel_per_m
            } else {
                f64::INFINITY
            };
            out.tries.push(Try {
                width_m: width,
                bent_m: if bent { tube.off_line() } else { 0.0 },
                lateral_m: spec.lateral,
                fine_m: spec.fine,
                nodes: k.mesh.len(),
                joins: k.mesh.edges(),
                levels: k.c.levels.len() + k.c.floor_level as usize,
                alts: k.c.levels.iter().copied().chain(k.c.floor_level.then_some(f64::NAN)).collect(),
                compile_ms,
                mesh_ms,
                air_ms,
                heuristic_ms,
                outcome,
            });
            if done || spec == short {
                break (done, reach);
            }
            spec = short.clone();
            (compile_ms, air_ms) = (0.0, 0.0);
            mesh_ms = match k.remesh(&spec) {
                Ok(t) => t,
                Err(e) => {
                    out.refused = Some(e);
                    last = Some(k);
                    break 'widths;
                }
            };
        };
        // B itself closed at every time: no corridor gets there.
        let b_closed = k.c.closed_always(crate::geo::Sd::new(frame.length, 0.0)).is_some();
        last = Some(k);
        // A tube that holds no route: on to the straight corridors, as without it.
        if done || b_closed || (!bent && width / 2.0 > reach) {
            break;
        }
    }
    (out, last)
}
