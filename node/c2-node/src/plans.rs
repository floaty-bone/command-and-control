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
use crate::pb::{CreateTask, Point4, Route, RouteCost, RouteOption, RoutePoint};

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

fn option_pb(d: &Described) -> RouteOption {
    RouteOption {
        label: d.label.clone(),
        settings: d.settings.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
        cost: (!d.points.is_empty()).then(|| cost_pb(&d.cost)),
        binding: Vec::new(),
        points: d.points.iter().map(point_pb).collect(),
        note: d.note.clone(),
    }
}

/// The route planned for a new order, or why none can be found; None where this node doesn't plan it.
pub async fn plan_order(node: &Node, c: &CreateTask) -> Option<Result<Route, String>> {
    if c.spec.as_ref().and_then(crate::jobs::of_spec).is_some() {
        return None;
    }
    let mut a = {
        let st = node.state.lock().await;
        if !crate::checks::home_here(node, &st, &c.assignee_id) {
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
    let _one = worker().lock().await;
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
        if let Some(dir) = dump_dir() {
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
            binding: Vec::new(),
            options: o.options.iter().map(option_pb).collect(),
            model_source: model_source(&a.model),
            planned_at: Some(crate::tasks::timestamp(now)),
            forecast_run: forecast,
            settings_used: used,
            note,
        })
        })();
        (routed, report)
    })
    .await
    .ok()?;
    let (out, report) = out;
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
    Some(out)
}

