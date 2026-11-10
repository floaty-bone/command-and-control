//! Re-planning in flight (ROUTE_PLANNING_PLAN step 6.1): what is left of a live route against a few changes to it, in
//! the style of DWR and TASAR (survey C), and whether one is worth putting to the operator.
//!
//! - **The candidates**, each from where the asset is: a direct line to a later point of the route; one or two points
//!   inserted either side of the direct line to B; the route a level higher or lower; the route a tenth faster or
//!   slower. Each is walked as the route check walks (`check::walk`): one meeting a hard limit is dropped, the rest
//!   flown (`check::flight`) for time, fuel and exposure.
//! - **The best** is the one the order's own objective prices lowest (fuel, plus time at its cost index, plus
//!   exposure at its cost), and only if it beats what is left of the route.
//! - **Worth a proposal** once it saves at least `propose_if_time_saved` minutes, `propose_if_fuel_saved` percent of
//!   the fuel left to use, or `propose_if_exposure_cut` seconds of exposure: any one of them, each more than nothing.
//! - **Adopted or proposed** by `adopt.*`: a better route as `adopt.better_route` says, a re-plan forced by a hard
//!   limit as `adopt.hard_breach` says. Cut off from every operator the same rules hold, within the order's limits:
//!   a forced re-plan is flown whatever `adopt.hard_breach` says, as nobody can answer and the route as it stands
//!   breaks a limit; a better route is proposed and waits for the link.
//!
//! A full search on a new forecast run is the node's (`search::options` from where the asset is); its route is
//! judged here as one more candidate (`Kind::Search`).

use crate::check::{self, Flight, Walk, Waypoint};
use crate::geo::{bearing_deg, destination, distance_m};
use crate::perf::{self, Leg, Model, State, Wind};
use crate::settings::{Effective, Value};

/// Inserted points, metres either side of the direct line to B.
pub const OFFSETS_M: [f64; 2] = [3_000.0, 8_000.0];
/// A level change, metres up or down.
pub const LEVEL_STEP_M: f64 = 300.0;
/// A speed change, as a share of each point's airspeed.
pub const SPEED_STEP: f64 = 0.1;

/// What a candidate changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Direct,
    Inserted,
    Level,
    Speed,
    /// A full search, on a new forecast run.
    Search,
}

impl Kind {
    pub fn id(self) -> &'static str {
        match self {
            Kind::Direct => "direct",
            Kind::Inserted => "inserted",
            Kind::Level => "level",
            Kind::Speed => "speed",
            Kind::Search => "search",
        }
    }
}

/// A change to what is left of the route, from where the asset is.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub kind: Kind,
    /// "Direct to B", "1 point 3 km left", "300 m higher", "10% faster".
    pub label: String,
    pub route: Vec<Waypoint>,
}

fn num(e: &Effective, key: &str, or: f64) -> f64 {
    match e.get(key) {
        Some(Value::Num(n)) => *n,
        _ => or,
    }
}

fn text<'a>(e: &'a Effective, key: &str, or: &'a str) -> &'a str {
    match e.get(key) {
        Some(Value::Text(t)) => t,
        _ => or,
    }
}

/// When a better route is worth a proposal.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thresholds {
    pub time_s: f64,
    /// Percent of the fuel or energy what is left of the route uses.
    pub fuel_pct: f64,
    pub exposure_s: f64,
}

impl Thresholds {
    pub fn of(e: &Effective) -> Thresholds {
        Thresholds {
            time_s: num(e, "propose_if_time_saved", 3.0) * 60.0,
            fuel_pct: num(e, "propose_if_fuel_saved", 5.0),
            exposure_s: num(e, "propose_if_exposure_cut", 1.0),
        }
    }
}

/// How a route is priced against another: the order's own objective.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Weights {
    pub cost_index: f64,
    pub exposure_cost: f64,
}

impl Weights {
    pub fn of(e: &Effective) -> Weights {
        Weights { cost_index: num(e, "cost_index", 0.3), exposure_cost: num(e, "exposure_cost", 50.0) }
    }
}

/// Fuel, plus time at the cost index (a second worth `cost_index` seconds of the route's own burn), plus exposure.
/// Where no fuel is counted, time alone.
pub fn objective(f: &Flight, burn_per_s: f64, w: &Weights) -> f64 {
    if burn_per_s <= 0.0 {
        return f.time_s + w.exposure_cost * f.exposed_s;
    }
    f.fuel_used + w.cost_index.max(0.01) * burn_per_s * f.time_s + w.exposure_cost * f.exposed_s
}

/// What a route saves over another; negative where it costs more.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Saving {
    pub time_s: f64,
    pub fuel_pct: f64,
    pub exposure_s: f64,
}

impl Saving {
    pub fn of(now: &Flight, new: &Flight) -> Saving {
        let fuel_pct = if now.fuel_used > 0.0 { (now.fuel_used - new.fuel_used) / now.fuel_used * 100.0 } else { 0.0 };
        Saving { time_s: now.time_s - new.time_s, fuel_pct, exposure_s: now.exposed_s - new.exposed_s }
    }

    /// Past at least one threshold, each saving more than nothing.
    pub fn worth(&self, t: &Thresholds) -> bool {
        (self.time_s > 0.0 && self.time_s >= t.time_s)
            || (self.fuel_pct > 0.0 && self.fuel_pct >= t.fuel_pct)
            || (self.exposure_s > 0.0 && self.exposure_s >= t.exposure_s)
    }

    /// In one line: "6 min faster, 9% less fuel"; what it costs said too ("2 min slower, 12% less fuel").
    pub fn line(&self) -> String {
        let mut parts = Vec::new();
        let t = self.time_s.abs();
        if t >= 30.0 {
            let amount = if t >= 90.0 { format!("{:.0} min", t / 60.0) } else { format!("{t:.0} s") };
            parts.push(format!("{amount} {}", if self.time_s > 0.0 { "faster" } else { "slower" }));
        }
        if self.fuel_pct.abs() >= 0.5 {
            parts.push(format!("{:.0}% {} fuel", self.fuel_pct.abs(), if self.fuel_pct > 0.0 { "less" } else { "more" }));
        }
        if self.exposure_s.abs() >= 1.0 {
            parts.push(format!("{:.0} s {} exposed", self.exposure_s.abs(), if self.exposure_s > 0.0 { "less" } else { "more" }));
        }
        if parts.is_empty() { "Much the same".to_string() } else { parts.join(", ") }
    }
}

/// The changes tried on what is left of a route (`rest[0]` is where the asset is).
pub fn candidates(rest: &[Waypoint], m: &Model, start: &State) -> Vec<Candidate> {
    let mut out = Vec::new();
    if rest.len() < 2 {
        return out;
    }
    let here = rest[0];
    let b = *rest.last().expect("two points");
    let n = rest.len();
    // A direct line to each later point, the rest as it was.
    for k in 2..n {
        let mut route = vec![here];
        route.extend_from_slice(&rest[k..]);
        let label = if k == n - 1 { "Direct to B".to_string() } else { format!("Direct to point {k}") };
        out.push(Candidate { kind: Kind::Direct, label, route });
    }
    // One or two points either side of the direct line to B, at the route's cruise.
    let cruise = rest[1..n - 1].iter().map(|w| w.alt_m).fold(here.alt_m.max(b.alt_m), f64::max);
    let v = rest[1].airspeed_mps;
    let length = distance_m(here.at, b.at);
    let course = bearing_deg(here.at, b.at);
    for o in OFFSETS_M {
        if length < 2.0 * o {
            continue;
        }
        for (side, word) in [(-90.0, "left"), (90.0, "right")] {
            let off = |f: f64| Waypoint { at: destination(destination(here.at, course, length * f), course + side, o), alt_m: cruise, airspeed_mps: v };
            let km = o / 1000.0;
            out.push(Candidate {
                kind: Kind::Inserted,
                label: format!("1 point {km:.0} km {word}"),
                route: vec![here, off(0.5), Waypoint { airspeed_mps: v, ..b }],
            });
            out.push(Candidate {
                kind: Kind::Inserted,
                label: format!("2 points {km:.0} km {word}"),
                route: vec![here, off(1.0 / 3.0), off(2.0 / 3.0), Waypoint { airspeed_mps: v, ..b }],
            });
        }
    }
    // The route a level higher or lower, from where it is.
    for (d, word) in [(LEVEL_STEP_M, "higher"), (-LEVEL_STEP_M, "lower")] {
        let route: Vec<Waypoint> =
            rest.iter().enumerate().map(|(i, w)| if i == 0 { *w } else { Waypoint { alt_m: (w.alt_m + d).max(0.0), ..*w } }).collect();
        out.push(Candidate { kind: Kind::Level, label: format!("{LEVEL_STEP_M:.0} m {word}"), route });
    }
    // A tenth faster or slower, where the airframe flies it.
    for (f, word) in [(1.0 + SPEED_STEP, "faster"), (1.0 - SPEED_STEP, "slower")] {
        let route: Vec<Waypoint> =
            rest.iter().enumerate().map(|(i, w)| if i == 0 { *w } else { Waypoint { airspeed_mps: w.airspeed_mps * f, ..*w } }).collect();
        if flies(m, start, &route) {
            out.push(Candidate { kind: Kind::Speed, label: format!("{:.0}% {word}", SPEED_STEP * 100.0), route });
        }
    }
    out
}

/// Whether the model flies every leg at its airspeed, in still air.
fn flies(m: &Model, start: &State, route: &[Waypoint]) -> bool {
    route.windows(2).all(|p| {
        let leg = Leg { distance_m: distance_m(p[0].at, p[1].at).max(1.0), course_deg: bearing_deg(p[0].at, p[1].at), alt_from_m: p[0].alt_m, alt_to_m: p[1].alt_m };
        perf::leg(m, start, &leg, &Wind::default(), None, p[1].airspeed_mps).is_ok()
    })
}

/// A candidate worth putting forward, with what it saves.
#[derive(Debug, Clone, PartialEq)]
pub struct Proposal {
    pub kind: Kind,
    pub label: String,
    pub route: Vec<Waypoint>,
    pub flight: Flight,
    pub saving: Saving,
    /// Its price by the order's objective, against the route's `now_cost`.
    pub cost: f64,
    pub now_cost: f64,
}

/// What is left of the route, flown: its figures, and its first hard limit if it meets one.
#[derive(Debug, Clone, PartialEq)]
pub struct Current {
    pub flight: Flight,
    pub breach: Option<check::Finding>,
}

pub fn current(w: &Walk, rest: &[Waypoint], t0_ms: i64, now_ms: i64) -> Current {
    let breach = check::walk(w, rest, t0_ms, now_ms).into_iter().find(|f| f.hard);
    Current { flight: check::flight(w, rest, t0_ms), breach }
}

/// A route judged against what is left of the current one: None if it meets a hard limit or costs no less.
pub fn judge(w: &Walk, now: &Flight, c: Candidate, t0_ms: i64, now_ms: i64, weights: &Weights) -> Option<Proposal> {
    if check::walk(w, &c.route, t0_ms, now_ms).iter().any(|f| f.hard) {
        return None;
    }
    let flight = check::flight(w, &c.route, t0_ms);
    if flight.ran_out && !w.model.endless {
        return None;
    }
    let burn = if now.time_s > 0.0 { now.fuel_used / now.time_s } else { 0.0 };
    let cost = objective(&flight, burn, weights);
    let now_cost = objective(now, burn, weights);
    (cost < now_cost).then(|| Proposal { kind: c.kind, label: c.label, route: c.route, flight, saving: Saving::of(now, &flight), cost, now_cost })
}

/// The best candidate, if it is worth a proposal.
pub fn best(proposals: impl IntoIterator<Item = Proposal>, t: &Thresholds) -> Option<Proposal> {
    proposals.into_iter().filter(|p| p.saving.worth(t)).min_by(|a, b| a.cost.total_cmp(&b.cost))
}

/// The candidate test: every change to what is left of the route, the best worth a proposal.
pub fn check(w: &Walk, rest: &[Waypoint], t0_ms: i64, now_ms: i64, e: &Effective) -> (Current, Option<Proposal>) {
    let now = current(w, rest, t0_ms, now_ms);
    let weights = Weights::of(e);
    let judged: Vec<Proposal> =
        candidates(rest, w.model, &w.start).into_iter().filter_map(|c| judge(w, &now.flight, c, t0_ms, now_ms, &weights)).collect();
    let found = best(judged, &Thresholds::of(e));
    (now, found)
}

/// Why a route is being changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cause {
    /// A better route found in flight.
    BetterRoute,
    /// The route as it stands meets a hard limit.
    HardBreach,
}

/// What is done with a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Flown at once, and said.
    Adopt,
    /// Put to the operator, drawn on the map, until used, rejected or withdrawn.
    Propose,
}

/// `adopt.*` for a change. `ask` is a proposal too: on the order it waits for a person either way. Cut off, a forced
/// re-plan is flown whatever the setting says: the route breaks a limit and nobody can answer.
pub fn action(e: &Effective, cause: Cause, cut_off: bool) -> Action {
    let rule = match cause {
        Cause::BetterRoute => text(e, "adopt.better_route", "propose"),
        Cause::HardBreach => text(e, "adopt.hard_breach", "auto"),
    };
    match (rule, cause, cut_off) {
        ("auto", _, _) => Action::Adopt,
        (_, Cause::HardBreach, true) => Action::Adopt,
        _ => Action::Propose,
    }
}

#[cfg(test)]
mod tests;
