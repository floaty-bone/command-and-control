//! Re-planning in flight on the asset's node (ROUTE_PLANNING_PLAN step 6.1). Each live order of this node's assets
//! that has a route is looked at again every `check_every` seconds of its settings and on every change to what it
//! reads (a zone, a hazard, a threat, a forecast run):
//!
//! - **Forced re-plans.** What is left of the route meets a hard limit (a zone activated across it): the order is
//!   planned again from where the asset is (`plans::plan_order`), and the new route flown or proposed as
//!   `adopt.hard_breach` says. The order says what changed and what was done: "R-12 active from 14:00Z · re-planned
//!   round it, +3 min".
//! - **Proposals.** Otherwise the candidates (`c2_route::replan`: a direct line to a later point, one or two inserted
//!   points, a level or speed change) are tried, and on a new forecast run a full search too. The best worth it by
//!   `propose_if_*` is flown or proposed as `adopt.better_route` says. One proposal per order: a better one replaces
//!   it, one that meets a hard limit or no longer beats the route is withdrawn, and so is one found on an older run.
//! - **Cut off** from every operator the same rules hold, within the order's limits: a forced re-plan is flown, a
//!   better route flown at once only if it still arrives before the order's end, and a proposal waits for the link.

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use c2_route::check::{self, Forecast, Limit, Limits, Walk, Waypoint};
use c2_route::compile::{Constraints, Inputs, Masking, Params, Vehicle, Window};
use c2_route::geo::{distance_m, Frame, LatLon as Ll};
use c2_route::mask::SharedGround;
use c2_route::perf::{self, Model};
use c2_route::reach::{Calm, Winds};
use c2_route::replan::{self, Action, Cause, Kind, Proposal};
use c2_route::settings::{self as table, Effective, Value};

use crate::node::{operators_heard, Node, State};
use crate::onboard::{held_ground, held_models, Disc};
use crate::pb::{CreateTask, DecideRoute, Point4, Route, RouteCost, RoutePoint, RouteProposal, Task};

/// How often the loop looks for work, seconds.
const EVERY_S: u64 = 5;
/// Held data is read this far round the route and its candidates, metres.
const MARGIN_M: f64 = 20_000.0;
/// A proposal is replaced only by one this much cheaper by the order's objective.
const BETTER: f64 = 0.99;

fn num(e: &Effective, key: &str) -> Option<f64> {
    match e.get(key) {
        Some(Value::Num(n)) => Some(*n),
        _ => None,
    }
}

/// The settings a route was planned with: its preset, then the numbers it used and the order's choices.
fn settings_of(route: &Route, task: &Task) -> Effective {
    let base = table::preset_index(&route.preset).unwrap_or_else(|| table::preset_index("range").expect("range"));
    let choices = task.plan.as_ref().map(|p| p.choices.clone()).unwrap_or_default();
    table::resolve(base, &[&crate::route::changes(&route.settings_used, &choices)])
}

fn waypoints(points: &[RoutePoint]) -> Vec<Waypoint> {
    points
        .iter()
        .filter_map(|p| {
            let a = p.at.as_ref()?;
            Some(Waypoint { at: Ll::new(a.lat_deg, a.lon_deg), alt_m: a.alt_m, airspeed_mps: p.airspeed_mps })
        })
        .collect()
}

/// What is left of a route from where the asset is: here, at its own height, then every point after the leg it is
/// nearest (as the route check reads it).
fn ahead_of(route: &[Waypoint], here: Ll, alt: f64) -> Vec<Waypoint> {
    if route.len() < 2 {
        return route.to_vec();
    }
    let off = |k: usize| {
        let f = Frame::new(route[k - 1].at, route[k].at);
        let p = f.to_sd(here);
        if (0.0..=f.length).contains(&p.s) { p.d.abs() } else { distance_m(here, route[k - 1].at).min(distance_m(here, route[k].at)) }
    };
    let next = (1..route.len()).fold(1, |best, k| if off(k) <= off(best) + 1.0 { k } else { best });
    let mut out = vec![Waypoint { at: here, alt_m: alt, airspeed_mps: route[next].airspeed_mps }];
    out.extend_from_slice(&route[next..]);
    out
}

/// One live order to look at, gathered under the lock.
struct Ask {
    task: Task,
    route: Route,
    settings: Effective,
    model: Model,
    start: perf::State,
    rest: Vec<Waypoint>,
    cut_off: bool,
}

/// What the loop keeps of each order between passes.
#[derive(Default)]
struct Kept {
    /// When it was last looked at, and what it read then.
    at: i64,
    print: u64,
    /// The hard limit a forced re-plan was last made for, with the world it was made in: not again for the same.
    forced_for: Option<(String, u64)>,
    /// The forecast run its last full search was on.
    searched_run: Option<String>,
    /// Proposals rejected since the world last changed, by label: not put again until it does.
    rejected: HashSet<String>,
    rejected_print: u64,
    /// How long its history was when last looked at: a rejection after it is taken in.
    history: usize,
}

/// Runs for as long as the node does.
pub async fn run(node: Arc<Node>) {
    let mut kept: HashMap<String, Kept> = HashMap::new();
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(EVERY_S)).await;
        pass(&node, &mut kept).await;
    }
}

/// The zones, hazards, threats and weather and terrain sources held, as one number.
fn world_print(st: &State) -> u64 {
    let mut sum = 0u64;
    for (_, raw) in st.store.all_published() {
        let relevant = raw.geo_details.is_some()
            || raw.feature.as_ref().is_some_and(|f| f.hazard.is_some())
            || raw.target_priority.as_ref().is_some_and(|t| t.threat_range_m > 0.0)
            || raw.source.as_ref().is_some_and(|s| s.weather.is_some() || s.terrain.is_some());
        let Some(e) = relevant.then(|| st.store.get(&raw.entity_id)).flatten() else { continue };
        let mut h = std::collections::hash_map::DefaultHasher::new();
        h.write(&prost::Message::encode_to_vec(&e));
        sum = sum.wrapping_add(h.finish());
    }
    sum
}

/// Every live order with a route of this node's assets.
fn asks(node: &Node, st: &State) -> Vec<Ask> {
    let cut_off = !operators_heard(st);
    st.store
        .all_published()
        .filter(|(owner, _)| crate::node::node_of(owner) == node.node_id)
        .filter_map(|(_, e)| st.store.get(&e.entity_id))
        .filter_map(|e| {
            let task = st.tasks.live_for(&e.entity_id)?.clone();
            if task.spec.as_ref().and_then(crate::jobs::of_spec).is_some() {
                return None;
            }
            let route = task.route.clone()?;
            let points = waypoints(&route.points);
            if points.len() < 2 || route.cost.is_none() {
                return None;
            }
            let fit = crate::fits::of(&st.store, &e.entity_id);
            let model = crate::fits::model_for(&st.vehicles, fit.as_ref(), &e)?;
            let pos = e.location.as_ref()?.position.as_ref()?;
            let share = e.power_state.as_ref().map_or(1.0, |p| p.percent_remaining / 100.0);
            let stores = if model.store.is_some() { crate::perf::stores(&e) } else { 0 };
            let rest = ahead_of(&points, Ll::new(pos.lat_deg, pos.lon_deg), crate::heights::msl(pos));
            if rest.len() < 2 || distance_m(rest[0].at, rest[rest.len() - 1].at) < 500.0 {
                return None;
            }
            Some(Ask { settings: settings_of(&route, &task), start: model.at_share(share, stores), model, task, route, rest, cut_off })
        })
        .collect()
}

async fn pass(node: &Arc<Node>, kept: &mut HashMap<String, Kept>) {
    let now = Node::now_ms();
    let (work, print) = {
        let st = node.state.lock().await;
        (asks(node, &st), world_print(&st))
    };
    let live: HashSet<String> = work.iter().map(|a| a.task.task_id.clone()).collect();
    kept.retain(|id, _| live.contains(id));
    for a in work {
        let k = kept.entry(a.task.task_id.clone()).or_default();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        print.hash(&mut h);
        a.route.planned_at.map(|t| t.seconds).hash(&mut h);
        a.task.proposal.as_ref().map(|p| p.id.clone()).hash(&mut h);
        let fp = h.finish();
        let every_s = num(&a.settings, "check_every").unwrap_or(60.0).max(10.0);
        if k.print == fp && (now - k.at) as f64 <= every_s * 1000.0 {
            continue;
        }
        k.at = now;
        k.print = fp;
        if k.rejected_print != print {
            k.rejected.clear();
            k.rejected_print = print;
        }
        if a.task.history.len() != k.history {
            k.history = a.task.history.len();
            k.rejected.extend(rejected_label(&a.task));
        }
        if let Err(why) = look(node, &a, k, print, now).await {
            tracing::warn!(order = %a.task.task_id, why, "re-plan check failed");
        }
    }
}

/// The candidates and the current route, worked out from what this node holds.
struct Looked {
    run: String,
    current: replan::Current,
    /// The best, its points, and the percent of a full load left at B.
    best: Option<(Proposal, Vec<RoutePoint>, f64)>,
    /// The order's proposal as it stands now: None where it meets a hard limit or no longer beats the route.
    existing: Option<Option<Proposal>>,
}

/// The re-plan of the order from where the asset is, as a new order would be planned.
async fn plan_again(node: &Node, task: &Task) -> Option<Result<Route, String>> {
    let c = CreateTask { assignee_id: task.assignee_id.clone(), spec: task.spec.clone(), plan: task.plan.clone(), ..Default::default() };
    crate::plans::plan_order(node, &c).await
}

/// The flight controller tripped a monitor and is holding off the route until told otherwise (step 7.2): the live
/// order planned again from where the asset is, as a new order would be, and flown. The new route uploaded ends the
/// flight controller's recovery. `said` is what the flight controller did, for the order's note and history.
pub async fn after_trip(node: &Node, asset: &str, said: &str) -> Result<(), String> {
    let task = {
        let st = node.state.lock().await;
        st.tasks.live_for(asset).filter(|t| t.route.is_some()).cloned()
    };
    let Some(task) = task else { return Ok(()) };
    // From where the recovery leaves it: once it has climbed, turned away or stopped, not mid-manoeuvre (still in
    // the fence's buffer, say).
    for _ in 0..60 {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        let settled = {
            let st = node.state.lock().await;
            st.store.get(asset).and_then(|e| e.location).is_some_and(|l| l.speed_mps < 1.0)
        };
        if settled {
            break;
        }
    }
    let new = plan_again(node, &task).await;
    let note = match &new {
        Some(Ok(_)) => format!("{said} · re-planned from where it is"),
        Some(Err(why)) => format!("{said} · no route from where it is: {why}"),
        None => format!("{said} · not re-planned"),
    };
    tracing::info!(order = %task.task_id, "{note}");
    node.route_change(&task.task_id, move |t| {
        t.note = note.clone();
        if let Some(Ok(mut r)) = new {
            r.note = note.clone();
            t.route = Some(r);
            t.proposal = None;
        }
        Ok(note)
    })
    .await
}

async fn look(node: &Arc<Node>, a: &Ask, k: &mut Kept, print: u64, now: i64) -> Result<(), String> {
    // A full search on a new forecast run, judged as one more candidate.
    let models_line = {
        let disc = disc_of(&a.rest, 0.0);
        let models = held_models(node, disc, now, now + 3_600_000).await;
        crate::checks::forecast_line(&models[..models.len().min(1)])
    };
    let searched = k.searched_run.get_or_insert_with(|| a.route.forecast_run.clone());
    let search = if !models_line.is_empty() && *searched != models_line {
        *searched = models_line.clone();
        match plan_again(node, &a.task).await {
            Some(Ok(r)) if r.cost.is_some() => Some(r),
            _ => None,
        }
    } else {
        None
    };
    let looked = walk(node, a, now, search.as_ref()).await?;
    let task_id = a.task.task_id.clone();
    let line = |p: &Proposal| p.saving.line();

    // A forced re-plan: what is left meets a hard limit.
    if let Some(f) = &looked.current.breach {
        let key = (f.id.clone(), print);
        if k.forced_for.as_ref() == Some(&key) {
            return Ok(());
        }
        k.forced_for = Some(key);
        let changed = changed(f);
        let action = replan::action(&a.settings, Cause::HardBreach, a.cut_off);
        let was_s = looked.current.flight.time_s;
        let new = plan_again(node, &a.task).await;
        let said = match &new {
            Some(Ok(r)) => {
                let delta = r.cost.as_ref().map_or(0.0, |c| c.time_s) - was_s;
                match action {
                    Action::Adopt => format!("{changed} · re-planned round it, {}", signed_min(delta)),
                    Action::Propose => format!("{changed} · a route round it proposed, {}", signed_min(delta)),
                }
            }
            Some(Err(why)) => format!("{changed} · no route round it: {why}"),
            None => format!("{changed} · not re-planned"),
        };
        tracing::info!(order = %task_id, cut_off = a.cut_off, "{said}");
        let made = now;
        let run = looked.run.clone();
        let cut_off = a.cut_off;
        return node
            .route_change(&task_id, move |t| {
                t.note = said.clone();
                if let Some(Ok(mut r)) = new {
                    match action {
                        Action::Adopt => {
                            r.note = said.clone();
                            t.route = Some(r);
                            t.proposal = None;
                        }
                        Action::Propose => {
                            let saving = format!("Round {}", changed.split(" active").next().unwrap_or(&changed));
                            t.proposal = Some(RouteProposal {
                                id: format!("{}-{made}", t.task_id),
                                kind: Kind::Search.id().into(),
                                label: "Re-planned".into(),
                                saving,
                                route: Some(r),
                                made_at: Some(crate::tasks::timestamp(made)),
                                forecast_run: run,
                                cut_off,
                            });
                        }
                    }
                }
                Ok(said)
            })
            .await;
    }
    k.forced_for = None;

    // The order's proposal: withdrawn on a newer run, or once it meets a hard limit or no longer beats the route.
    if let Some(p) = &a.task.proposal {
        let newer = !looked.run.is_empty() && !p.forecast_run.is_empty() && p.forecast_run != looked.run;
        let gone = matches!(looked.existing, Some(None));
        if newer || gone {
            let why = if newer { format!("Proposal withdrawn: {} is newer", looked.run) } else { "Proposal withdrawn: no longer better".to_string() };
            let id = p.id.clone();
            return node
                .route_change(&task_id, move |t| {
                    if t.proposal.as_ref().map(|p| &p.id) != Some(&id) {
                        return Ok(String::new());
                    }
                    t.proposal = None;
                    Ok(why)
                })
                .await;
        }
    }

    let Some((best, points, reserve_at_b)) = looked.best else { return Ok(()) };
    if k.rejected.contains(&best.label) {
        return Ok(());
    }
    if let Some(Some(held)) = &looked.existing
        && best.cost >= held.cost * BETTER
    {
        return Ok(());
    }
    let mut action = replan::action(&a.settings, Cause::BetterRoute, a.cut_off);
    // Cut off, flown at once only within the order's time.
    let arrives = points.last().and_then(|p| p.at.as_ref()).map_or(0, |p| p.time_ms);
    if a.cut_off
        && action == Action::Adopt
        && a.task.complete_before.as_ref().is_some_and(|end| arrives > crate::tasks::ms(end))
    {
        action = Action::Propose;
    }
    let route = Route {
        points,
        cost: Some(RouteCost { total: best.cost, time_s: best.flight.time_s, fuel_used: best.flight.fuel_used, exposed_s: best.flight.exposed_s, reserve_at_b, ..Default::default() }),
        planned_at: Some(crate::tasks::timestamp(now)),
        forecast_run: looked.run.clone(),
        note: best.label.clone(),
        options: Vec::new(),
        ..a.route.clone()
    };
    let saving = line(&best);
    tracing::info!(order = %task_id, kind = best.kind.id(), label = %best.label, cut_off = a.cut_off, "better route: {saving}");
    let (kind, label, run, cut_off) = (best.kind, best.label.clone(), looked.run.clone(), a.cut_off);
    node.route_change(&task_id, move |t| {
        match action {
            Action::Adopt => {
                let said = format!("{label}: {saving} · re-planned");
                t.note = said.clone();
                t.route = Some(Route { note: said.clone(), ..route });
                t.proposal = None;
                Ok(said)
            }
            Action::Propose => {
                let said = format!("Proposed {label}: {saving}");
                t.proposal = Some(RouteProposal {
                    id: format!("{}-{now}", t.task_id),
                    kind: kind.id().into(),
                    label,
                    saving,
                    route: Some(route),
                    made_at: Some(crate::tasks::timestamp(now)),
                    forecast_run: run,
                    cut_off,
                });
                Ok(said)
            }
        }
    })
    .await
}

/// What changed, from the hard limit met: "R-12 active from 14:00Z" for a zone, else what the check says.
fn changed(f: &check::Finding) -> String {
    if f.id.starts_with("zone-") {
        let name = f.what.trim_start_matches("Enters ").trim_start_matches("Inside ");
        return match f.detail.split(" · ").find(|p| p.starts_with("active ")) {
            Some(w) => format!("{name} {w}"),
            None => format!("{name} in the way"),
        };
    }
    f.what.clone()
}

/// "+3 min", "−2 min", "same time".
fn signed_min(s: f64) -> String {
    let m = (s / 60.0).round();
    match m {
        m if m >= 1.0 => format!("+{m:.0} min"),
        m if m <= -1.0 => format!("−{:.0} min", -m),
        _ => "same time".into(),
    }
}

/// The disk round a route, `extra` metres wider.
fn disc_of(route: &[Waypoint], extra: f64) -> Disc {
    let n = route.len().max(1) as f64;
    let lat = route.iter().map(|w| w.at.lat).sum::<f64>() / n;
    let lon = route.iter().map(|w| w.at.lon).sum::<f64>() / n;
    let centre = Ll::new(lat, lon);
    let r = route.iter().map(|w| distance_m(centre, w.at)).fold(0.0, f64::max);
    Disc { lat, lon, r_m: r + extra + MARGIN_M }
}

/// The limits a route is held to: the vehicle's, tightened by the order's.
fn limits(m: &Model, settings: &Effective, params: &Params) -> Limits {
    let given = |key: &str| num(settings, key).unwrap_or(0.0);
    Limits {
        wind: Limit::of(m.limits.wind_mps, m.trusted("limits.wind_mps"), &[given("wind_limit")]),
        gust: Limit::of(m.limits.gust_mps, m.trusted("limits.gust_mps"), &[given("gust_limit")]),
        ceiling: Limit::of(m.limits.ceiling_m, m.trusted(m.ceiling_key()), &[given("ceiling")]),
        icing: Limit { value: params.icing_tolerance as f64, hard: m.trusted("limits.icing") },
        turbulence: Limit { value: params.turbulence_tolerance as f64, hard: m.trusted("limits.turbulence") },
    }
}

/// Points for a candidate's route, each placed in time with what is left, as flown.
fn timed(w: &Walk, route: &[Waypoint], t0: i64, label: &str) -> Vec<RoutePoint> {
    let full = w.model.left(&w.model.full(w.start.stores));
    let left0 = if w.model.endless { full } else { w.model.left(&w.start) };
    route
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let f = if i == 0 { check::Flight::default() } else { check::flight(w, &route[..=i], t0) };
            RoutePoint {
                at: Some(Point4 { lat_deg: p.at.lat, lon_deg: p.at.lon, alt_m: p.alt_m, time_ms: t0 + (f.time_s * 1000.0).round() as i64 }),
                airspeed_mps: p.airspeed_mps,
                fuel_left: (left0 - f.fuel_used).max(0.0),
                why: match i {
                    0 => "Where it is".into(),
                    1 => label.into(),
                    _ if i == route.len() - 1 => "B".into(),
                    _ => String::new(),
                },
                ..Default::default()
            }
        })
        .collect()
}

/// Walks what is left of the order, its candidates, its proposal and a full search's route.
async fn walk(node: &Node, a: &Ask, now: i64, search: Option<&Route>) -> Result<Looked, String> {
    let extra = replan::OFFSETS_M.iter().fold(0.0, |m: f64, o| m.max(*o));
    let disc = disc_of(&a.rest, extra);
    let length: f64 = a.rest.windows(2).map(|p| distance_m(p[0].at, p[1].at)).sum();
    let slowest = a.rest.iter().map(|w| w.airspeed_mps).filter(|v| *v > 0.0).fold(f64::INFINITY, f64::min);
    let span_ms = if slowest.is_finite() { (length / (slowest * 0.5) * 1000.0) as i64 } else { 3_600_000 };
    let window = Window { from_ms: now, to_ms: now + span_ms.clamp(600_000, 24 * 3_600_000) };
    let (ground, generation) = held_ground(node, disc).await;
    let models = held_models(node, disc, window.from_ms, window.to_ms).await;
    let entities = node.state.lock().await.store.snapshot();
    let (zones, mut hazards, threats) = crate::inputs::all(&entities, now);
    let weather_on = table::weather_on(&a.settings);
    if !weather_on {
        hazards.clear();
    }
    let run = crate::checks::forecast_line(&models[..models.len().min(1)]);
    let mut model = a.model.clone();
    let fuel_on = table::fuel_on(&a.settings);
    model.endless = !fuel_on;
    let rest = a.rest.clone();
    let settings = a.settings.clone();
    let start = a.start;
    let proposal: Option<Vec<Waypoint>> =
        a.task.proposal.as_ref().and_then(|p| p.route.as_ref()).map(|r| ahead_of(&waypoints(&r.points), rest[0].at, rest[0].alt_m));
    let searched: Option<Vec<Waypoint>> = search.map(|r| waypoints(&r.points));
    tokio::task::spawn_blocking(move || {
        let ground: SharedGround = Arc::new(ground);
        let vehicle = Vehicle { ceiling_m: model.limits.ceiling_m, wind_limit_mps: model.limits.wind_mps, gust_limit_mps: model.limits.gust_mps, rcs_m2: model.nav.rcs_m2 };
        let params = Params::from_settings(&settings, &vehicle);
        let frame = Frame::new(rest[0].at, rest[rest.len() - 1].at);
        let reach = |r: &[Waypoint]| r.iter().map(|w| frame.to_sd(w.at).d.abs()).fold(0.0, f64::max);
        let off = reach(&rest).max(proposal.as_deref().map_or(0.0, reach)).max(searched.as_deref().map_or(0.0, reach)) + extra;
        let width = 2.0 * (off + params.terrain_radius) + 4_000.0;
        let lims = limits(&model, &settings, &params);
        let inputs = Inputs {
            zones: &zones,
            hazards: &hazards,
            threats: &threats,
            ground: Some(&*ground as &dyn c2_route::compile::Ground),
            weather: None,
            masking: Some(Masking { masks: crate::checks::masks(), ground: &ground, generation }),
        };
        let c = Constraints::compile(frame, width, params, window, inputs);
        let forecasts: Vec<Forecast> = models
            .iter()
            .filter(|_| weather_on)
            .map(|h| {
                let age_h = (now - h.run_ms()) as f64 / 3_600_000.0;
                Forecast { name: h.model().to_string(), wx: h, age_h, stale: age_h > crate::checks::STALE_AFTER_H }
            })
            .collect();
        let winds: &dyn Winds = models.first().map_or(&Calm as &dyn Winds, |h| h as &dyn Winds);
        let w = Walk {
            constraints: &c,
            model: &model,
            start,
            winds,
            forecasts: &forecasts,
            model_risk: num(&settings, "model_risk").unwrap_or(1.0),
            reserve_at_b: if fuel_on { num(&settings, "reserve_at_b").unwrap_or(15.0) / 100.0 } else { 0.0 },
            limits: lims,
            fuel_trusted: model.all_trusted(),
        };
        let (current, found) = replan::check(&w, &rest, now, now, &settings);
        let weights = replan::Weights::of(&settings);
        let thresholds = replan::Thresholds::of(&settings);
        let from_search = searched.and_then(|route| {
            replan::judge(&w, &current.flight, replan::Candidate { kind: Kind::Search, label: "Searched again".into(), route }, now, now, &weights)
        });
        let best = replan::best(found.into_iter().chain(from_search), &thresholds)
            .map(|p| {
                let points = timed(&w, &p.route, now, &p.label);
                let full = w.model.left(&w.model.full(w.start.stores));
                let reserve = if full > 0.0 { points.last().map_or(0.0, |q| q.fuel_left) / full * 100.0 } else { 0.0 };
                (p, points, reserve)
            });
        let existing = proposal.map(|route| {
            replan::judge(&w, &current.flight, replan::Candidate { kind: Kind::Direct, label: String::new(), route }, now, now, &weights)
        });
        Looked { run, current, best, existing }
    })
    .await
    .map_err(|e| e.to_string())
}

/// An operator's Use or Reject on the order's proposal (`DecideRoute`), applied by the node that holds the order:
/// what it did, for the order's history.
pub fn decide(t: &mut Task, d: &DecideRoute) -> Result<String, String> {
    let p = t.proposal.take().filter(|p| p.id == d.proposal_id).ok_or("That proposal is no longer on the order")?;
    if !d.r#use {
        return Ok(format!("Proposal rejected: {} · {}", p.label, p.saving));
    }
    let mut route = p.route.ok_or("The proposal has no route")?;
    let said = format!("Proposal used: {} · {}", p.label, p.saving);
    // Its ways out from B are the route's own: B hasn't moved.
    if route.stored.is_empty()
        && let Some(old) = &t.route
    {
        route.stored = old.stored.clone();
    }
    route.note = said.clone();
    t.route = Some(route);
    t.note = said.clone();
    Ok(said)
}

/// The proposal an order's history ends by rejecting: not put again until the world changes.
fn rejected_label(t: &Task) -> Option<String> {
    let e = t.history.last().filter(|e| e.kind() == crate::pb::TaskLogKind::Route)?;
    let rest = e.detail.strip_prefix("Proposal rejected: ")?;
    Some(rest.split(" · ").next().unwrap_or(rest).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::{TaskLogEntry, TaskLogKind};

    fn proposal(id: &str) -> RouteProposal {
        RouteProposal {
            id: id.into(),
            kind: "direct".into(),
            label: "Direct to B".into(),
            saving: "2 min faster".into(),
            route: Some(Route { note: "Direct to B".into(), ..Default::default() }),
            ..Default::default()
        }
    }

    #[test]
    fn use_flies_the_proposal_and_keeps_the_ways_out() {
        let stored = vec![crate::pb::StoredRoute { kind: "back".into(), ..Default::default() }];
        let mut t = Task { route: Some(Route { stored: stored.clone(), ..Default::default() }), proposal: Some(proposal("p1")), ..Default::default() };
        let said = decide(&mut t, &DecideRoute { task_id: String::new(), proposal_id: "p1".into(), r#use: true }).expect("used");
        assert_eq!(said, "Proposal used: Direct to B · 2 min faster");
        assert!(t.proposal.is_none());
        assert_eq!(t.route.as_ref().map(|r| r.stored.clone()), Some(stored));
    }

    #[test]
    fn reject_drops_it_and_another_id_is_refused() {
        let mut t = Task { proposal: Some(proposal("p1")), ..Default::default() };
        assert!(decide(&mut t.clone(), &DecideRoute { proposal_id: "p0".into(), ..Default::default() }).is_err());
        let said = decide(&mut t, &DecideRoute { proposal_id: "p1".into(), r#use: false, ..Default::default() }).expect("rejected");
        assert!(t.proposal.is_none() && t.route.is_none());
        t.history.push(TaskLogEntry { kind: TaskLogKind::Route as i32, detail: said, ..Default::default() });
        assert_eq!(rejected_label(&t).as_deref(), Some("Direct to B"));
    }

    #[test]
    fn what_changed_is_said_from_the_limit_met() {
        let f = |id: &str, what: &str, detail: &str| check::Finding {
            id: id.into(),
            hard: true,
            what: what.into(),
            detail: detail.into(),
            at: Ll::new(0.0, 0.0),
            alt_m: 0.0,
            t_ms: 0,
            along_m: 0.0,
        };
        assert_eq!(changed(&f("zone-z1", "Enters R-12", "in 4 min · 12 km ahead · active from 14:00Z")), "R-12 active from 14:00Z");
        assert_eq!(changed(&f("zone-z1", "Enters R-12", "in 4 min · 12 km ahead")), "R-12 in the way");
        assert_eq!(changed(&f("terrain", "Below the terrain floor", "")), "Below the terrain floor");
        assert_eq!(signed_min(185.0), "+3 min");
        assert_eq!(signed_min(-130.0), "−2 min");
        assert_eq!(signed_min(20.0), "same time");
    }
}
