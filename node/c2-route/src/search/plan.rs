//! A plan from A to B (step 4.1): the compile, the mesh, the air and the heuristic built over a corridor, and the
//! search run on them. With `corridor_width = auto` the corridor starts at a quarter of the distance (at least
//! 20 km) and doubles while no route is found, until a route is, the corridor is wider than the fuel could reach
//! across, the widest (500 km) has been tried, or the budget is spent (one budget for all the tries).

use std::time::Instant;

use super::{search, AirGrid, Heuristic, Outcome, Problem, Settings};
use crate::compile::{Constraints, Inputs, Params, Vehicle, Window};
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

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// The vehicle's figures the compile takes in place of `none`.
pub fn vehicle(m: &Model) -> Vehicle {
    Vehicle { ceiling_m: m.limits.ceiling_m, wind_limit_mps: m.limits.wind_mps, gust_limit_mps: m.limits.gust_mps }
}

/// The times a flight from `depart_ms` may take: its longest flight (`max_flight_time`, or the vehicle's).
pub fn window(e: &Effective, m: &Model, depart_ms: i64) -> Window {
    let minutes = match e.get("max_flight_time") {
        Some(Value::Num(n)) => n.min(m.limits.flight_time_min),
        _ => m.limits.flight_time_min,
    };
    Window { from_ms: depart_ms, to_ms: depart_ms + (minutes * 60_000.0) as i64 }
}

pub fn plan(r: &Request) -> Plan {
    let began = Instant::now();
    let frame = Frame::new(r.a, r.b);
    let params = Params::from_settings(r.settings, &vehicle(r.model));
    let mut settings = Settings::from_settings(r.settings, r.model);
    let budget = settings.budget_ms;
    let win = window(r.settings, r.model, r.depart_ms);
    let widths = match mesh::corridor_width(r.settings) {
        Some(w) => vec![w],
        None => mesh::auto_widths(frame.length),
    };
    let problem = Problem { model: r.model, tables: r.tables, start: r.start, alt_m: r.alt_m, depart_ms: r.depart_ms };
    let mut out = Plan { tries: Vec::new(), refused: None };
    for width in widths {
        let t = Instant::now();
        let c = Constraints::compile(frame.clone(), width, params.clone(), win, r.inputs);
        let compile_ms = ms(t);
        let t = Instant::now();
        let mesh = match Mesh::build(frame.clone(), &Spec::from_settings(r.settings, width), &c.outlines()) {
            Ok(m) => m,
            Err(e) => {
                out.refused = Some(e);
                break;
            }
        };
        let mesh_ms = ms(t);
        let t = Instant::now();
        let air = AirGrid::build(&frame, c.area, r.winds, c.params.ceiling, c.params.band_step, win);
        let air_ms = ms(t);
        let t = Instant::now();
        let h = Heuristic::build(&mesh, &c, r.model, r.tables, &air, &r.start, &settings);
        let heuristic_ms = ms(t);
        settings.budget_ms = (budget - ms(began)).max(0.0);
        let outcome = search(&mesh, &c, &air, &h, &problem, &settings);
        let done = outcome.found.is_some() || outcome.stats.budget_hit;
        out.tries.push(Try {
            width_m: width,
            nodes: mesh.len(),
            joins: mesh.edges(),
            levels: c.levels.len() + c.floor_level as usize,
            compile_ms,
            mesh_ms,
            air_ms,
            heuristic_ms,
            outcome,
        });
        // Wider than the fuel could reach across and back: no wider corridor can hold a route.
        let reach = if h.fuel_per_m > 0.0 {
            (r.model.left(&r.start) - settings.reserve).max(0.0) / h.fuel_per_m
        } else {
            f64::INFINITY
        };
        if done || width / 2.0 > reach {
            break;
        }
    }
    out
}
