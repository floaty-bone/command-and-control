//! An asset's reach and its divert table (ROUTE_PLANNING_PLAN step 3.3), from what this node holds: the map's reach
//! for the selected asset (through the wind at its planned altitude, out and home again), and the inspector's
//! Diverts line and list.
//!
//! Landing sites are its home, the airfields of the OurAirports source held on board (airports, airstrips,
//! heliports and seaplane bases), and the points operators have marked as landing sites; looked for within the
//! furthest it could get in still air with `reserve_at_divert` kept, a fifth more for the wind, 5 to 250 km. The
//! reserves are its live order's (`Route.settings_used`), or the Range preset's.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use c2_route::compile::{Constraints, Inputs, Params, Vehicle, Window};
use c2_route::divert::{self, Kind, Landing, Scene, Site};
use c2_route::geo::{distance_m, Frame, LatLon as Ll};
use c2_route::mesh::Mesh;
use c2_route::perf::{self, air};
use c2_route::reach::{self, Calm, Flyer, Speed, Way, Winds};
use c2_route::settings::{self as table, Effective, Value};
use c2_route::shape::Shape;
use prost::Message;

use crate::node::Node;
use crate::onboard::{held_ground, held_weather, Disc};
use crate::pb::{Divert, Entity, FeatureSet, LatLon, Line, PointState, Reach, ReachQuery};

/// The source whose airfields are landing sites, and its layers.
pub const AIRFIELDS: &str = "src-ourairports";
/// The most airfields judged, nearest first.
pub const MAX_AIRFIELDS: usize = 40;
/// Rays in the reach drawn: one every 5°.
pub const RAYS: usize = 72;
const LEAST_M: f64 = 5_000.0;
const FT: f64 = 0.3048;

/// An airfield as a snapshot part holds it.
#[derive(Debug, Clone)]
struct Airfield {
    id: String,
    name: String,
    kind: Kind,
    at: Ll,
    elevation_m: Option<f64>,
}

/// Decoded parts, by object id: a part never changes, a new snapshot is new parts.
fn parts() -> &'static Mutex<HashMap<String, Arc<Vec<Airfield>>>> {
    static P: OnceLock<Mutex<HashMap<String, Arc<Vec<Airfield>>>>> = OnceLock::new();
    P.get_or_init(Default::default)
}

fn decode(bytes: &[u8]) -> Vec<Airfield> {
    let Ok(set) = FeatureSet::decode(bytes) else { return Vec::new() };
    set.shapes
        .into_iter()
        .filter_map(|s| {
            let kind = Kind::of_airfield(&s.kind)?;
            let &(lat, lon) = crate::sources::decode_coords(&s.coords).first()?;
            let elevation_m = s
                .tags
                .iter()
                .find(|t| t.key == "Elevation ft")
                .and_then(|t| t.value.trim().parse::<f64>().ok())
                .map(|ft| ft * FT);
            let code = s.tags.iter().find(|t| t.key == "ICAO" || t.key == "Code").map(|t| t.value.clone()).filter(|c| !c.is_empty());
            Some(Airfield { id: s.id, name: code.map_or(s.name.clone(), |c| format!("{c} {}", s.name)), kind, at: Ll::new(lat, lon), elevation_m })
        })
        .collect()
}

/// The airfields held within `r_m` of `at`, nearest first, at most `MAX_AIRFIELDS`.
async fn airfields(node: &Node, ids: &[String], at: Ll, r_m: f64) -> Vec<Site> {
    let mut found: Vec<(f64, Airfield)> = Vec::new();
    for id in ids {
        let kept = parts().lock().expect("airfield parts").get(id).cloned();
        let part = match kept {
            Some(p) => p,
            None => {
                let Some((_, bytes)) = node.object(id).await else { continue };
                let Ok(p) = tokio::task::spawn_blocking(move || Arc::new(decode(&bytes))).await else { continue };
                parts().lock().expect("airfield parts").insert(id.clone(), p.clone());
                p
            }
        };
        found.extend(part.iter().map(|a| (distance_m(at, a.at), a.clone())).filter(|(d, _)| *d <= r_m));
    }
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    found.truncate(MAX_AIRFIELDS);
    found
        .into_iter()
        .map(|(_, a)| Site { id: a.id, name: a.name, kind: a.kind, at: a.at, elevation_m: a.elevation_m })
        .collect()
}

fn num(e: &Effective, key: &str, or: f64) -> f64 {
    match e.get(key) {
        Some(Value::Num(n)) => *n,
        _ => or,
    }
}

/// The settings it is judged with: its live order's, or the Range preset's.
fn settings_of(st: &crate::node::State, asset_id: &str) -> Effective {
    let range = table::preset_index("range").expect("range");
    match st.tasks.live_for(asset_id).and_then(|t| t.route.as_ref()) {
        Some(r) => {
            let base = table::preset_index(&r.preset).unwrap_or(range);
            table::resolve(base, &[&crate::route::changes(&r.settings_used, &HashMap::new())])
        }
        None => table::resolve(range, &[]),
    }
}

/// Everything asked for under the lock.
struct Ask {
    model: perf::Model,
    start: perf::State,
    at: Ll,
    alt: f64,
    home: Option<Ll>,
    settings: Effective,
    landing: Landing,
    entities: Vec<Entity>,
    marked: Vec<Site>,
    airfield_parts: Vec<String>,
}

fn ask(st: &crate::node::State, q: &ReachQuery) -> Result<Ask, String> {
    let e = st.store.get(&q.asset_id).ok_or("No such asset")?;
    let fit = crate::fits::of(&st.store, &q.asset_id);
    let model = crate::fits::model_for(&st.vehicles, fit.as_ref(), &e).ok_or("No performance model for its vehicle")?;
    let pos = e.location.as_ref().and_then(|l| l.position.as_ref()).ok_or("No position")?;
    let share = e.power_state.as_ref().map_or(1.0, |p| p.percent_remaining / 100.0);
    let stores = if model.store.is_some() { crate::perf::stores(&e) } else { 0 };
    let start = model.at_share(share, stores);
    let cat = e.task_catalog.clone().unwrap_or_default();
    let home = cat.home.filter(|h| h.lat_deg != 0.0 || h.lon_deg != 0.0).map(|h| Ll::new(h.lat_deg, h.lon_deg));
    let lim = cat.weather_limits.unwrap_or_default();
    let tighter = |own: f64, day: f64| if day > 0.0 { own.min(day) } else { own };
    let landing = Landing::of(&model, tighter(model.limits.wind_mps, lim.wind_mps), tighter(model.limits.gust_mps, lim.gust_mps));
    // Only what the reach reads: zones, hazards, threats, marked landing sites and the airfields' source. A snapshot
    // of all 15,000 entities, made under the state lock, held every other question up for the time it took.
    let entities = st.store.matching(|e| {
        e.geo_details.is_some()
            || e.feature.as_ref().is_some_and(|f| f.hazard.is_some())
            || e.target_priority.as_ref().is_some_and(|t| t.threat_range_m > 0.0)
            || e.point_of_interest.is_some()
            || e.entity_id == AIRFIELDS
    });
    let marked = entities
        .iter()
        .filter(|p| p.point_of_interest.as_ref().is_some_and(|poi| poi.landing_site && poi.state() != PointState::Dismissed))
        .filter_map(|p| {
            let (lat, lon) = crate::capable::position(p)?;
            let name = p.aliases.as_ref().map(|a| a.name.clone()).unwrap_or_default();
            Some(Site { id: p.entity_id.clone(), name, kind: Kind::Marked, at: Ll::new(lat, lon), elevation_m: None })
        })
        .collect();
    let airfield_parts = entities
        .iter()
        .find(|s| s.entity_id == AIRFIELDS)
        .and_then(|s| s.source.as_ref())
        .map(|s| s.layers.iter().flat_map(|l| l.snapshot_parts.iter().cloned()).collect())
        .unwrap_or_default();
    Ok(Ask {
        alt: if q.alt_m > 0.0 { q.alt_m } else { crate::heights::msl(pos) },
        at: Ll::new(pos.lat_deg, pos.lon_deg),
        settings: settings_of(st, &q.asset_id),
        model,
        start,
        home,
        landing,
        entities,
        marked,
        airfield_parts,
    })
}

/// Whole metres with a thousands comma: "5,300".
fn grouped(m: f64) -> String {
    let s = (m.round() as i64).abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if m < -0.5 { format!("-{out}") } else { out }
}

fn ll(p: Ll) -> LatLon {
    LatLon { lat_deg: p.lat, lon_deg: p.lon }
}

/// How long an answer is kept for the same question: the browser asks every 30 s, and on every small change.
const KEPT_MS: i64 = 15_000;

/// One reach worked out at a time, so asks can't pile up on the node's cores; the answers kept by their question.
fn worker() -> &'static tokio::sync::Mutex<HashMap<String, (i64, Reach)>> {
    static W: OnceLock<tokio::sync::Mutex<HashMap<String, (i64, Reach)>>> = OnceLock::new();
    W.get_or_init(Default::default)
}

pub async fn reach(node: &Node, q: &ReachQuery) -> Result<Reach, String> {
    if q.outline_only {
        let a = {
            let st = node.state.lock().await;
            ask(&st, q)?
        };
        return outlines(node, a, Node::now_ms()).await;
    }
    // Refused at once when it can't be worked out (no model, no position), not after waiting its turn behind other
    // assets' reaches; asked again once its turn comes, for the asset as it is then.
    ask(&*node.state.lock().await, q)?;
    let mut kept = worker().lock().await;
    let now = Node::now_ms();
    let a = {
        let st = node.state.lock().await;
        ask(&st, q)?
    };
    // The same asset, height, place to a kilometre and fuel to a percent, with the same sites and zones.
    let key = format!(
        "{} {:.0} {:.2} {:.2} {:.2} {} {}",
        q.asset_id,
        a.alt / 25.0,
        a.at.lat,
        a.at.lon,
        a.model.left(&a.start),
        a.marked.len(),
        a.entities.iter().filter(|e| e.geo_details.is_some()).count()
    );
    kept.retain(|_, (t, _)| now - *t < KEPT_MS);
    if let Some((_, r)) = kept.get(&key) {
        return Ok(r.clone());
    }
    let r = work(node, a, now).await?;
    kept.insert(key, (now, r.clone()));
    Ok(r)
}

/// The divert table at an order's B (ROUTE_PLANNING_PLAN step 4.3c), worked out as the inspector's is but from B, at
/// the height, time and fuel the route arrives with, under the order's own settings: its best site first. Empty
/// where the asset or its model is unknown.
pub async fn table_at(node: &Node, asset_id: &str, at: Ll, alt: f64, start: perf::State, t_ms: i64, settings: Effective) -> Vec<Divert> {
    let a = {
        let st = node.state.lock().await;
        let Ok(mut a) = ask(&st, &ReachQuery { asset_id: asset_id.to_string(), alt_m: alt.max(1.0), ..Default::default() }) else {
            return Vec::new();
        };
        a.at = at;
        a.start = start;
        a.settings = settings;
        a
    };
    work(node, a, t_ms).await.map(|r| r.diverts).unwrap_or_default()
}

/// What it has to spend: its full load, the reserves kept, how far round it the sites are looked for and how long
/// the forecast is read for.
struct Budget {
    full: f64,
    reserve_b: f64,
    reserve_div: f64,
    radius: f64,
    to_ms: i64,
}

fn budget(a: &Ask, now: i64) -> Budget {
    let full = a.model.left(&a.model.full(a.start.stores));
    let reserve_b = num(&a.settings, "reserve_at_b", 15.0) / 100.0;
    let reserve_div = num(&a.settings, "reserve_at_divert", 5.0) / 100.0;
    // How far it could get in still air: where the sites are looked for, and how much is held for it.
    let spare = (a.model.left(&a.start) - reserve_div * full).max(0.0);
    let speed = Flyer::new(&a.model, &Calm, Speed::BestRange, a.alt).still_air_mps(&a.start).max(1.0);
    let per_unit = perf::specific_range(&a.model, &a.start, &air::at(a.alt, None), speed, 0.0).unwrap_or(0.0);
    let radius = (spare * per_unit * 1.2).clamp(LEAST_M, reach::MAX_DISC_M);
    let to_ms = now + ((spare * per_unit / speed).min(12.0 * 3600.0) * 1000.0) as i64 + 1_800_000;
    Budget { full, reserve_b, reserve_div, radius, to_ms }
}

fn note(a: &Ask) -> String {
    if a.alt > a.model.limits.ceiling_m + 0.5 {
        format!("Planned {} m is above its {} m ceiling", grouped(a.alt), grouped(a.model.limits.ceiling_m))
    } else {
        String::new()
    }
}

/// The outline out and home again, and one way, flown through the forecast.
fn rings(flyer: &Flyer, a: &Ask, now: i64, reserve: f64) -> (Option<Line>, Option<Line>, bool) {
    let line = |r: &reach::Ring| r.far_m.iter().any(|&f| f > 0.0).then(|| Line { points: r.points.iter().copied().map(ll).collect() });
    let ring = reach::ring(flyer, a.at, a.home, &a.start, now, reserve, RAYS);
    // One way, for what the wind does to it: out and home again is nearly round in any steady wind.
    let one_way = a.home.is_some().then(|| reach::ring(flyer, a.at, None, &a.start, now, reserve, RAYS));
    (line(&ring), one_way.as_ref().and_then(line), ring.returns)
}

/// The outlines alone: the forecast read and the rays flown, no terrain, sites or mesh. Tens of milliseconds, so not
/// queued behind the full reach.
async fn outlines(node: &Node, a: Ask, now: i64) -> Result<Reach, String> {
    let b = budget(&a, now);
    let weather = held_weather(node, Disc { lat: a.at.lat, lon: a.at.lon, r_m: b.radius }, now, b.to_ms).await;
    tokio::task::spawn_blocking(move || {
        let winds: &dyn Winds = if weather.is_empty() { &Calm } else { &weather };
        let flyer = Flyer::new(&a.model, winds, Speed::BestRange, a.alt);
        let (outline, one_way, returns) = rings(&flyer, &a, now, b.reserve_b * b.full);
        Reach {
            outline,
            one_way,
            returns,
            alt_m: a.alt,
            unit: a.model.unit().id().into(),
            wind_held: !weather.is_empty(),
            reserve_at_b: b.reserve_b * 100.0,
            reserve_at_divert: b.reserve_div * 100.0,
            radius_m: b.radius,
            note: note(&a),
            ..Default::default()
        }
    })
    .await
    .map_err(|e| e.to_string())
}

async fn work(node: &Node, a: Ask, now: i64) -> Result<Reach, String> {
    let began = std::time::Instant::now();
    let Budget { full, reserve_b, reserve_div, radius, to_ms } = budget(&a, now);
    let disc = Disc { lat: a.at.lat, lon: a.at.lon, r_m: radius };
    let misses = || crate::onboard::TILE_MISSES.load(std::sync::atomic::Ordering::Relaxed);
    let m0 = misses();
    let (ground, _) = held_ground(node, disc).await;
    let ground_ms = began.elapsed().as_millis();
    let m1 = misses();
    let weather = held_weather(node, disc, now, to_ms).await;
    let weather_ms = began.elapsed().as_millis() - ground_ms;
    let m2 = misses();
    let mut sites: Vec<Site> = Vec::new();
    if let Some(h) = a.home {
        sites.push(Site { id: "home".into(), name: "Home".into(), kind: Kind::Home, at: h, elevation_m: None });
    }
    sites.extend(a.marked.iter().filter(|s| distance_m(a.at, s.at) <= radius).cloned());
    sites.extend(airfields(node, &a.airfield_parts, a.at, radius).await);
    let (zones, hazards, threats) = crate::inputs::all(&a.entities, now);
    let held_ms = began.elapsed().as_millis();
    tracing::info!(ground_ms, ground_misses = m1 - m0, weather_ms, weather_misses = m2 - m1, rest_ms = held_ms - ground_ms - weather_ms, "reach: held data read");
    tokio::task::spawn_blocking(move || {
        let winds: &dyn Winds = if weather.is_empty() { &Calm } else { &weather };
        let vehicle = Vehicle {
            ceiling_m: a.model.limits.ceiling_m,
            wind_limit_mps: a.landing.wind_mps,
            gust_limit_mps: a.landing.gust_mps,
            rcs_m2: a.model.nav.rcs_m2,
        };
        let spec = reach::disc_spec(radius);
        let mut params = Params::from_settings(&a.settings, &vehicle);
        params.lateral_spacing = spec.lateral;
        params.fine_spacing = spec.fine;
        params.terrain_sample = spec.fine / 2.0;
        let frame = Frame::new(a.at, a.at);
        let inputs = Inputs {
            zones: &zones,
            hazards: &hazards,
            threats: &threats,
            ground: Some(&ground),
            weather: (!weather.is_empty()).then_some(&weather as &dyn c2_route::compile::Weather),
            masking: None,
        };
        let lap = std::time::Instant::now();
        let c = Constraints::compile(frame.clone(), spec.width, params, Window { from_ms: now, to_ms }, inputs);
        let compile_ms = lap.elapsed().as_millis();
        let mut features = c.outlines();
        features.extend(sites.iter().map(|s| Shape::Point(frame.to_sd(s.at))));
        let lap = std::time::Instant::now();
        let mesh = Mesh::build(frame, &spec, &features)?;
        let mesh_ms = lap.elapsed().as_millis();
        let lap = std::time::Instant::now();
        let flyer = Flyer::new(&a.model, winds, Speed::BestRange, a.alt);
        let field = reach::field(&mesh, &c, &flyer, &a.start, mesh.a, Way::Out, now, a.model.left(&a.start));
        let (outline, one_way, returns) = rings(&flyer, &a, now, reserve_b * full);
        let scene = Scene {
            mesh: &mesh,
            constraints: &c,
            flyer: &flyer,
            field: &field,
            start: a.start,
            t_ms: now,
            full,
            reserve: reserve_div,
            landing: a.landing,
        };
        let field_ring_ms = lap.elapsed().as_millis();
        let lap = std::time::Instant::now();
        let table = divert::table(&scene, &sites);
        tracing::info!(
            compile_ms,
            mesh_ms,
            field_ring_ms,
            divert_ms = lap.elapsed().as_millis(),
            radius_km = (radius / 1000.0).round(),
            mesh = mesh.len(),
            sites = sites.len(),
            ms = began.elapsed().as_millis(),
            held_ms,
            "reach and diverts worked out"
        );
        let terrain_held = c.at(c.frame.to_sd(a.at), a.alt, now).terrain_held;
        Ok::<Reach, String>(Reach {
            outline,
            one_way,
            returns,
            alt_m: a.alt,
            unit: a.model.unit().id().into(),
            diverts: table
                .into_iter()
                .map(|d| Divert {
                    site_id: d.site.id,
                    name: d.site.name,
                    kind: d.site.kind.id().into(),
                    at: Some(ll(d.site.at)),
                    distance_m: d.distance_m,
                    bearing_deg: d.bearing_deg,
                    time_s: d.time_s,
                    left: d.left,
                    left_percent: d.left_share * 100.0,
                    wind_mps: d.wind_mps,
                    gust_mps: d.gust_mps,
                    why: d.why,
                })
                .collect(),
            wind_held: !weather.is_empty(),
            terrain_held,
            reserve_at_b: reserve_b * 100.0,
            reserve_at_divert: reserve_div * 100.0,
            radius_m: radius,
            note: note(&a),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}
