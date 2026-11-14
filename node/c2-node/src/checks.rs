//! The 4D route check on the asset's node (ROUTE_PLANNING_PLAN step 3.4). Each of this node's assets has its live
//! order and every order queued for later walked ahead (`c2_route::check`) from what the node holds: the forecast
//! models, the briefing, zones, threats and terrain. What it finds is published as the asset's `check-<id>` entity,
//! which every node turns into the asset's problem lines; and a new order whose route meets a hard limit is refused
//! here with the first.
//!
//! It runs on any change to what it reads (a zone, a hazard, a threat, a forecast run, the order) and otherwise every
//! `check_every` seconds of the order's settings.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, OnceLock};

use c2_route::check::{self, Forecast, Limit, Limits, Walk, Waypoint};
use c2_route::compile::{Constraints, Inputs, Masking, Params, Vehicle, Window};
use c2_route::geo::{distance_m, Frame, LatLon as Ll};
use c2_route::mask::{Masks, SharedGround};
use c2_route::perf::{self, Model};
use c2_route::reach::{Calm, Winds};
use c2_route::settings::{self as table, Effective, Value};

use crate::node::{Node, State};
use crate::onboard::{held_ground, held_models, Disc, HeldWeather};
use crate::pb::client_message::Body as Request;
use crate::pb::{
    Aliases, ClientRole, CreateTask, Entity, OrderCheck, Ontology, Point4, PublishEntity, Route, RouteCheck,
    RouteFinding, Task, TaskStatus, Template,
};

/// How often the loop looks for work, seconds.
pub const EVERY_S: u64 = 5;
/// A forecast run older than this is past its validity: what it says cautions only. Runs come every 6 hours and are
/// fetched within a few more; twice that is a run missed.
pub const STALE_AFTER_H: f64 = 12.0;
/// Held data is looked for this far round the route, metres: the terrain clearance's radius and a threat's rays.
const MARGIN_M: f64 = 20_000.0;

pub fn entity_id(asset_id: &str) -> String {
    format!("check-{asset_id}")
}

fn owner(node: &Node) -> String {
    format!("{}/checks", node.node_id)
}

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

/// One order to walk.
#[derive(Clone)]
struct Order {
    task_id: String,
    live: bool,
    route: Vec<Waypoint>,
    /// When it is flown from its first point.
    t0: i64,
    settings: Effective,
}

/// One asset's work, gathered under the lock.
#[derive(Clone)]
struct Ask {
    asset_id: String,
    model: Model,
    start: perf::State,
    /// The day's limits an operator set on it (`TaskCatalog.weather_limits`), 0 for none.
    day_wind: f64,
    day_gust: f64,
    orders: Vec<Order>,
}

fn waypoints(points: &[crate::pb::RoutePoint]) -> Vec<Waypoint> {
    points
        .iter()
        .filter_map(|p| {
            let a = p.at.as_ref()?;
            Some(Waypoint { at: Ll::new(a.lat_deg, a.lon_deg), alt_m: a.alt_m, airspeed_mps: p.airspeed_mps })
        })
        .collect()
}

/// How near a route's point the asset is to be at it, metres.
const ON_THE_SPOT_M: f64 = 100.0;

/// What is left of a route from where the asset is: here, at its own height, then every point after the leg it is
/// nearest.
fn ahead_of(route: &[Waypoint], here: Ll, alt: f64) -> Vec<Waypoint> {
    if route.len() < 2 {
        return route.to_vec();
    }
    // The leg it is nearest: across it where it is alongside, else to its nearer end. Ties go to the later leg, so at
    // a turn it is on the leg after.
    let off = |k: usize| {
        let f = Frame::new(route[k - 1].at, route[k].at);
        let p = f.to_sd(here);
        if (0.0..=f.length).contains(&p.s) { p.d.abs() } else { distance_m(here, route[k - 1].at).min(distance_m(here, route[k].at)) }
    };
    let next = (1..route.len()).fold(1, |best, k| if off(k) <= off(best) + 1.0 { k } else { best });
    let mut out = vec![Waypoint { at: here, alt_m: alt, airspeed_mps: route[next].airspeed_mps }];
    // The route's height alongside it.
    let (a, b) = (route[next - 1], route[next]);
    let f = Frame::new(a.at, b.at);
    let along = if f.length > 1.0 { (f.to_sd(here).s / f.length).clamp(0.0, 1.0) } else { 1.0 };
    let route_alt = a.alt_m + (b.alt_m - a.alt_m) * along;
    if alt < route_alt - 1.0 {
        // Under the route: it climbs back to it where it is, on the spot, as the planner plans a climb from under the
        // floor at A. Stretched over the legs ahead instead, the climb would cut under the floor the route clears.
        out.push(Waypoint { at: here, alt_m: route_alt, airspeed_mps: b.airspeed_mps });
    } else if next >= 2 && distance_m(here, a.at) < ON_THE_SPOT_M {
        // Where it is the leg's own start (a change on the spot, as the planner flies one at A), that point is kept:
        // the change is flown there, not stretched over the leg after.
        out.push(a);
    }
    out.extend_from_slice(&route[next..]);
    out
}

/// What this node checks for one of its assets: its live order (from where it is now) and each queued one (from its
/// start), those with a route.
fn ask(st: &State, e: &Entity, now: i64, extra: Option<(&CreateTask, &Route)>) -> Option<Ask> {
    let fit = crate::fits::of(&st.store, &e.entity_id);
    let model = crate::fits::model_for(&st.vehicles, fit.as_ref(), e)?;
    let pos = e.location.as_ref()?.position.as_ref()?;
    let share = e.power_state.as_ref().map_or(1.0, |p| p.percent_remaining / 100.0);
    let stores = if model.store.is_some() { crate::perf::stores(e) } else { 0 };
    let lim = e.task_catalog.as_ref().and_then(|c| c.weather_limits).unwrap_or_default();
    let here = Ll::new(pos.lat_deg, pos.lon_deg);
    let mut orders = Vec::new();
    let mut add = |task_id: &str, live: bool, route: &Route, settings: Effective, start_ms: Option<i64>| {
        let points = waypoints(&route.points);
        if points.len() < 2 {
            return;
        }
        let (route, t0) = match live {
            true => (ahead_of(&points, here, crate::heights::msl(pos)), now),
            false => (points, start_ms.unwrap_or(now).max(now)),
        };
        orders.push(Order { task_id: task_id.to_string(), live, route, t0, settings });
    };
    match extra {
        // A new order: only it, as it would be flown.
        Some((c, route)) => {
            let start = c.start_time.as_ref().map(crate::tasks::ms).filter(|&s| s > now);
            let task = Task { plan: c.plan.clone(), ..Default::default() };
            add("", start.is_none(), route, settings_of(route, &task), start);
        }
        None => {
            if let Some(t) = st.tasks.live_for(&e.entity_id)
                && let Some(r) = &t.route
            {
                add(&t.task_id, true, r, settings_of(r, t), None);
            }
            for t in st.tasks.all().iter().filter(|t| t.assignee_id == e.entity_id && t.status() == TaskStatus::Scheduled) {
                if let Some(r) = &t.route {
                    add(&t.task_id, false, r, settings_of(r, t), t.start_time.as_ref().map(crate::tasks::ms));
                }
            }
        }
    }
    Some(Ask {
        asset_id: e.entity_id.clone(),
        start: model.at_share(share, stores),
        model,
        day_wind: lim.wind_mps,
        day_gust: lim.gust_mps,
        orders,
    })
}

/// The disk the held data for a route is read over: round its points, with the margin.
fn disc_of(route: &[Waypoint]) -> Disc {
    let n = route.len().max(1) as f64;
    let lat = route.iter().map(|w| w.at.lat).sum::<f64>() / n;
    let lon = route.iter().map(|w| w.at.lon).sum::<f64>() / n;
    let centre = Ll::new(lat, lon);
    let r = route.iter().map(|w| distance_m(centre, w.at)).fold(0.0, f64::max);
    Disc { lat, lon, r_m: r + MARGIN_M }
}

/// The planner's viewsheds for the check: rays as the planner spaces them.
pub(crate) fn masks() -> &'static Masks {
    static M: OnceLock<Masks> = OnceLock::new();
    M.get_or_init(Masks::default)
}

/// The forecast in a line: "GFS 06Z · ECMWF 00Z".
pub(crate) fn forecast_line(models: &[HeldWeather]) -> String {
    models
        .iter()
        .map(|m| {
            let h = m.run_ms().div_euclid(3_600_000).rem_euclid(24);
            format!("{} {h:02}Z", m.model())
        })
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The limits a route is held to: the tighter of the vehicle's figure and those an operator gave.
fn limits(a: &Ask, settings: &Effective, params: &Params) -> Limits {
    let m = &a.model;
    let given = |key: &str| num(settings, key).unwrap_or(0.0);
    Limits {
        wind: Limit::of(m.limits.wind_mps, m.trusted("limits.wind_mps"), &[a.day_wind, given("wind_limit")]),
        gust: Limit::of(m.limits.gust_mps, m.trusted("limits.gust_mps"), &[a.day_gust, given("gust_limit")]),
        ceiling: Limit::of(m.limits.ceiling_m, m.trusted(m.ceiling_key()), &[given("ceiling")]),
        icing: Limit { value: params.icing_tolerance as f64, hard: m.trusted("limits.icing") },
        turbulence: Limit { value: params.turbulence_tolerance as f64, hard: m.trusted("limits.turbulence") },
    }
}

/// What an order's walk came to.
struct Walked {
    findings: Vec<check::Finding>,
    forecast: String,
    note: String,
}

/// Walks one order from what this node holds.
async fn walk_order(node: &Node, a: &Ask, o: &Order, now: i64) -> Result<Walked, String> {
    let disc = disc_of(&o.route);
    // Long enough for the slowest it might fly it, and a margin.
    let length: f64 = o.route.windows(2).map(|p| distance_m(p[0].at, p[1].at)).sum();
    let slowest = o.route.iter().map(|w| w.airspeed_mps).filter(|v| *v > 0.0).fold(f64::INFINITY, f64::min);
    let span_ms = if slowest.is_finite() { (length / (slowest * 0.5) * 1000.0) as i64 } else { 3_600_000 };
    let window = Window { from_ms: o.t0, to_ms: o.t0 + span_ms.clamp(600_000, 24 * 3_600_000) };
    let (ground, generation) = held_ground(node, disc).await;
    let models = held_models(node, disc, window.from_ms, window.to_ms).await;
    let entities = node.state.lock().await.store.snapshot();
    let (zones, mut hazards, threats) = crate::inputs::all(&entities, now);
    let weather_on = c2_route::settings::weather_on(&o.settings);
    if !weather_on {
        hazards.clear();
    }
    let forecast = forecast_line(&models);
    let mut a = a.clone();
    let o = o.clone();
    // Fuel limits off: it never runs down, and keeps no reserve.
    let fuel_on = c2_route::settings::fuel_on(&o.settings);
    a.model.endless = !fuel_on;
    tokio::task::spawn_blocking(move || {
        let ground: SharedGround = Arc::new(ground);
        let vehicle = Vehicle { ceiling_m: a.model.limits.ceiling_m, wind_limit_mps: a.model.limits.wind_mps, gust_limit_mps: a.model.limits.gust_mps, rcs_m2: a.model.nav.rcs_m2 };
        let params = Params::from_settings(&o.settings, &vehicle);
        let first = o.route[0].at;
        let last = o.route.last().expect("two points").at;
        let frame = Frame::new(first, last);
        // Every point, and the clearance's radius either side: the straight corridor, or along a route far off the
        // line (the track pass's, `search::track`) a tube round it.
        let along: Vec<_> = o.route.iter().map(|w| frame.to_sd(w.at)).collect();
        let tube = c2_route::tube::Tube::holding(&along, frame.length, params.terrain_radius + 2_000.0);
        let lims = limits(&a, &o.settings, &params);
        let inputs = Inputs {
            zones: &zones,
            hazards: &hazards,
            threats: &threats,
            ground: Some(&*ground as &dyn c2_route::compile::Ground),
            weather: None,
            masking: Some(Masking { masks: masks(), ground: &ground, generation }),
        };
        let c = Constraints::compile_tube(frame, tube, params, window, inputs);
        let held = models;
        // With the weather's constraints off, the forecasts only time the walk through their wind.
        let forecasts: Vec<Forecast> = held
            .iter()
            .filter(|_| weather_on)
            .map(|h| {
                let age_h = (now - h.run_ms()) as f64 / 3_600_000.0;
                Forecast { name: h.model().to_string(), wx: h, age_h, stale: age_h > STALE_AFTER_H }
            })
            .collect();
        let winds: &dyn Winds = held.first().map_or(&Calm as &dyn Winds, |h| h as &dyn Winds);
        let w = Walk {
            constraints: &c,
            model: &a.model,
            start: a.start,
            winds,
            forecasts: &forecasts,
            model_risk: num(&o.settings, "model_risk").unwrap_or(1.0),
            reserve_at_b: if fuel_on { num(&o.settings, "reserve_at_b").unwrap_or(15.0) / 100.0 } else { 0.0 },
            limits: lims,
            fuel_trusted: a.model.all_trusted(),
        };
        let findings = check::walk(&w, &o.route, o.t0, now);
        let note = if held.is_empty() { "No weather yet".to_string() } else { String::new() };
        Walked { findings, forecast, note }
    })
    .await
    .map_err(|e| e.to_string())
}

fn finding_pb(f: &check::Finding) -> RouteFinding {
    RouteFinding {
        id: f.id.clone(),
        hard: f.hard,
        what: f.what.clone(),
        detail: f.detail.clone(),
        at: Some(Point4 { lat_deg: f.at.lat, lon_deg: f.at.lon, alt_m: f.alt_m, time_ms: f.t_ms }),
        along_m: f.along_m,
    }
}

/// Why a new order can't be given, if its route meets a hard limit: the first, in a line. Only for an asset this node
/// is home to, and only once its route is known; anything that stops the check (no model, no position) refuses
/// nothing.
pub async fn refusal(node: &Node, c: &CreateTask) -> Option<String> {
    if c.spec.as_ref().and_then(crate::jobs::of_spec).is_some() {
        return None;
    }
    let now = Node::now_ms();
    let a = {
        let st = node.state.lock().await;
        let e = st.store.get(&c.assignee_id)?;
        if !home_here(node, &st, &c.assignee_id) {
            return None;
        }
        let plan = crate::route::normalise(c.plan.clone());
        let route = c.route.clone().or_else(|| st.route_for(c, &plan))?;
        ask(&st, &e, now, Some((c, &route)))?
    };
    let o = a.orders.first()?;
    let w = walk_order(node, &a, o, now).await.ok()?;
    let f = w.findings.into_iter().find(|f| f.hard)?;
    Some(format!("{} · {}", f.what, f.detail))
}

/// Whether this node is the asset's home: it publishes it.
pub(crate) fn home_here(node: &Node, st: &State, asset_id: &str) -> bool {
    st.store
        .all_published()
        .any(|(owner, e)| e.entity_id == asset_id && crate::node::node_of(owner) == node.node_id)
}

/// What a check reads, as one number: a new one means a new check. `world` is `world_print`, the same for every asset.
fn fingerprint(st: &State, a: &Ask, world: u64) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    world.hash(&mut h);
    for o in &a.orders {
        o.task_id.hash(&mut h);
        st.tasks.get(&o.task_id).and_then(|t| t.route.as_ref()).and_then(|r| r.planned_at).map(|t| t.seconds).hash(&mut h);
    }
    h.finish()
}

/// The zones, hazards, threats and weather and terrain sources held, as one number. Worked out once a pass, from
/// those entities only: a snapshot of the whole store for every asset, under the state lock, held the node up for
/// half a second every pass, long enough for the flight controller to miss its heartbeat.
fn world_print(st: &State) -> u64 {
    let mut sum = 0u64;
    for (_, raw) in st.store.all_published() {
        let relevant = raw.geo_details.is_some()
            || raw.feature.as_ref().is_some_and(|f| f.hazard.is_some())
            || raw.target_priority.as_ref().is_some_and(|t| t.threat_range_m > 0.0)
            || raw.source.as_ref().is_some_and(|s| s.weather.is_some() || s.terrain.is_some());
        let Some(e) = relevant.then(|| st.store.get(&raw.entity_id)).flatten() else { continue };
        // All of it, as sent: a zone's new window or a hazard's new validity is a new check. Summed, so the store's
        // order doesn't matter.
        let mut h = std::collections::hash_map::DefaultHasher::new();
        h.write(&prost::Message::encode_to_vec(&e));
        sum = sum.wrapping_add(h.finish());
    }
    sum
}

/// When each asset was last checked, and what it read then.
#[derive(Default)]
struct Kept {
    by_asset: HashMap<String, (i64, u64)>,
}

/// Runs for as long as the node does.
pub async fn run(node: Arc<Node>) {
    let mut kept = Kept::default();
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(EVERY_S)).await;
        pass(&node, &mut kept).await;
    }
}

async fn pass(node: &Arc<Node>, kept: &mut Kept) {
    let now = Node::now_ms();
    let work: Vec<(Ask, u64)> = {
        let st = node.state.lock().await;
        let world = world_print(&st);
        st.store
            .all_published()
            .filter(|(owner, e)| {
                crate::node::node_of(owner) == node.node_id && e.ontology.as_ref().is_some_and(|o| o.template == Template::Asset as i32)
            })
            .filter_map(|(_, e)| st.store.get(&e.entity_id))
            .filter_map(|e| ask(&st, &e, now, None))
            .filter_map(|a| {
                let fp = fingerprint(&st, &a, world);
                let every_s = a.orders.iter().filter_map(|o| num(&o.settings, "check_every")).fold(60.0, f64::min).max(10.0);
                let published = st.store.get(&entity_id(&a.asset_id)).and_then(|e| e.route_check);
                let empty = a.orders.is_empty();
                // Nothing to check and nothing said: nothing to do.
                if empty && published.as_ref().is_none_or(|r| r.orders.is_empty()) {
                    return None;
                }
                let due = match kept.by_asset.get(&a.asset_id) {
                    Some(&(at, was)) => was != fp || (now - at) as f64 >= every_s * 1000.0,
                    None => true,
                };
                due.then_some((a, fp))
            })
            .collect()
    };
    for (a, fp) in work {
        kept.by_asset.insert(a.asset_id.clone(), (now, fp));
        let began = std::time::Instant::now();
        let mut out = RouteCheck { asset_id: a.asset_id.clone(), checked_time: Some(crate::tasks::timestamp(now)), ..Default::default() };
        for o in &a.orders {
            match walk_order(node, &a, o, now).await {
                Ok(w) => {
                    out.forecast = w.forecast;
                    out.note = w.note;
                    let mut findings: Vec<RouteFinding> = w.findings.iter().map(finding_pb).collect();
                    // Its critical data along the route, as this node holds it (MESH_DATA_PLAN.md step 1): an order
                    // given anyway says so until the data arrives, and one whose data was lost since says it.
                    let points: Vec<(f64, f64)> = o.route.iter().map(|w| (w.at.lat, w.at.lon)).collect();
                    let ready = crate::readiness::of_route(node, &points).await;
                    if !ready.ready()
                        && let Some(first) = o.route.first()
                    {
                        findings.push(RouteFinding {
                            id: "data".into(),
                            hard: false,
                            what: "Data short".into(),
                            detail: ready.short(),
                            at: Some(Point4 { lat_deg: first.at.lat, lon_deg: first.at.lon, alt_m: first.alt_m, time_ms: o.t0 }),
                            along_m: 0.0,
                        });
                    }
                    out.orders.push(OrderCheck { task_id: o.task_id.clone(), live: o.live, findings, ready: ready.lines });
                }
                Err(why) => tracing::warn!(asset = %a.asset_id, why, "route check failed"),
            }
        }
        tracing::debug!(asset = %a.asset_id, orders = out.orders.len(), ms = began.elapsed().as_millis() as u64, "route checked");
        publish(node, out).await;
    }
}

async fn publish(node: &Node, r: RouteCheck) {
    let name = {
        let st = node.state.lock().await;
        st.store.get(&r.asset_id).and_then(|e| e.aliases).map_or(r.asset_id.clone(), |a| a.name)
    };
    let entity = Entity {
        entity_id: entity_id(&r.asset_id),
        is_live: true,
        no_expiry: true,
        ontology: Some(Ontology { template: Template::RouteCheck as i32, ..Default::default() }),
        aliases: Some(Aliases { name: format!("{name} route check"), ..Default::default() }),
        route_check: Some(r),
        ..Default::default()
    };
    if let Err(why) = node
        .apply_here(ClientRole::Workload, &owner(node), Request::PublishEntity(PublishEntity { entity: Some(entity) }))
        .await
    {
        tracing::warn!(why, "the route check wasn't taken");
    }
}

/// The live order's findings as problem lines: a hard limit is a warning, a caution a caution.
pub fn problems(r: &RouteCheck) -> Vec<crate::pb::Problem> {
    r.orders
        .iter()
        .filter(|o| o.live)
        .flat_map(|o| &o.findings)
        .map(|f| crate::pb::Problem {
            id: format!("route-{}", f.id),
            level: if f.hard { crate::pb::ProblemLevel::Warning } else { crate::pb::ProblemLevel::Caution } as i32,
            what: f.what.clone(),
            detail: f.detail.clone(),
            since_ms: 0,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wp(lat: f64, lon: f64) -> Waypoint {
        Waypoint { at: Ll::new(lat, lon), alt_m: 1000.0, airspeed_mps: 50.0 }
    }

    #[test]
    fn what_is_left_of_a_route_starts_where_the_asset_is() {
        let route = [wp(31.0, -8.0), wp(31.0, -7.8), wp(31.2, -7.8)];
        // On the first leg: here, then both points after.
        let a = ahead_of(&route, Ll::new(31.0, -7.9), 1500.0);
        assert_eq!(a.len(), 3);
        assert_eq!((a[0].alt_m, a[1].at), (1500.0, route[1].at));
        // On the second: here, then the last.
        let b = ahead_of(&route, Ll::new(31.1, -7.8), 1500.0);
        assert_eq!(b.len(), 2);
        assert_eq!(b[1].at, route[2].at);
    }

    #[test]
    fn a_climb_on_the_spot_is_kept_where_the_asset_is() {
        // As the planner gives one: from here at its height, up at A, then on.
        let up = Waypoint { alt_m: 3750.0, ..wp(31.0, -8.0) };
        let route = [wp(31.0, -8.0), up, Waypoint { alt_m: 3750.0, ..wp(31.2, -8.0) }];
        let a = ahead_of(&route, Ll::new(31.0, -8.0), 1000.0);
        assert_eq!(a.iter().map(|w| w.alt_m).collect::<Vec<_>>(), [1000.0, 3750.0, 3750.0]);
        assert_eq!(a[1].at, up.at);
    }

    #[test]
    fn under_the_route_it_climbs_where_it_is_not_over_the_legs_ahead() {
        // Planned from under the floor (a climb on the spot at A); the asset has since flown on 300 m, still climbing.
        let up = Waypoint { alt_m: 1250.0, ..wp(31.0, -8.0) };
        let route = [wp(31.0, -8.0), up, Waypoint { alt_m: 1250.0, ..wp(31.25, -8.0) }];
        let here = Ll::new(31.0027, -8.0);
        let a = ahead_of(&route, here, 1100.0);
        assert_eq!(a.iter().map(|w| w.alt_m).collect::<Vec<_>>(), [1100.0, 1250.0, 1250.0]);
        assert_eq!((a[0].at, a[1].at), (here, here));
        // Over the route, it is left to come down along the way.
        let b = ahead_of(&route, here, 1400.0);
        assert_eq!(b.iter().map(|w| w.alt_m).collect::<Vec<_>>(), [1400.0, 1250.0]);
    }

    #[test]
    fn the_live_orders_findings_are_its_problem_lines() {
        let f = |id: &str, hard: bool| RouteFinding { id: id.into(), hard, what: id.into(), ..Default::default() };
        let r = RouteCheck {
            orders: vec![
                OrderCheck { task_id: "t1".into(), live: true, findings: vec![f("zone-z", true), f("exposure-t", false)], ..Default::default() },
                OrderCheck { task_id: "t2".into(), live: false, findings: vec![f("gust", true)], ..Default::default() },
            ],
            ..Default::default()
        };
        let p = problems(&r);
        assert_eq!(p.iter().map(|p| p.id.as_str()).collect::<Vec<_>>(), ["route-zone-z", "route-exposure-t"]);
        assert_eq!(p[0].level(), crate::pb::ProblemLevel::Warning);
        assert_eq!(p[1].level(), crate::pb::ProblemLevel::Caution);
    }
}
