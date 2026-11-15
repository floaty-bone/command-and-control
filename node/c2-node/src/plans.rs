//! An order's route planned on its asset's node (ROUTE_PLANNING_PLAN step 4.2): Range and Fastest through the wind
//! (Contested's exposure is step 4.3). Before a Move to or Return to base is taken, the node plans it from what it
//! holds (its vehicle's performance model and tables, the forecast, the terrain, zones, the briefing and threats)
//! with `c2_route::search::options`: the route, the same corridor at other cost indices, and the direct line at its
//! best altitude. An order no route can be found for is refused with why; one this node can't plan (no model, not
//! its asset, an order that goes nowhere) keeps the direct line.
//!
//! One plan at a time, so orders can't pile searches up on the node's cores.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use c2_route::compile::{Inputs, Masking};
use c2_route::geo::{distance_m, LatLon as Ll};
use c2_route::mask::SharedGround;
use c2_route::perf::{self, tables::Tables, Model};
use c2_route::reach::{Calm, Winds};
use c2_route::search::{self, Costs, Described, Request};
use c2_route::settings::{self as table, Effective, Value, PRESETS};

use crate::node::Node;
use crate::onboard::{held_ground, held_models, Disc};
use crate::pb::{CreateTask, Divert, Point4, Route, RouteCost, RouteOption, RoutePoint, StoredRoute};

/// Held data is read this far round the corridor's widest first try, metres.
const MARGIN_M: f64 = 20_000.0;

/// Where each plan's corridor is written for the development mesh viewer (`frontend/dev/mesh.html`): the folder
/// `C2_MESH_DUMP` names, unset in production. `last-<asset>.json` is the latest plan for an asset, refused or not;
/// `<order id>.json` the plan of an order taken.
fn dump_dir() -> Option<&'static std::path::Path> {
    static D: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    D.get_or_init(|| std::env::var_os("C2_MESH_DUMP").filter(|v| !v.is_empty()).map(Into::into)).as_deref()
}

/// A file name made of an id: letters, digits, `-` and `_` kept, anything else `_`.
fn file_safe(id: &str) -> String {
    id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect()
}

/// The plans kept beside the latest of each asset: files, each plan's mesh and its report.
const DUMPS_KEPT: usize = 120;

/// An order taken: its asset's latest plan kept under the order's id, and the oldest past `DUMPS_KEPT` dropped.
pub fn keep_dump(asset: &str, order_id: &str) {
    let Some(dir) = dump_dir() else { return };
    let last = dir.join(format!("last-{}.json", file_safe(asset)));
    if std::fs::copy(&last, dir.join(format!("{}.json", file_safe(order_id)))).is_err() {
        return;
    }
    let _ = std::fs::copy(last.with_extension("txt"), dir.join(format!("{}.txt", file_safe(order_id))));
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut kept: Vec<(std::time::SystemTime, std::path::PathBuf)> = rd
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().to_string();
            (n.ends_with(".json") || n.ends_with(".txt")) && !n.starts_with("last-")
        })
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    kept.sort();
    for (_, p) in kept.iter().take(kept.len().saturating_sub(DUMPS_KEPT)) {
        let _ = std::fs::remove_file(p);
    }
}

/// Plans for orders waiting on the worker: a bid lets each of them go first.
static ORDERS_WAITING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn worker() -> &'static tokio::sync::Mutex<()> {
    static W: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();
    W.get_or_init(Default::default)
}

/// Everything gathered under the lock.
struct Ask {
    model: Model,
    tables: Option<Arc<Tables>>,
    start: perf::State,
    a: Ll,
    b: Ll,
    alt: f64,
    depart_ms: i64,
    base: usize,
    used: Effective,
    from: crate::pb::Position,
    to: crate::pb::LatLon,
    cruise_mps: f64,
    entities: Vec<crate::pb::Entity>,
    /// Where Back goes (step 4.3c).
    home: Option<Ll>,
    stores: u32,
}

/// What the stored routes are planned with, kept from the order's plan.
struct Keep {
    model: Model,
    used: Effective,
    home: Option<Ll>,
    stores: u32,
}

/// Where the model's figures come from, in a line.
fn model_source(m: &Model) -> String {
    let how = if m.all_trusted() { "measured" } else { "placeholder figures" };
    format!("{} · {how}", m.vehicle())
}

fn point_pb(p: &search::Point) -> RoutePoint {
    RoutePoint {
        at: Some(Point4 { lat_deg: p.at.lat, lon_deg: p.at.lon, alt_m: p.alt_m, time_ms: p.t_ms }),
        airspeed_mps: p.airspeed_mps,
        fuel_left: p.left,
        min_safe_alt_m: p.min_safe_alt_m,
        exposed: p.exposed,
        visible: p.visible,
        why: p.why.clone(),
    }
}

fn cost_pb(c: &Costs) -> RouteCost {
    RouteCost {
        total: c.total,
        terms: c.terms.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
        time_s: c.time_s,
        fuel_used: c.fuel_used,
        reserve_at_b: c.reserve_at_b,
        exposed_s: c.exposed_s,
        visible_s: c.visible_s,
        hidden_share: c.hidden_share,
        ..Default::default()
    }
}

fn binding_pb(b: &[c2_route::search::explain::Binding]) -> Vec<crate::pb::Binding> {
    b.iter().map(|b| crate::pb::Binding { setting: b.setting.into(), value: b.value, margin: b.margin, r#where: b.at.clone() }).collect()
}

fn option_pb(d: &Described) -> RouteOption {
    RouteOption {
        label: d.label.clone(),
        settings: d.settings.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
        cost: (!d.points.is_empty()).then(|| cost_pb(&d.cost)),
        binding: binding_pb(&d.binding),
        points: d.points.iter().map(point_pb).collect(),
        note: d.note.clone(),
        authority: String::new(),
    }
}

/// The route planned for a new order, or why none can be found; None where this node doesn't plan it.
pub async fn plan_order(node: &Node, c: &CreateTask) -> Option<Result<Route, String>> {
    plan_for(node, c, true, false).await
}

/// A bid's route (FLEET_PLAN step 1): planned as an order's would be from what this node holds, the route alone (no
/// options, no ways out from B, no mesh dump), or with its options when `full`. None where this node can't plan it.
pub async fn plan_bid(node: &Node, c: &CreateTask, full: bool) -> Option<Result<Route, String>> {
    plan_for(node, c, false, !full).await
}

/// A route asked for without an order (ROUTE_PLANNING_PLAN step 5.2): planned on the node it is asked of, from what it
/// holds, as an order's would be, with its options; no ways out from B.
pub async fn plan_route(node: &Node, q: crate::pb::PlanRoute) -> Result<Route, String> {
    use crate::pb::{task_spec::Spec, MoveTo, TaskSpec};
    let to = q.to.clone().ok_or("No B to plan to")?;
    let plan = crate::route::normalise(q.plan.clone());
    if let Some(why) = crate::route::invalid(&plan, &node.state.lock().await.presets) {
        return Err(why);
    }
    let c = CreateTask {
        assignee_id: q.asset_id.clone(),
        spec: Some(TaskSpec { spec: Some(Spec::MoveTo(MoveTo { point: Some(to) })) }),
        plan: Some(plan),
        ..Default::default()
    };
    plan_for(node, &c, false, false)
        .await
        .unwrap_or_else(|| Err("Nothing to plan: already there, or no position or performance model for it".into()))
}

/// The route for `c`; `own`: an order of an asset this node is home to, with its ways out from B; `quick`: the route
/// alone, without its options or a mesh dump (a bid's).
pub(crate) async fn plan_for(node: &Node, c: &CreateTask, own: bool, quick: bool) -> Option<Result<Route, String>> {
    if c.spec.as_ref().and_then(crate::jobs::of_spec).is_some() {
        return None;
    }
    let mut a = {
        let st = node.state.lock().await;
        if own && !crate::checks::home_here(node, &st, &c.assignee_id) {
            return None;
        }
        let e = st.store.get(&c.assignee_id)?;
        let fit = crate::fits::of(&st.store, &c.assignee_id);
        let model = crate::fits::model_for(&st.vehicles, fit.as_ref(), &e)?;
        let plan = crate::route::normalise(c.plan.clone());
        let b = st.route_basis(c, &plan)?;
        let share = e.power_state.as_ref().map_or(1.0, |p| p.percent_remaining / 100.0);
        let stores = if model.store.is_some() { crate::perf::stores(&e) } else { 0 };
        Ask {
            tables: st.tables.get(model.vehicle()).cloned(),
            start: model.at_share(share, stores),
            model,
            a: Ll::new(b.from.lat_deg, b.from.lon_deg),
            b: Ll::new(b.to.lat_deg, b.to.lon_deg),
            // Above sea level, as the planner works: the position is HAE.
            alt: crate::heights::msl(&b.from),
            depart_ms: b.start_ms,
            base: b.base,
            used: b.used.clone(),
            from: b.from.clone(),
            to: b.to.clone(),
            cruise_mps: b.cruise_mps,
            entities: st.store.snapshot(),
            home: e
                .task_catalog
                .as_ref()
                .and_then(|c| c.home.as_ref())
                .filter(|h| h.lat_deg != 0.0 || h.lon_deg != 0.0)
                .map(|h| Ll::new(h.lat_deg, h.lon_deg)),
            stores,
        }
    };
    // Fuel limits off: it never runs down.
    a.model.endless = !table::fuel_on(&a.used);
    // Already there: nothing to plan.
    if distance_m(a.a, a.b) < 50.0 {
        return None;
    }
    // Ends outside every keep-in, or within one's buffer: said at once, before waiting for the planner or fetching
    // terrain and forecasts for a corridor where everything would be closed.
    let (zones, _, _) = crate::inputs::all(&a.entities, Node::now_ms());
    if let Some(why) = search::ends_outside(a.a, a.b, a.depart_ms, &zones, &a.used, &a.model) {
        tracing::info!(asset = %c.assignee_id, km = (distance_m(a.a, a.b) / 1000.0).round(), "route refused: {why}");
        return Some(Err(why));
    }
    // A bid plans within its budget, and waits behind every order: a give always goes first.
    if quick {
        let cap = match a.used.get("bid_budget_s") {
            Some(Value::Num(s)) => *s * 1000.0,
            _ => 10_000.0,
        };
        let budget = match a.used.get("budget") {
            Some(Value::Num(ms)) => ms.min(cap),
            _ => cap,
        };
        a.used.insert("budget", Value::Num(budget));
    }
    let _one = loop {
        if !quick {
            ORDERS_WAITING.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let held = worker().lock().await;
            ORDERS_WAITING.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
            break held;
        }
        let held = worker().lock().await;
        if ORDERS_WAITING.load(std::sync::atomic::Ordering::SeqCst) == 0 {
            break held;
        }
        drop(held);
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    };
    // In the planner process (PLANNER_PROCESS_PLAN.md), the same function there; here where none can be started. An
    // asset's own order plans its stored routes too: three searches' time.
    if crate::planner::delegates() {
        let budget_ms = match a.used.get("budget") {
            Some(Value::Num(n)) => *n,
            _ => 120_000.0,
        };
        if let Some(done) = crate::planner::plan_for(node, c, own, quick, budget_ms * if own { 3.0 } else { 1.0 }).await {
            return done;
        }
    }
    let began = std::time::Instant::now();
    let length = distance_m(a.a, a.b);
    let centre = Ll::new((a.a.lat + a.b.lat) / 2.0, (a.a.lon + a.b.lon) / 2.0);
    // Round the corridor the plan starts with (a quarter of the distance, at least 20 km).
    let disc = Disc { lat: centre.lat, lon: centre.lon, r_m: length / 2.0 + (length / 4.0).max(20_000.0) + MARGIN_M };
    let window = search::window(&a.used, &a.model, a.depart_ms);
    let (ground, generation) = held_ground(node, disc).await;
    let mut models = held_models(node, disc, window.from_ms, window.to_ms).await;
    // The forecast it plans through: GFS first, or the one its settings name.
    if let Some(Value::Text(t)) = a.used.get("models")
        && t == "ecmwf"
    {
        models.sort_by_key(|m| m.model() != "ECMWF");
    }
    let forecast = crate::checks::forecast_line(&models[..models.len().min(1)]);
    let now = Node::now_ms();
    let (zones, mut hazards, threats) = crate::inputs::all(&a.entities, now);
    if !table::weather_on(&a.used) {
        hazards.clear();
    }
    let budget = match a.used.get("budget") {
        Some(Value::Num(n)) => *n / 1000.0,
        _ => 120.0,
    };
    let asset = c.assignee_id.clone();
    let keep = Keep { model: a.model.clone(), used: a.used.clone(), home: a.home, stores: a.stores };
    let forecast_said = forecast.clone();
    let out = tokio::task::spawn_blocking(move || {
        let tables = a.tables.clone().unwrap_or_else(|| Arc::new(Tables::build(&a.model)));
        let ground: SharedGround = Arc::new(ground);
        let winds: &dyn Winds = models.first().map_or(&Calm as &dyn Winds, |h| h as &dyn Winds);
        let r = Request {
            a: a.a,
            b: a.b,
            alt_m: a.alt,
            depart_ms: a.depart_ms,
            start: a.start,
            model: &a.model,
            tables: &tables,
            winds,
            inputs: Inputs {
                zones: &zones,
                hazards: &hazards,
                threats: &threats,
                ground: Some(&*ground as &dyn c2_route::compile::Ground),
                weather: None,
                masking: Some(Masking { masks: crate::checks::masks(), ground: &ground, generation }),
            },
            settings: &a.used,
        };
        let o = match dump_dir() {
            _ if quick => search::route_only(&r),
            Some(dir) => {
                let (o, kept) = search::options_kept(&r);
                if let Some(k) = &kept {
                    let meta = format!(
                        "{{\"asset\":{},\"from\":[{},{},{:.0}],\"to\":[{},{}],\"depart_ms\":{},\"planned_ms\":{},\"preset\":{},\"forecast\":{},\"model\":{}}}",
                        c2_route::view::json_str(&asset),
                        a.a.lat,
                        a.a.lon,
                        a.alt,
                        a.b.lat,
                        a.b.lon,
                        a.depart_ms,
                        Node::now_ms(),
                        c2_route::view::json_str(PRESETS[a.base].id),
                        c2_route::view::json_str(&forecast_said),
                        c2_route::view::json_str(&model_source(&a.model)),
                    );
                    let json = c2_route::view::mesh_json(k, &o, a.depart_ms, &meta);
                    let _ = std::fs::create_dir_all(dir);
                    let path = dir.join(format!("last-{}.json", file_safe(&asset)));
                    if let Err(e) = std::fs::write(&path, json) {
                        tracing::warn!(error = %e, path = %path.display(), "couldn't write the mesh");
                    }
                }
                o
            }
            None => search::options(&r),
        };
        let report = search::report(&o.plan, length);
        if let Some(dir) = dump_dir().filter(|_| !quick) {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(dir.join(format!("last-{}.txt", file_safe(&asset))), report.join("\n") + "\n");
        }
        let routed = (|| {
        let Some(best) = o.route else {
            // Out of time is the planner's limit, not the route's: the direct line over the terrain floor, checked
            // like any route.
            if o.out_of_time {
                let n = |k: &str, d: f64| match a.used.get(k) {
                    Some(Value::Num(n)) => *n,
                    _ => d,
                };
                let floor = c2_route::compile::terrain::line_floor(
                    a.a,
                    a.b,
                    &*ground,
                    n("floor", 300.0),
                    n("terrain_clearance", 150.0),
                    n("terrain_clearance_radius", 1000.0),
                );
                let mut fallback =
                    crate::route::direct(a.base, &a.from, &a.to, a.cruise_mps, &a.used, a.depart_ms, floor);
                fallback.note = format!("Not planned within its {budget:.0} s budget: the direct line");
                return Ok(fallback);
            }
            return Err(o.why_none.unwrap_or_else(|| "No route".into()));
        };
        let mut used: HashMap<String, f64> = table::numbers(&a.used).into_iter().collect();
        used.insert("cost_index".into(), o.cost_index);
        let mut note = o.note;
        if models.is_empty() {
            note = if note.is_empty() { "No weather held: planned in still air".into() } else { format!("{note} · no weather held") };
        }
        Ok(Route {
            preset: PRESETS[a.base].id.to_string(),
            points: best.points.iter().map(point_pb).collect(),
            cost: Some(cost_pb(&best.cost)),
            binding: binding_pb(&best.binding),
            options: o.options.iter().map(option_pb).collect(),
            model_source: model_source(&a.model),
            planned_at: Some(crate::tasks::timestamp(now)),
            forecast_run: forecast,
            settings_used: used,
            note,
            stored: Vec::new(),
            authority: String::new(),
            data_used: Vec::new(),
        })
        })();
        (routed, report, tables)
    })
    .await
    .ok()?;
    let (mut out, report, tables) = out;
    // The search in words, found or not: how far it got, where its effort went, what refused it.
    let found = report.first().is_some_and(|l| l.ends_with("route found"));
    for line in &report {
        if found && !line.starts_with("Plan") {
            tracing::debug!(asset = %c.assignee_id, "{line}");
        } else {
            tracing::info!(asset = %c.assignee_id, "{line}");
        }
    }
    tracing::info!(
        asset = %c.assignee_id,
        ms = began.elapsed().as_millis() as u64,
        km = (length / 1000.0).round(),
        found = out.is_ok(),
        "route planned"
    );
    // What it was planned on (CRITICAL_DATA_PLAN.md step 2): each versioned source's edition held now.
    if let Ok(route) = &mut out {
        route.data_used = crate::editions::used(node).await;
    }
    // The ways out from B, planned (not the direct line a plan out of time keeps).
    if own
        && let Ok(route) = &mut out
        && route.cost.is_some()
    {
        route.stored = stored(node, &c.assignee_id, keep, tables, route, budget * 1000.0, began).await;
    }
    Some(out)
}

/// Where Lost link goes, from the divert table at B (best first): the best site by merit, None when that is home
/// (Back is the same route), or why there is none.
fn lost_link_to(table: &[Divert]) -> Option<Result<(String, Ll), String>> {
    match table.first().filter(|d| d.why.is_empty()) {
        Some(d) if d.kind == "home" => None,
        Some(d) => Some(d.at.as_ref().map(|p| (d.name.clone(), Ll::new(p.lat_deg, p.lon_deg))).ok_or_else(|| "No position".to_string())),
        None => Some(Err("No landing site in reach of B".into())),
    }
}

/// The order's stored routes (ROUTE_PLANNING_PLAN step 4.3c): Back (B to home) and Lost link (B to the best divert by
/// merit, left out when that is home), each from where, when and with what the route arrives, with the order's
/// settings. They share what is left of the order's budget (at least a quarter of it), side by side.
async fn stored(node: &Node, asset: &str, k: Keep, tables: Arc<Tables>, route: &Route, budget_ms: f64, began: std::time::Instant) -> Vec<StoredRoute> {
    use c2_route::search::stored::{self as sr, BACK, LOST_LINK};
    let Some(end) = route.points.last() else { return Vec::new() };
    let Some(at) = end.at.clone() else { return Vec::new() };
    let lap = std::time::Instant::now();
    let b = Ll::new(at.lat_deg, at.lon_deg);
    let start = sr::state_with(&k.model, end.fuel_left, k.stores);
    // Each: its kind, where it goes by name, and the point, or why it has none before any search.
    let mut targets: Vec<(&'static str, String, Result<Ll, String>)> = Vec::new();
    if let Some(h) = k.home.filter(|h| distance_m(*h, b) >= 50.0) {
        targets.push((BACK, "Home".into(), Ok(h)));
    }
    let table = crate::diverts::table_at(node, asset, b, at.alt_m, start, at.time_ms, k.used.clone()).await;
    match lost_link_to(&table) {
        Some(Ok((name, p))) if distance_m(p, b) >= 50.0 => targets.push((LOST_LINK, name, Ok(p))),
        Some(Ok(_)) | None => {}
        Some(Err(why)) => targets.push((LOST_LINK, String::new(), Err(why))),
    }
    if targets.is_empty() {
        return Vec::new();
    }
    let far = targets.iter().filter_map(|t| t.2.as_ref().ok()).map(|p| distance_m(b, *p)).fold(0.0, f64::max);
    let disc = Disc { lat: b.lat, lon: b.lon, r_m: far + (far / 4.0).max(20_000.0) + MARGIN_M };
    let window = search::window(&k.used, &k.model, at.time_ms);
    let (ground, generation) = held_ground(node, disc).await;
    let mut models = held_models(node, disc, window.from_ms, window.to_ms).await;
    if let Some(Value::Text(t)) = k.used.get("models")
        && t == "ecmwf"
    {
        models.sort_by_key(|m| m.model() != "ECMWF");
    }
    let entities = node.state.lock().await.store.snapshot();
    let (zones, mut hazards, threats) = crate::inputs::all(&entities, Node::now_ms());
    if !table::weather_on(&k.used) {
        hazards.clear();
    }
    let left_ms = (budget_ms - began.elapsed().as_secs_f64() * 1000.0).max(budget_ms / 4.0);
    let (alt, t_ms) = (at.alt_m, at.time_ms);
    let out = tokio::task::spawn_blocking(move || {
        let ground: SharedGround = Arc::new(ground);
        let winds: &dyn Winds = models.first().map_or(&Calm as &dyn Winds, |h| h as &dyn Winds);
        let base = Request {
            a: b,
            b,
            alt_m: alt,
            depart_ms: t_ms,
            start,
            model: &k.model,
            tables: &tables,
            winds,
            inputs: Inputs {
                zones: &zones,
                hazards: &hazards,
                threats: &threats,
                ground: Some(&*ground as &dyn c2_route::compile::Ground),
                weather: None,
                masking: Some(Masking { masks: crate::checks::masks(), ground: &ground, generation }),
            },
            settings: &k.used,
        };
        std::thread::scope(|s| {
            let hs: Vec<_> = targets
                .into_iter()
                .map(|(kind, to, p)| {
                    let base = &base;
                    s.spawn(move || {
                        let label = if kind == BACK { "Back" } else { "Lost link" };
                        let found = p.and_then(|p| sr::route(&Request { b: p, ..*base }, label, left_ms));
                        match found {
                            Ok(d) => StoredRoute {
                                kind: kind.into(),
                                to,
                                points: d.points.iter().map(point_pb).collect(),
                                cost: Some(cost_pb(&d.cost)),
                                note: if d.proven { String::new() } else { "Not proven: the best found within its budget".into() },
                            },
                            Err(why) => StoredRoute { kind: kind.into(), to, points: Vec::new(), cost: None, note: why },
                        }
                    })
                })
                .collect();
            hs.into_iter().map(|h| h.join().expect("a stored route")).collect::<Vec<_>>()
        })
    })
    .await
    .unwrap_or_default();
    let said: Vec<String> = out
        .iter()
        .map(|r| format!("{} {}: {}", r.kind, r.to, if r.points.is_empty() { r.note.as_str() } else { "found" }))
        .collect();
    tracing::info!(asset, ms = lap.elapsed().as_millis() as u64, routes = %said.join("; "), "stored routes planned");
    out
}

/// An order's plan swept over one or two numeric settings (ROUTE_PLANNING_PLAN step 4.4), from what this node holds:
/// the asset's model, its plan resolved as an order's, from where it is now to `to`. The routes no other beats, then
/// the rest for the scatter. One plan at a time with orders.
pub async fn sweep(node: &Node, q: crate::pb::PlanSweep) -> Result<crate::pb::Sweep, String> {
    use c2_route::search::sweep::{self as sw, Axis};
    use crate::pb::{task_spec::Spec, MoveTo, TaskSpec};
    let to = q.to.clone().ok_or("No B to sweep to")?;
    let plan = crate::route::normalise(q.plan.clone());
    if let Some(why) = crate::route::invalid(&plan, &node.state.lock().await.presets) {
        return Err(why);
    }
    let c = CreateTask {
        assignee_id: q.asset_id.clone(),
        spec: Some(TaskSpec { spec: Some(Spec::MoveTo(MoveTo { point: Some(to) })) }),
        plan: Some(plan.clone()),
        ..Default::default()
    };
    let axes: Vec<Axis> = q.axes.iter().map(|a| Axis { key: a.setting.clone(), from: a.from, to: a.to, steps: a.steps as usize }).collect();
    sw::check(&axes)?;
    let mut a = {
        let st = node.state.lock().await;
        let e = st.store.get(&c.assignee_id).ok_or("No such asset")?;
        let fit = crate::fits::of(&st.store, &c.assignee_id);
        let model = crate::fits::model_for(&st.vehicles, fit.as_ref(), &e).ok_or("No performance model for this asset")?;
        let b = st.route_basis(&c, &plan).ok_or("Its position isn't known")?;
        let share = e.power_state.as_ref().map_or(1.0, |p| p.percent_remaining / 100.0);
        let stores = if model.store.is_some() { crate::perf::stores(&e) } else { 0 };
        Ask {
            tables: st.tables.get(model.vehicle()).cloned(),
            start: model.at_share(share, stores),
            model,
            a: Ll::new(b.from.lat_deg, b.from.lon_deg),
            b: Ll::new(b.to.lat_deg, b.to.lon_deg),
            alt: crate::heights::msl(&b.from),
            depart_ms: b.start_ms,
            base: b.base,
            used: b.used.clone(),
            from: b.from.clone(),
            to: b.to.clone(),
            cruise_mps: b.cruise_mps,
            entities: st.store.snapshot(),
            home: None,
            stores,
        }
    };
    a.model.endless = !table::fuel_on(&a.used);
    if distance_m(a.a, a.b) < 50.0 {
        return Err("Already there".into());
    }
    let (zones, _, _) = crate::inputs::all(&a.entities, Node::now_ms());
    if let Some(why) = search::ends_outside(a.a, a.b, a.depart_ms, &zones, &a.used, &a.model) {
        return Err(why);
    }
    let _one = worker().lock().await;
    // In the planner process, as an order's route is: one search per point swept.
    if crate::planner::delegates() {
        let budget_ms = match a.used.get("budget") {
            Some(Value::Num(n)) => *n,
            _ => 120_000.0,
        };
        let searches: usize = axes.iter().map(|x| x.steps.max(1)).product();
        if let Some(done) = crate::planner::sweep(node, &q, budget_ms, searches).await {
            return done;
        }
    }
    let length = distance_m(a.a, a.b);
    let centre = Ll::new((a.a.lat + a.b.lat) / 2.0, (a.a.lon + a.b.lon) / 2.0);
    let disc = Disc { lat: centre.lat, lon: centre.lon, r_m: length / 2.0 + (length / 4.0).max(20_000.0) + MARGIN_M };
    let window = search::window(&a.used, &a.model, a.depart_ms);
    let (ground, generation) = held_ground(node, disc).await;
    let mut models = held_models(node, disc, window.from_ms, window.to_ms).await;
    if let Some(Value::Text(t)) = a.used.get("models")
        && t == "ecmwf"
    {
        models.sort_by_key(|m| m.model() != "ECMWF");
    }
    let (zones, mut hazards, threats) = crate::inputs::all(&a.entities, Node::now_ms());
    if !table::weather_on(&a.used) {
        hazards.clear();
    }
    let asset = q.asset_id.clone();
    let out = tokio::task::spawn_blocking(move || {
        let tables = a.tables.clone().unwrap_or_else(|| Arc::new(Tables::build(&a.model)));
        let ground: SharedGround = Arc::new(ground);
        let winds: &dyn Winds = models.first().map_or(&Calm as &dyn Winds, |h| h as &dyn Winds);
        let r = Request {
            a: a.a,
            b: a.b,
            alt_m: a.alt,
            depart_ms: a.depart_ms,
            start: a.start,
            model: &a.model,
            tables: &tables,
            winds,
            inputs: Inputs {
                zones: &zones,
                hazards: &hazards,
                threats: &threats,
                ground: Some(&*ground as &dyn c2_route::compile::Ground),
                weather: None,
                masking: Some(Masking { masks: crate::checks::masks(), ground: &ground, generation }),
            },
            settings: &a.used,
        };
        sw::sweep(&r, &axes)
    })
    .await
    .map_err(|e| e.to_string())??;
    let failed: Vec<&sw::Swept> = out.points.iter().filter(|p| p.route.is_none()).collect();
    let note = failed.first().and_then(|p| p.why_none.clone()).map(|w| format!("{} of {} with no route: {w}", failed.len(), out.points.len())).unwrap_or_default();
    tracing::info!(asset, points = out.points.len(), kept = out.front.len(), corridors = out.corridors, ms = out.ms as u64, "route swept");
    let mut routes = Vec::new();
    let mut dominated = Vec::new();
    for (i, p) in out.points.iter().enumerate() {
        let Some(d) = &p.route else { continue };
        if out.front.contains(&i) {
            routes.push(option_pb(d));
        } else {
            dominated.push(RouteOption { points: Vec::new(), binding: Vec::new(), ..option_pb(d) });
        }
    }
    Ok(crate::pb::Sweep { routes, dominated, points: out.points.len() as u32, failed: failed.len() as u32, note, ms: out.ms })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::LatLon;

    fn site(name: &str, kind: &str, why: &str) -> Divert {
        Divert { name: name.into(), kind: kind.into(), why: why.into(), at: Some(LatLon { lat_deg: 31.0, lon_deg: -7.0 }), ..Default::default() }
    }

    #[test]
    fn lost_link_goes_to_the_best_divert_unless_that_is_home() {
        assert_eq!(lost_link_to(&[site("Home", "home", ""), site("LS-1", "marked", "")]), None);
        assert_eq!(lost_link_to(&[site("LS-1", "marked", ""), site("Home", "home", "")]), Some(Ok(("LS-1".into(), Ll::new(31.0, -7.0)))));
        // Only sites it can't use: none.
        assert!(matches!(lost_link_to(&[site("GMMX", "large_airport", "Out of reach")]), Some(Err(_))));
        assert!(matches!(lost_link_to(&[]), Some(Err(_))));
    }
}

