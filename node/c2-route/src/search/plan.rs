//! A plan from A to B (step 4.1): the compile, the mesh, the air and the heuristic built over a corridor, and the
//! search run on them. With `corridor_width = auto` the corridor starts at a quarter of the distance (at least
//! 20 km) and doubles while no route is found, until a route is, the corridor is wider than the fuel could reach
//! across, the widest (500 km) has been tried, or the budget is spent (one budget for all the tries).

use std::time::Instant;

use super::{heuristic, search, AirGrid, Heuristic, Outcome, Problem, Settings};
use crate::compile::{Always, Constraints, Inputs, Params, Vehicle, Window, Zone, ZoneKind};
use crate::geo::{Frame, LatLon};
use crate::mesh::{self, Mesh, Spec};
use crate::perf::tables::Tables;
use crate::perf::{Model, State};
use crate::reach::Winds;
use crate::settings::{Effective, Value};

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

/// A corridor built for a plan: its compile, mesh and air, which every search across it shares.
pub struct Corridor {
    pub width_m: f64,
    pub c: Constraints,
    pub mesh: Mesh,
    pub air: AirGrid,
    /// Every join at every height and time, for the heuristic (`heuristic::always`): worked out by the first search.
    always: std::sync::OnceLock<Vec<Always>>,
}

impl Corridor {
    /// Builds one, `width` metres wide: with the time each part took (compile, mesh, air), or the mesh's refusal.
    pub fn build(r: &Request, width: f64) -> Result<(Corridor, [f64; 3]), String> {
        let frame = Frame::new(r.a, r.b);
        let params = Params::from_settings(r.settings, &vehicle(r.model));
        let win = window(r.settings, r.model, r.depart_ms);
        let t = Instant::now();
        let c = Constraints::compile(frame.clone(), width, params, win, r.inputs);
        let compile_ms = ms(t);
        let t = Instant::now();
        let mesh = Mesh::build_open(frame.clone(), &Spec::from_settings(r.settings, width), &c.outlines(), Some(&c))?;
        let mesh_ms = ms(t);
        let t = Instant::now();
        let air = AirGrid::build(&frame, c.area, r.winds, c.params.ceiling, c.params.band_step, win);
        Ok((Corridor { width_m: width, c, mesh, air, always: Default::default() }, [compile_ms, mesh_ms, ms(t)]))
    }

    /// A search across it with these settings: its heuristic built for them (ms), the heuristic's least fuel a
    /// metre, and what it found.
    pub fn search(&self, r: &Request, settings: &Settings) -> (f64, f64, Outcome) {
        let t = Instant::now();
        let always = self.always.get_or_init(|| heuristic::always(&self.mesh, &self.c));
        let h = Heuristic::build_with(&self.mesh, &self.c, r.model, r.tables, &self.air, &r.start, settings, always);
        let heuristic_ms = ms(t);
        let left = (settings.budget_ms - heuristic_ms).max(0.0);
        // Most of what is left for the search as set; if it finds nothing in that, the rest for a greedy one
        // (inflation at least 3): a good route fast, marked not proven, rather than none.
        let s = Settings { budget_ms: left * FIRST_SHARE, ..settings.clone() };
        let t = Instant::now();
        let first = search(&self.mesh, &self.c, &self.air, &h, &problem(r), &s);
        if first.found.is_some() || !first.stats.budget_hit {
            return (heuristic_ms, h.fuel_per_m, first);
        }
        let greedy = Settings { budget_ms: (left - ms(t)).max(0.0), inflation: settings.inflation.max(GREEDY_INFLATION), ..settings.clone() };
        let mut second = search(&self.mesh, &self.c, &self.air, &h, &problem(r), &greedy);
        if let Some(f) = &mut second.found {
            f.proven = false;
        }
        second.first = Some(Box::new(first));
        (heuristic_ms, h.fuel_per_m, second)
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
    let mut out = Plan { tries: Vec::new(), refused: None };
    if let Some(why) = ends_refused(r) {
        out.refused = Some(why);
        return (out, None);
    }
    let mut last = None;
    for width in widths {
        let (k, [compile_ms, mesh_ms, air_ms]) = match Corridor::build(r, width) {
            Ok(k) => k,
            Err(e) => {
                out.refused = Some(e);
                break;
            }
        };
        let s = Settings { budget_ms: (budget - ms(began)).max(0.0), ..settings.clone() };
        let (heuristic_ms, fuel_per_m, outcome) = k.search(r, &s);
        let done = outcome.found.is_some() || outcome.stats.budget_hit;
        // Wider than the fuel could reach across and back: no wider corridor can hold a route.
        let reach = if fuel_per_m > 0.0 {
            (r.model.left(&r.start) - settings.reserve).max(0.0) / fuel_per_m
        } else {
            f64::INFINITY
        };
        out.tries.push(Try {
            width_m: width,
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
        // B itself closed at every time: no corridor gets there.
        let b_closed = k.c.closed_always(crate::geo::Sd::new(frame.length, 0.0)).is_some();
        last = Some(k);
        if done || width / 2.0 > reach || b_closed {
            break;
        }
    }
    (out, last)
}
