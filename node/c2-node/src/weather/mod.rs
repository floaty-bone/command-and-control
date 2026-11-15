//! Weather from the models (WEATHER_PLAN.md step 1). A gateway with a grid source file fetches each model run
//! once its files are complete, for the tiles the picture needs: every asset's reach disk (with a margin), round
//! home, every zone and the gateway's own scope. It decodes the GRIB2 once, works out icing, turbulence,
//! thunderstorm risk and the freezing level, cuts the box into 5° tiles of six forecast hours (and the world
//! into 90° tiles at 1°, two hours each, for the globe view), and keeps each tile as an object. The source's entity
//! lists every tile of the run held; a node fetches the ones it needs.
//!
//! A new run replaces the one held only once its first 12 hours are in, so a node never holds half a run's near
//! hours. Hours that fail are fetched again on the next pass, and a tile the picture newly needs (an asset that
//! moved, a new zone) is fetched for the run already held.
#![cfg_attr(not(feature = "fetch"), allow(unused_imports, dead_code))]

#[cfg(feature = "fetch")]
pub mod dafs;
#[cfg(feature = "fetch")]
pub mod file;
#[cfg(feature = "fetch")]
pub mod glo30;
#[cfg(feature = "fetch")]
pub mod grib;
#[cfg(feature = "fetch")]
pub mod models;
pub mod overview;
#[cfg(feature = "fetch")]
pub mod radar;
#[cfg(feature = "fetch")]
pub mod store;
pub mod maptiles;
pub mod terrain;
pub mod view;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use c2_wx::Tile;

use crate::node::Node;
use crate::pb::{Source, SourceRole, SourceShape, SourceState, Template, WeatherRun, WeatherTile};
use crate::sources::{entity_of, ms, publish, timestamp};
#[cfg(feature = "fetch")]
use file::WeatherFile;
#[cfg(feature = "fetch")]
use grib::Grid;
#[cfg(feature = "fetch")]
use models::Layer;

/// The content type of a weather tile.
pub const TILE: &str = "application/x-c2-wxtile";
/// The same format for a radar picture, kept under its own budget in the object store (it comes every few minutes).
pub const RADAR: &str = "application/x-c2-radar";
#[cfg(feature = "fetch")]
/// The fine grid and its tiles.
pub const FINE: f64 = 0.25;
pub const SIZE: f64 = 5.0;
#[cfg(feature = "fetch")]
/// The coarse world grid and its tiles.
pub const COARSE: f64 = 1.0;
#[cfg(feature = "fetch")]
pub const COARSE_SIZE: f64 = 90.0;
#[cfg(feature = "fetch")]
/// Forecast hours in one tile of the world grid (under the object store's cap with every field: one hour on the ten
/// levels is about 450 KB, two went over the 768 KiB); the fine grid's is the file's `block`.
const COARSE_BLOCK: usize = 1;
#[cfg(feature = "fetch")]
/// A new run replaces the held one once these hours are in.
const NEAR_HOURS: u16 = 12;
#[cfg(feature = "fetch")]
/// How long before a run that wasn't out is asked for again.
const RETRY_RUN: Duration = Duration::from_secs(600);
#[cfg(feature = "fetch")]
/// How long after starting the picture is looked at first.
const PICTURE_SETTLE: Duration = Duration::from_secs(8);
#[cfg(feature = "fetch")]
/// How often the picture's needs and new runs are looked at.
const CHECK_EVERY: Duration = Duration::from_secs(600);
#[cfg(feature = "fetch")]
/// How often operators' views are looked at for tiles they need that aren't held, between the runs' checks; and
/// how long before tiles a view asked for that didn't come are asked for again.
const VIEW_POLL: Duration = Duration::from_secs(15);
#[cfg(feature = "fetch")]
const VIEW_RETRY: Duration = Duration::from_secs(300);
#[cfg(feature = "fetch")]
/// The most tiles fetched for operators' views, on top of the picture's own.
const MAX_VIEW_TILES: usize = 16;
#[cfg(feature = "fetch")]
/// The least reach a disk is drawn with (an asset that says none, a ground robot), and the margin round any.
const LEAST_REACH_M: f64 = 50_000.0;
#[cfg(feature = "fetch")]
const MARGIN_M: f64 = 50_000.0;
#[cfg(feature = "fetch")]
/// Round a zone that says no size.
const ZONE_M: f64 = 20_000.0;
#[cfg(feature = "fetch")]
/// What the world grid carries: wind, height, temperature, cloud, icing and turbulence on the fine grid's levels, up
/// to the jet stream's (200 hPa, about 11.8 km, where the altitude scale ends), and the surface fields, so every
/// layer the map draws (WEATHER_PLAN.md step 2) reads the same zoomed out as over a reach. The derived fields are
/// worked out on the world box first, from what it is fetched with: on the same levels as the fine grid's, as
/// turbulence is the shear between neighbouring levels. On four, its layers were 2–4 km deep instead of 1–1.5 km,
/// the shear in them a third, and the world's turbulence met the fine grid's in a line where one ended.
const COARSE_LEVELS: &[u16] = &[1000, 925, 850, 700, 600, 500, 400, 300, 250, 200];
#[cfg(feature = "fetch")]
const COARSE_FIELDS: &[&str] = &[
    "u", "v", "gh", "t", "cc", "ice", "edr", "u10", "v10", "gust", "t2", "vis", "ceil", "lcc", "mcc", "hcc", "tcc", "prate", "cape",
    "ts", "frz", "dbz", "ctop",
];
#[cfg(feature = "fetch")]
/// What the derived fields are worked out from, fetched with the world grid but not kept in it.
const COARSE_INPUTS: &[&str] = &["rh", "w"];

#[cfg(feature = "fetch")]
/// Whether a source file is a grid source's, by its `shape`.
pub fn is_grid(text: &str) -> bool {
    toml::from_str::<toml::Table>(text)
        .ok()
        .and_then(|t| t.get("shape").and_then(|s| s.as_str()).map(|s| s == "grid"))
        .unwrap_or(false)
}

#[cfg(feature = "fetch")]
/// A tile's place on the lattice: its south-west corner in whole degrees.
type Origin = (i32, i32);

#[cfg(feature = "fetch")]
/// The run held, and what is still to fetch for it.
#[derive(Debug, Clone, Default)]
struct Held {
    run_ms: i64,
    previous_run_ms: i64,
    tiles: Vec<WeatherTile>,
    fields: BTreeSet<String>,
    /// Fine-grid hours that failed and are fetched again.
    pending: BTreeSet<u16>,
    coarse_pending: BTreeSet<u16>,
    state: SourceState,
    error: String,
    fetched_ms: i64,
}

#[cfg(feature = "fetch")]
impl Held {
    fn origins(&self) -> BTreeSet<Origin> {
        self.tiles
            .iter()
            .filter(|t| !t.overview)
            .map(|t| (t.lat0.round() as i32, t.lon0.round() as i32))
            .collect()
    }

    #[allow(dead_code)]
    fn hours(&self) -> BTreeSet<u16> {
        self.tiles
            .iter()
            .filter(|t| !t.overview)
            .flat_map(|t| t.first_hour as u16..=t.last_hour as u16)
            .collect()
    }
}

#[cfg(feature = "fetch")]
/// Fetches one grid source on its schedule, for as long as the gateway runs.
pub async fn keep(node: Arc<Node>, f: WeatherFile) {
    if radar::is_radar(&f.format) {
        return radar::keep(node, f).await;
    }
    // Another node may be fetching it: this one stands by, then carries on from the run that node published.
    crate::sources::lease::turn(&node, &f.id).await;
    tokio::spawn(crate::sources::lease::renew(node.clone(), f.id.clone()));
    let mut held = restore(&node, &f).await;
    if !f.key_env.is_empty() && std::env::var(&f.key_env).map_or(true, |k| k.trim().is_empty()) {
        held.state = SourceState::NeedsKey;
        held.error = format!("Needs an account: set {} on the gateway", f.key_env);
        publish(&node, entity_of(&f.id, source_of(&f, &held))).await;
        return;
    }
    if f.format == "wafs-wifs" {
        held.state = SourceState::Unreachable;
        held.error = "WAFS through WIFS isn't read yet".into();
        publish(&node, entity_of(&f.id, source_of(&f, &held))).await;
        return;
    }
    held.state = if held.run_ms > 0 { SourceState::Ok } else { SourceState::Starting };
    publish(&node, entity_of(&f.id, source_of(&f, &held))).await;
    tracing::info!(source = f.id, model = f.model, "fetching a model's grids");
    // Hear the picture first, so the first run is fetched for where the assets are.
    tokio::time::sleep(PICTURE_SETTLE).await;
    // When each run that wasn't out yet was last tried, so a late run is asked for again only every so often.
    let mut tried: BTreeMap<i64, i64> = BTreeMap::new();
    loop {
        if crate::sources::lease::yields_to(&node, &f.id).await.is_some() {
            // Yielded to another fetcher (a split healed): carry on from what it holds once it stops.
            crate::sources::lease::turn(&node, &f.id).await;
            held = restore(&node, &f).await;
            // Published as its own, which takes the lease: renewing republishes only an entity naming this node.
            publish(&node, entity_of(&f.id, source_of(&f, &held))).await;
        }
        // A newer run another fetcher published while this one was cut off (a laptop standing in, MESH_DATA_PLAN.md
        // step 6): carried on from, never an older one published over it, which every asset would load again; and
        // published as this node's, taking the lease back.
        if newer_elsewhere(&node, &f.id, held.run_ms).await {
            tracing::info!(source = f.id, "a newer run came from another fetcher; carrying on from it");
            held = restore(&node, &f).await;
            publish(&node, entity_of(&f.id, source_of(&f, &held))).await;
        }
        let wanted = wanted(&node, &f).await;
        let now = Node::now_ms();
        let idle = wanted.is_empty() && coarse_hours(&f).is_empty();
        if idle {
            tracing::debug!(source = f.id, "nothing in the picture to fetch weather for yet");
            // A regional source nobody looks at is ready, not fetching: it fetches when its region is in view.
            if held.run_ms == 0 && f.bounds.is_some() && held.state == SourceState::Starting {
                held.state = SourceState::Ok;
                publish(&node, entity_of(&f.id, source_of(&f, &held))).await;
            }
        } else {
            let since = held.run_ms;
            let due: Vec<i64> = latest_runs(&f, now)
                .into_iter()
                .filter(|&r| r > since)
                .filter(|r| tried.get(r).is_none_or(|&t| now - t >= RETRY_RUN.as_millis() as i64))
                .collect();
            for run in due {
                match new_run(&node, &f, run, &wanted, &mut held).await {
                    Ok(()) => break,
                    Err(why) => {
                        tracing::warn!(source = f.id, run = run, why, "model run not fetched; keeping the one held");
                        tried.insert(run, now);
                        held.state = if held.run_ms > 0 { SourceState::Ok } else { SourceState::Unreachable };
                        held.error = why;
                        publish(&node, entity_of(&f.id, source_of(&f, &held))).await;
                    }
                }
            }
            tried.retain(|&r, _| r > held.run_ms);
        }
        if held.run_ms > 0 && !idle {
            let missing: BTreeSet<Origin> = wanted.difference(&held.origins()).copied().collect();
            if !missing.is_empty() {
                tracing::info!(source = f.id, tiles = missing.len(), "the picture needs more tiles; fetching them for the held run");
                let hours = f.steps().unwrap_or_default();
                let _ = fill(&node, &f, held.run_ms, &missing, &hours, &[], &mut held).await;
            }
            if !held.pending.is_empty() || !held.coarse_pending.is_empty() {
                let hours: Vec<u16> = held.pending.iter().copied().collect();
                let coarse: Vec<u16> = held.coarse_pending.iter().copied().collect();
                let origins = held.origins();
                let origins = if origins.is_empty() { wanted.clone() } else { origins };
                if fill(&node, &f, held.run_ms, &origins, &hours, &coarse, &mut held).await.is_ok() && held.pending.is_empty() {
                    held.error.clear();
                }
                publish(&node, entity_of(&f.id, source_of(&f, &held))).await;
            }
        }
        wait_for_views(&node, &f, &mut held).await;
    }
}

#[cfg(feature = "fetch")]
/// Waits for the next check of the runs, meanwhile fetching for the held run the tiles operators look at that
/// aren't held yet (WEATHER_PLAN.md step 2). Only where the server cuts a box: ECMWF's fine grid comes from global
/// fields, a whole run's worth of downloads, so a view beyond its tiles is drawn from its world grid.
async fn wait_for_views(node: &Node, f: &WeatherFile, held: &mut Held) {
    let until = tokio::time::Instant::now() + check_every();
    let mut tried: BTreeMap<Origin, tokio::time::Instant> = BTreeMap::new();
    loop {
        let now = tokio::time::Instant::now();
        if now >= until {
            return;
        }
        tokio::time::sleep(VIEW_POLL.min(until - now)).await;
        if is_ecmwf(f) {
            continue;
        }
        // No run held yet (a regional source no asset is over): the first view over it fetches a run at once.
        if held.run_ms == 0 {
            if !wanted(node, f).await.is_empty() {
                return;
            }
            continue;
        }
        let now = tokio::time::Instant::now();
        tried.retain(|_, at| now.duration_since(*at) < VIEW_RETRY);
        let missing: BTreeSet<Origin> = wanted(node, f)
            .await
            .difference(&held.origins())
            .filter(|o| !tried.contains_key(o))
            .copied()
            .collect();
        if missing.is_empty() {
            continue;
        }
        tracing::info!(source = f.id, tiles = missing.len(), "an operator is looking where no weather is held; fetching it");
        tried.extend(missing.iter().map(|&o| (o, now)));
        let hours = f.steps().unwrap_or_default();
        let _ = fill(node, f, held.run_ms, &missing, &hours, &[], held).await;
        publish(node, entity_of(&f.id, source_of(f, held))).await;
    }
}

#[cfg(feature = "fetch")]
/// `CHECK_EVERY`, or sooner for a check that can't wait ten minutes (`C2_WEATHER_CHECK_S`).
fn check_every() -> Duration {
    std::env::var("C2_WEATHER_CHECK_S")
        .ok()
        .and_then(|s| s.parse().ok())
        .map_or(CHECK_EVERY, Duration::from_secs)
}

#[cfg(feature = "fetch")]
fn is_ecmwf(f: &WeatherFile) -> bool {
    f.format == "ecmwf-open"
}

#[cfg(feature = "fetch")]
/// The hours the world grid is made for: the file's own, or, for ECMWF (whose world fields are fetched anyway),
/// every fine hour.
fn coarse_hours(f: &WeatherFile) -> Vec<u16> {
    match f.overview_steps() {
        Ok(h) if !h.is_empty() => h,
        _ if is_ecmwf(f) => f.steps().unwrap_or_default(),
        _ => Vec::new(),
    }
}

#[cfg(feature = "fetch")]
/// The latest two runs whose files should be complete by now, newest first.
fn latest_runs(f: &WeatherFile, now_ms: i64) -> Vec<i64> {
    let after = f.available_after().map_or(0, |d| d.as_millis() as i64);
    let day = 86_400_000;
    let today = now_ms.div_euclid(day) * day;
    let mut runs: Vec<i64> = [today - day, today]
        .iter()
        .flat_map(|d| f.runs.iter().map(move |&h| d + i64::from(h) * 3_600_000))
        .filter(|&r| r + after <= now_ms)
        .collect();
    runs.sort_unstable_by(|a, b| b.cmp(a));
    runs.truncate(2);
    runs
}

#[cfg(feature = "fetch")]
/// Fetches a new run, and replaces the held one once its near hours are in.
async fn new_run(node: &Node, f: &WeatherFile, run_ms: i64, wanted: &BTreeSet<Origin>, held: &mut Held) -> Result<(), String> {
    let hours = f.steps()?;
    let coarse = coarse_hours(f);
    let mut next = Held {
        run_ms,
        previous_run_ms: held.run_ms,
        state: SourceState::Ok,
        ..Default::default()
    };
    tracing::info!(source = f.id, run = run_ms, tiles = wanted.len(), hours = hours.len(), "fetching a new model run");
    let (near, far): (Vec<u16>, Vec<u16>) = hours.iter().partition(|&&h| h <= NEAR_HOURS);
    let (cnear, cfar): (Vec<u16>, Vec<u16>) = coarse.iter().partition(|&&h| h <= NEAR_HOURS);
    fill(node, f, run_ms, wanted, &near, &cnear, &mut next).await?;
    // Near hours that didn't come are asked for again before the run is given up, so one dropped connection
    // doesn't throw away the hours already in.
    for _ in 0..2 {
        if next.pending.is_empty() && next.coarse_pending.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_secs(30)).await;
        let hours: Vec<u16> = next.pending.iter().copied().collect();
        let coarse: Vec<u16> = next.coarse_pending.iter().copied().collect();
        let _ = fill(node, f, run_ms, wanted, &hours, &coarse, &mut next).await;
    }
    if !next.pending.is_empty() {
        return Err(format!("hours {:?} of the run didn't come", next.pending));
    }
    // The near hours are in: this run is the one held from now.
    *held = next;
    held.fetched_ms = Node::now_ms();
    held.error.clear();
    publish(node, entity_of(&f.id, source_of(f, held))).await;
    let _ = fill(node, f, run_ms, wanted, &far, &cfar, held).await;
    held.previous_run_ms = 0;
    publish(node, entity_of(&f.id, source_of(f, held))).await;
    Ok(())
}

#[cfg(feature = "fetch")]
/// Fetches `hours` for the tiles at `origins` (and `coarse` hours of the world grid), block by block, adding each
/// block's tiles to `held` and publishing as it goes. An hour that fails is left pending; the first hour of a
/// run failing fails it all (the run isn't out yet).
#[allow(clippy::too_many_arguments)]
async fn fill(
    node: &Node,
    f: &WeatherFile,
    run_ms: i64,
    origins: &BTreeSet<Origin>,
    hours: &[u16],
    coarse: &[u16],
    held: &mut Held,
) -> Result<(), String> {
    let boxes = clusters(origins, f.step);
    let coarse_set: BTreeSet<u16> = coarse.iter().copied().collect();
    let mut all: Vec<u16> = hours.iter().chain(coarse).copied().collect();
    // From the hour before now, which the map shows first, to the run's end; the hours already past after.
    let start = u16::try_from(((Node::now_ms() - run_ms) / 3_600_000 - 1).max(0)).unwrap_or(u16::MAX);
    all.sort_unstable_by_key(|&h| (h < start, h));
    all.dedup();
    let fine_set: BTreeSet<u16> = hours.iter().copied().collect();
    let mut fine_block: Vec<(u16, Vec<Layer>)> = Vec::new();
    let mut coarse_block: Vec<(u16, Vec<Layer>)> = Vec::new();
    let mut first = true;
    for (k, &hour) in all.iter().enumerate() {
        let want_fine = fine_set.contains(&hour) && !boxes.is_empty();
        let want_coarse = coarse_set.contains(&hour);
        match fetch_hour(f, run_ms, hour, &boxes, want_fine, want_coarse).await {
            Ok((fine, world)) => {
                held.pending.remove(&hour);
                held.coarse_pending.remove(&hour);
                if want_fine {
                    fine_block.push((hour, fine));
                }
                if want_coarse {
                    coarse_block.push((hour, world));
                }
            }
            Err(why) => {
                if first {
                    return Err(why);
                }
                tracing::warn!(source = f.id, hour, why, "a forecast hour didn't come; it is fetched again later");
                if want_fine {
                    held.pending.insert(hour);
                }
                if want_coarse {
                    held.coarse_pending.insert(hour);
                }
                held.error = format!("+{hour} h: {why}");
            }
        }
        first = false;
        // A block holds hours in order: it ends where the order wraps round to the past ones.
        let last = all.get(k + 1).is_none_or(|&next| next < hour);
        if fine_block.len() == f.block || (last && !fine_block.is_empty()) {
            let block = std::mem::take(&mut fine_block);
            store_fine(node, f, run_ms, origins, &boxes, block, held).await;
            publish(node, entity_of(&f.id, source_of(f, held))).await;
        }
        if coarse_block.len() == COARSE_BLOCK || (last && !coarse_block.is_empty()) {
            let block = std::mem::take(&mut coarse_block);
            store_coarse(node, f, run_ms, block, held).await;
            publish(node, entity_of(&f.id, source_of(f, held))).await;
        }
    }
    held.fetched_ms = Node::now_ms();
    Ok(())
}

#[cfg(feature = "fetch")]
/// One forecast hour: the fine grid over each box, and the world's 1° grid when asked for.
async fn fetch_hour(
    f: &WeatherFile,
    run_ms: i64,
    hour: u16,
    boxes: &[Grid],
    fine: bool,
    coarse: bool,
) -> Result<(Vec<Layer>, Vec<Layer>), String> {
    let mut fine_layers = Vec::new();
    let mut world_layers = Vec::new();
    if f.format == "dafs" {
        if fine {
            fine_layers = dafs::hour(&f.url, run_ms, hour, &f.levels, boxes).await?;
        }
        return Ok((fine_layers, world_layers));
    }
    if f.surface_only() {
        if fine {
            for b in boxes {
                fine_layers.extend(models::surface_hour(&models::surface_url(&f.format, &f.url, run_ms, hour, b), *b).await?);
                tokio::time::sleep(models::SPACING).await;
            }
        }
        return Ok((fine_layers, world_layers));
    }
    if is_ecmwf(f) {
        let world = models::ecmwf_hour(&f.url, run_ms, hour, &f.levels).await?;
        if fine {
            fine_layers = world.clone();
        }
        if coarse {
            world_layers = world;
        }
        return Ok((fine_layers, world_layers));
    }
    if fine {
        for b in boxes {
            let url = models::gfs_url(&f.url, run_ms, hour, &f.levels, Some(b), false);
            fine_layers.extend(models::gfs_hour(&url, &f.levels, *b).await?);
            tokio::time::sleep(models::SPACING).await;
        }
    }
    if coarse && !f.overview_url.is_empty() {
        let levels: Vec<u16> = COARSE_LEVELS.iter().copied().filter(|l| f.levels.contains(l)).collect();
        let url = models::gfs_url(&f.overview_url, run_ms, hour, &levels, None, true);
        let world = coarse_world();
        world_layers = models::gfs_hour(&url, &levels, world)
            .await?
            .into_iter()
            .map(|mut l| {
                // Its levels are the coarse list's; ours are the file's.
                l.level = l.level.and_then(|i| f.levels.iter().position(|&x| x == levels[i]));
                l
            })
            .collect();
        tokio::time::sleep(models::SPACING).await;
    }
    Ok((fine_layers, world_layers))
}

#[cfg(feature = "fetch")]
fn coarse_world() -> Grid {
    Grid::spanning(-90.0, -180.0, 90.0, 179.0, COARSE)
}

#[cfg(feature = "fetch")]
/// Puts each layer of each hour onto a box tile of the file's levels.
fn assemble(f: &WeatherFile, run_ms: i64, grid: &Grid, block: &[(u16, Vec<Layer>)], fields: Option<&[&str]>) -> Tile {
    let hours: Vec<u16> = block.iter().map(|b| b.0).collect();
    let mut t = Tile::new(&f.model, run_ms, (grid.lat0, grid.lon0), (grid.step, grid.step), (grid.nlat, grid.nlon), hours, f.levels.clone());
    for (s, (_, layers)) in block.iter().enumerate() {
        for layer in layers {
            if fields.is_some_and(|keep| !keep.contains(&layer.field)) {
                continue;
            }
            let per_level = layer.level.is_some();
            if c2_wx::per_level(layer.field) != Some(per_level) {
                continue;
            }
            let level = layer.level.unwrap_or(0);
            // Laid out the same as the box (GFS cut to it): copied straight. Otherwise looked up point by point.
            let same = layer.grid == *grid;
            let mut values = std::mem::take(&mut t.field_mut(layer.field).values);
            for i in 0..grid.nlat {
                for j in 0..grid.nlon {
                    let src = if same {
                        Some(i * grid.nlon + j)
                    } else {
                        layer.grid.index_of(grid.lat0 + grid.step * i as f64, grid.lon0 + grid.step * j as f64)
                    };
                    if let Some(k) = src {
                        values[t.index(per_level, s, level, i, j)] = layer.values[k];
                    }
                }
            }
            t.field_mut(layer.field).values = values;
        }
    }
    t
}

#[cfg(feature = "fetch")]
/// The part of a box tile over one lattice square of `size` degrees.
fn cut(boxed: &Tile, grid: &Grid, lat0: f64, lon0: f64, size: f64) -> Tile {
    let n = (size / grid.step).round() as usize + 1;
    let mut t = Tile::new(&boxed.model, boxed.run_ms, (lat0, lon0), (grid.step, grid.step), (n, n), boxed.steps.clone(), boxed.levels.clone());
    for f in &boxed.fields {
        let mut values = vec![f32::NAN; t.len_of(f.per_level)];
        let nlev = if f.per_level { boxed.levels.len() } else { 1 };
        for i in 0..n {
            for j in 0..n {
                let Some(k) = grid.index_of(lat0 + grid.step * i as f64, lon0 + grid.step * j as f64) else {
                    continue;
                };
                let (bi, bj) = (k / grid.nlon, k % grid.nlon);
                for s in 0..boxed.steps.len() {
                    for l in 0..nlev {
                        values[t.index(f.per_level, s, l, i, j)] = boxed.at(f, s, l, bi, bj);
                    }
                }
            }
        }
        t.fields.push(c2_wx::Field {
            name: f.name.clone(),
            unit: f.unit.clone(),
            per_level: f.per_level,
            values,
        });
    }
    t
}

#[cfg(feature = "fetch")]
/// Keeps a block's fine tiles as objects and lists them on the run held.
async fn store_fine(node: &Node, f: &WeatherFile, run_ms: i64, origins: &BTreeSet<Origin>, boxes: &[Grid], block: Vec<(u16, Vec<Layer>)>, held: &mut Held) {
    let (first, last) = (block[0].0, block[block.len() - 1].0);
    for grid in boxes {
        let mut boxed = assemble(f, run_ms, grid, &block, None);
        c2_wx::derive::derive(&mut boxed);
        for &(la, lo) in origins {
            let (lat0, lon0) = (f64::from(la), f64::from(lo));
            if lat0 < grid.lat0 - 1e-9 || lat0 + SIZE > grid.north() + 1e-9 || lon0 < grid.lon0 - 1e-9 || lon0 + SIZE > grid.east() + 1e-9 {
                continue;
            }
            let tile = cut(&boxed, grid, lat0, lon0, SIZE);
            keep_tile(node, f, tile, (lat0, lon0, SIZE), (first, last), false, held).await;
        }
    }
}

#[cfg(feature = "fetch")]
/// Keeps a block of the world's 1° grid as its 90° tiles.
async fn store_coarse(node: &Node, f: &WeatherFile, run_ms: i64, block: Vec<(u16, Vec<Layer>)>, held: &mut Held) {
    let (first, last) = (block[0].0, block[block.len() - 1].0);
    let world = coarse_world();
    let fetched: Vec<&str> = COARSE_FIELDS.iter().chain(COARSE_INPUTS).copied().collect();
    let mut boxed = assemble(f, run_ms, &world, &block, Some(&fetched));
    c2_wx::derive::derive(&mut boxed);
    boxed.fields.retain(|x| COARSE_FIELDS.contains(&x.name.as_str()));
    // Only the coarse levels travel.
    let keep: Vec<usize> = f.levels.iter().enumerate().filter(|(_, l)| COARSE_LEVELS.contains(l)).map(|(i, _)| i).collect();
    boxed = only_levels(&boxed, &keep);
    for lat0 in [-90.0, 0.0] {
        for lon0 in [-180.0, -90.0, 0.0, 90.0] {
            let tile = cut(&boxed, &world, lat0, lon0, COARSE_SIZE);
            keep_tile(node, f, tile, (lat0, lon0, COARSE_SIZE), (first, last), true, held).await;
        }
    }
}

#[cfg(feature = "fetch")]
/// A world grid made again in other blocks (as on other levels): an old block of a square goes once other tiles
/// hold both its ends, not before, so the hours it held are never missing while the rest come in.
fn drop_superseded(tiles: &mut Vec<WeatherTile>, lat0: f64, lon0: f64) {
    let same = |t: &WeatherTile| t.overview && (t.lat0 - lat0).abs() < 1e-9 && (t.lon0 - lon0).abs() < 1e-9;
    let spans: Vec<(u32, u32)> = tiles.iter().filter(|t| same(t)).map(|t| (t.first_hour, t.last_hour)).collect();
    let by_other = |h: u32, own: (u32, u32)| spans.iter().any(|&(a, b)| (a, b) != own && a <= h && h <= b);
    tiles.retain(|t| {
        let own = (t.first_hour, t.last_hour);
        !(same(t) && t.first_hour < t.last_hour && by_other(t.first_hour, own) && by_other(t.last_hour, own))
    });
}

#[cfg(feature = "fetch")]
/// A tile with only some of its levels.
fn only_levels(t: &Tile, keep: &[usize]) -> Tile {
    let mut out = Tile::new(&t.model, t.run_ms, (t.lat0, t.lon0), (t.dlat, t.dlon), (t.nlat, t.nlon), t.steps.clone(), keep.iter().map(|&l| t.levels[l]).collect());
    for f in &t.fields {
        let mut values = vec![f32::NAN; out.len_of(f.per_level)];
        for s in 0..t.steps.len() {
            let levels: Vec<(usize, usize)> = if f.per_level { keep.iter().copied().enumerate().collect() } else { vec![(0, 0)] };
            for (to, from) in levels {
                for i in 0..t.nlat {
                    for j in 0..t.nlon {
                        values[out.index(f.per_level, s, to, i, j)] = t.at(f, s, from, i, j);
                    }
                }
            }
        }
        out.fields.push(c2_wx::Field { name: f.name.clone(), unit: f.unit.clone(), per_level: f.per_level, values });
    }
    out
}

#[cfg(feature = "fetch")]
async fn keep_tile(node: &Node, f: &WeatherFile, tile: Tile, (lat0, lon0, size): (f64, f64, f64), (first, last): (u16, u16), overview: bool, held: &mut Held) {
    for fl in &tile.fields {
        if fl.values.iter().any(|v| v.is_finite()) {
            held.fields.insert(fl.name.clone());
        }
    }
    let bytes = tile.encode();
    match node.put_object(&bytes, TILE).await {
        Ok(id) => {
            // The same square and hours fetched again replaces what was there.
            let same = |t: &WeatherTile| t.overview == overview && (t.lat0 - lat0).abs() < 1e-9 && (t.lon0 - lon0).abs() < 1e-9;
            held.tiles.retain(|t| !(same(t) && t.first_hour == u32::from(first)));
            held.tiles.push(WeatherTile {
                lat0,
                lon0,
                size_deg: size,
                first_hour: first.into(),
                last_hour: last.into(),
                object_id: id,
                bytes: bytes.len() as u32,
                overview,
            });
            if overview {
                drop_superseded(&mut held.tiles, lat0, lon0);
            }
        }
        Err(why) => {
            tracing::warn!(source = f.id, lat0, lon0, first, why, "a weather tile wasn't kept");
            held.error = format!("tile {lat0},{lon0} +{first} h: {why}");
        }
    }
}

#[cfg(feature = "fetch")]
/// The lattice squares the picture needs: a disk round every asset as far as it can reach (at least
/// `LEAST_REACH_M`) plus a margin of a quarter or `MARGIN_M`, whichever is more, the same round its home, round
/// every zone, and the gateway's own scope. Nearest the picture first, at most `max_tiles`.
async fn wanted(node: &Node, f: &WeatherFile) -> BTreeSet<Origin> {
    let mut discs: Vec<(f64, f64, f64)> = Vec::new();
    let mut views: Vec<crate::pb::WeatherBox> = Vec::new();
    {
        let st = node.state.lock().await;
        if let Some(scope) = &st.scope
            && let Some((lat, lon)) = scope.center
        {
            discs.push((lat, lon, scope.km * 1000.0));
        }
        for e in st.store.snapshot() {
            if let Some(w) = &e.weather_wanted {
                views.extend(w.boxes.iter().cloned());
            }
            let template = e.ontology.as_ref().map(|o| o.template);
            if template == Some(Template::Asset as i32) {
                let Some((lat, lon)) = crate::capable::position(&e) else {
                    continue;
                };
                let reach = crate::capable::reach(&e);
                let r = reach.as_ref().map_or(0.0, |r| r.metres).max(LEAST_REACH_M);
                let r = r + (r * 0.25).max(MARGIN_M);
                discs.push((lat, lon, r));
                if let Some(home) = reach.map(|r| r.home) {
                    discs.push((home.0, home.1, r));
                }
            } else if template == Some(Template::Geo as i32) {
                let Some((lat, lon)) = crate::capable::position(&e) else {
                    continue;
                };
                let r = match e.geo_shape.as_ref().and_then(|g| g.shape.as_ref()) {
                    Some(crate::pb::geo_shape::Shape::Circle(c)) => c.radius_m,
                    Some(crate::pb::geo_shape::Shape::Polygon(p)) => p
                        .points
                        .iter()
                        .map(|q| geodesic_m(lat, lon, q.lat_deg, q.lon_deg))
                        .fold(0.0, f64::max),
                    _ => 0.0,
                };
                discs.push((lat, lon, r.max(ZONE_M) + MARGIN_M));
            }
        }
    }
    // A regional source looks only at the squares it has data over.
    let covered = |o: &Origin| f.covers_square(f64::from(o.0), f64::from(o.1), SIZE);
    let mut out = tiles_for(&discs, f.max_tiles, &covered);
    if !is_ecmwf(f) {
        out.extend(tiles_in(&views, MAX_VIEW_TILES, &covered));
    }
    out
}

#[cfg(feature = "fetch")]
/// The squares the boxes cover, nearest each box's centre first, at most `max` in all.
fn tiles_in(boxes: &[crate::pb::WeatherBox], max: usize, keep: &dyn Fn(&Origin) -> bool) -> BTreeSet<Origin> {
    let mut found: BTreeMap<Origin, f64> = BTreeMap::new();
    for b in boxes {
        let width = (b.east - b.west).rem_euclid(360.0);
        let (clat, clon) = ((b.south + b.north) / 2.0, b.west + width / 2.0);
        let mut la = c2_wx::tile_origin(b.south, 0.0, SIZE).0;
        while la < b.north.min(89.999) {
            let mut lo = ((b.west + 180.0) / SIZE).floor() * SIZE - 180.0;
            let mut steps = 0;
            while lo < b.west + width && steps < 72 {
                let origin = (la.round() as i32, c2_wx::wrap_lon(lo).round() as i32);
                // Nearest point of the square to the box's centre: the centre's own square first.
                let d = geodesic_m(clat, clon, clat.clamp(la, la + SIZE), clon.clamp(lo, lo + SIZE));
                let e = found.entry(origin).or_insert(f64::MAX);
                *e = e.min(d);
                lo += SIZE;
                steps += 1;
            }
            la += SIZE;
        }
    }
    let mut list: Vec<(Origin, f64)> = found.into_iter().filter(|(o, _)| keep(o)).collect();
    list.sort_by(|a, b| a.1.total_cmp(&b.1));
    list.truncate(max);
    list.into_iter().map(|(o, _)| o).collect()
}

#[cfg(feature = "fetch")]
/// The squares any disk touches, nearest a disk's centre first, at most `max`.
fn tiles_for(discs: &[(f64, f64, f64)], max: usize, keep: &dyn Fn(&Origin) -> bool) -> BTreeSet<Origin> {
    let mut found: BTreeMap<Origin, f64> = BTreeMap::new();
    for &(lat, lon, r) in discs {
        let dlat = r / 111_000.0;
        let dlon = r / (111_000.0 * lat.to_radians().cos().max(0.05));
        let s = c2_wx::tile_origin(lat - dlat, 0.0, SIZE).0;
        // West unwrapped, so a disk across the dateline walks east over it.
        let w = ((lon - dlon.min(180.0) + 180.0) / SIZE).floor() * SIZE - 180.0;
        let n = (lat + dlat).min(89.999);
        let mut la = s;
        while la <= n {
            let mut steps = 0;
            let mut lo = w;
            while steps < 72 && lo <= lon + dlon.min(180.0) {
                let origin = (la.round() as i32, c2_wx::wrap_lon(lo).round() as i32);
                // Nearest point of the square to the centre.
                let plat = lat.clamp(la, la + SIZE);
                let plon = lon.clamp(lo, lo + SIZE);
                let d = geodesic_m(lat, lon, plat, plon);
                if d <= r {
                    let e = found.entry(origin).or_insert(f64::MAX);
                    *e = e.min(d);
                }
                lo += SIZE;
                steps += 1;
            }
            la += SIZE;
        }
    }
    let mut list: Vec<(Origin, f64)> = found.into_iter().filter(|(o, _)| keep(o)).collect();
    list.sort_by(|a, b| a.1.total_cmp(&b.1));
    list.truncate(max);
    list.into_iter().map(|(o, _)| o).collect()
}

#[cfg(feature = "fetch")]
/// The squares as boxes to fetch: each group of touching squares as the box round it.
fn clusters(origins: &BTreeSet<Origin>, spacing: f64) -> Vec<Grid> {
    let step = SIZE as i32;
    let mut left: BTreeSet<Origin> = origins.clone();
    let mut out = Vec::new();
    while let Some(&start) = left.iter().next() {
        left.remove(&start);
        let mut group = vec![start];
        let mut k = 0;
        while k < group.len() {
            let (la, lo) = group[k];
            for n in [(la + step, lo), (la - step, lo), (la, lo + step), (la, lo - step)] {
                if left.remove(&n) {
                    group.push(n);
                }
            }
            k += 1;
        }
        let s = group.iter().map(|g| g.0).min().expect("one at least");
        let n = group.iter().map(|g| g.0).max().expect("one at least") + step;
        let w = group.iter().map(|g| g.1).min().expect("one at least");
        let e = group.iter().map(|g| g.1).max().expect("one at least") + step;
        out.push(Grid::spanning(s.into(), w.into(), n.into(), e.into(), spacing));
    }
    out
}

#[cfg(feature = "fetch")]
/// The geodesic distance on WGS-84, metres.
fn geodesic_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    crate::capable::distance_m(lat1, lon1, lat2, lon2)
}

#[cfg(feature = "fetch")]
/// What the gateway published last time, so a restart carries on with the run it had.
/// Whether the source's entity holds a newer run than `run_ms`, from another fetcher.
async fn newer_elsewhere(node: &Node, id: &str, run_ms: i64) -> bool {
    let st = node.state.lock().await;
    st.store.get(&crate::sources::source_entity_id(id)).and_then(|e| e.source).is_some_and(|s| {
        s.fetcher != node.node_id && s.weather.as_ref().and_then(|w| w.run_time.as_ref()).is_some_and(|t| crate::sources::ms(t) > run_ms)
    })
}

#[cfg(feature = "fetch")]
async fn restore(node: &Node, f: &WeatherFile) -> Held {
    let held = node.state.lock().await.store.get(&crate::sources::source_entity_id(&f.id));
    let Some(run) = held.and_then(|e| e.source).and_then(|s| s.weather) else {
        return Held::default();
    };
    // What the run was still to fetch when the gateway stopped is fetched now, as hours that failed are: else a run
    // half in stayed half in until the next (the world grid ending at +18 h while the squares round the assets ran
    // on to +120 h, drawn alone as rectangles).
    let (pending, mut coarse_pending) = missing_hours(&run.tiles, &f.steps().unwrap_or_default(), &coarse_hours(f));
    // A world grid an older gateway made, on other levels or without cloud on them, is made again, all of it: its
    // derived fields depend on its levels, and one run must read the same at every hour.
    let want: Vec<u16> = COARSE_LEVELS.iter().copied().filter(|l| f.levels.contains(l)).collect();
    if let Some(t) = run.tiles.iter().find(|t| t.overview && t.first_hour <= t.last_hour) {
        let made = node.local_object(&t.object_id).await.and_then(|(_, b)| c2_wx::Tile::decode(&b).ok());
        if made.is_some_and(|m| !m.levels.is_empty() && (m.levels != want || m.field("cc").is_none())) {
            tracing::info!(source = f.id, "the held world grid is an older gateway's; making it again");
            coarse_pending = coarse_hours(f).into_iter().collect();
        }
    }
    Held {
        run_ms: run.run_time.as_ref().map_or(0, ms),
        tiles: run.tiles,
        fields: run.fields.into_iter().collect(),
        pending,
        coarse_pending,
        state: SourceState::Starting,
        ..Default::default()
    }
}

#[cfg(feature = "fetch")]
/// The hours of a run its tiles don't hold yet: those of the fine grid some held square lacks, and those of the
/// world grid. A tile names only its first and last hour; it holds every hour of the run's steps between them.
fn missing_hours(tiles: &[WeatherTile], hours: &[u16], coarse: &[u16]) -> (BTreeSet<u16>, BTreeSet<u16>) {
    let held_in = |t: &WeatherTile, h: u16| u32::from(h) >= t.first_hour && u32::from(h) <= t.last_hour;
    let mut squares: BTreeMap<(i64, i64), Vec<&WeatherTile>> = BTreeMap::new();
    for t in tiles.iter().filter(|t| !t.overview) {
        squares.entry(((t.lat0 * 1000.0).round() as i64, (t.lon0 * 1000.0).round() as i64)).or_default().push(t);
    }
    let fine = hours
        .iter()
        .copied()
        .filter(|&h| squares.values().any(|ts| !ts.iter().any(|t| held_in(t, h))))
        .collect();
    let world: Vec<&WeatherTile> = tiles.iter().filter(|t| t.overview).collect();
    let coarse = coarse.iter().copied().filter(|&h| !world.iter().any(|t| held_in(t, h))).collect();
    (fine, coarse)
}

#[cfg(feature = "fetch")]
fn source_of(f: &WeatherFile, held: &Held) -> Source {
    let mut steps: Vec<u32> = held.tiles.iter().filter(|t| !t.overview).flat_map(|t| t.first_hour..=t.last_hour).collect();
    steps.sort_unstable();
    steps.dedup();
    // Only the hours really held: a block holds its own, not those between.
    let wanted: BTreeSet<u32> = f.steps().unwrap_or_default().into_iter().map(u32::from).collect();
    steps.retain(|h| wanted.contains(h));
    let gap = f.runs.windows(2).map(|w| w[1].saturating_sub(w[0])).min().unwrap_or(24).max(1);
    Source {
        name: f.name.clone(),
        group: f.group.clone(),
        shape: SourceShape::Grid as i32,
        state: held.state as i32,
        error: held.error.clone(),
        fetched_time: (held.fetched_ms > 0).then(|| timestamp(held.fetched_ms)),
        item_count: held.tiles.len() as u32,
        licence: f.licence.clone(),
        attribution: f.attribution.clone(),
        role: SourceRole::Context as i32,
        layers: Vec::new(),
        every_s: u32::from(gap) * 3600,
        format: f.format.clone(),
        url: f.url.clone(),
        key_env: f.key_env.clone(),
        weather: (held.run_ms > 0).then(|| WeatherRun {
            model: f.model.clone(),
            run_time: Some(timestamp(held.run_ms)),
            step_hours: steps,
            fields: held.fields.iter().cloned().collect(),
            levels_hpa: f.levels.iter().map(|&l| u32::from(l)).collect(),
            bytes: held.tiles.iter().map(|t| u64::from(t.bytes)).sum(),
            steps_pending: held.pending.len() as u32,
            previous_run_time: (held.previous_run_ms > 0).then(|| timestamp(held.previous_run_ms)),
            tiles: held.tiles.clone(),
        }),
        onboard: f.onboard.clone(),
        ..crate::sources::tier::base(f.rules())
    }
}

#[cfg(all(test, feature = "fetch"))]
mod tests {
    use super::*;

    /// Live from NOMADS: `cargo test -p c2-node --lib forecast_radar_live -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn forecast_radar_live() {
        let now = Node::now_ms();
        let run = (now - 6 * 3_600_000).div_euclid(6 * 3_600_000) * 6 * 3_600_000;
        let url = models::gfs_url("https://nomads.ncep.noaa.gov/cgi-bin/filter_gfs_1p00.pl", run, 12, COARSE_LEVELS, None, true);
        let layers = models::gfs_hour(&url, COARSE_LEVELS, coarse_world()).await.unwrap();
        let dbz = layers.iter().find(|l| l.field == "dbz").expect("REFC read as dbz");
        let max = dbz.values.iter().copied().filter(|v| v.is_finite()).fold(f32::MIN, f32::max);
        let wet = dbz.values.iter().filter(|&&v| v > 20.0).count();
        println!("dbz: max {max}, {wet} of {} points over 20 dBZ; {} layers", dbz.values.len(), layers.len());
        assert!(max > 30.0 && max < 80.0 && wet > 100);
        assert_eq!(layers.iter().filter(|l| l.field == "gh").count(), COARSE_LEVELS.len());
        // A world tile of one hour, made as the gateway makes it, fits the object store.
        let f = WeatherFile::parse(include_str!("../../../sources/wx-gfs.toml")).unwrap();
        let levels: Vec<u16> = COARSE_LEVELS.iter().copied().filter(|l| f.levels.contains(l)).collect();
        let layers: Vec<Layer> = layers
            .into_iter()
            .map(|mut l| {
                l.level = l.level.and_then(|i| f.levels.iter().position(|&x| x == levels[i]));
                l
            })
            .collect();
        let world = coarse_world();
        let fetched: Vec<&str> = COARSE_FIELDS.iter().chain(COARSE_INPUTS).copied().collect();
        let block = vec![(12u16, layers); COARSE_BLOCK];
        let mut boxed = assemble(&f, run, &world, &block, Some(&fetched));
        c2_wx::derive::derive(&mut boxed);
        boxed.fields.retain(|x| COARSE_FIELDS.contains(&x.name.as_str()));
        let keep: Vec<usize> = f.levels.iter().enumerate().filter(|(_, l)| COARSE_LEVELS.contains(l)).map(|(i, _)| i).collect();
        let boxed = only_levels(&boxed, &keep);
        for lat0 in [-90.0, 0.0] {
            for lon0 in [-180.0, -90.0, 0.0, 90.0] {
                let n = cut(&boxed, &world, lat0, lon0, COARSE_SIZE).encode().len();
                println!("world tile {lat0},{lon0}: {} KB", n / 1024);
                assert!(n < crate::objects::MAX_OBJECT, "{n}");
            }
        }
    }

    #[test]
    fn an_old_world_block_stays_until_new_tiles_hold_both_its_ends() {
        let tile = |first: u32, last: u32| WeatherTile { lat0: 0.0, lon0: 0.0, size_deg: 90.0, first_hour: first, last_hour: last, object_id: format!("{first}-{last}"), bytes: 0, overview: true };
        let mut tiles = vec![tile(6, 9), tile(12, 15), tile(9, 9)];
        drop_superseded(&mut tiles, 0.0, 0.0);
        assert_eq!(tiles.len(), 3, "hour 6 is held only by the old block");
        tiles.push(tile(6, 6));
        drop_superseded(&mut tiles, 0.0, 0.0);
        let ids: Vec<&str> = tiles.iter().map(|t| t.object_id.as_str()).collect();
        assert_eq!(ids, ["12-15", "9-9", "6-6"]);
    }

    #[test]
    fn a_run_restored_half_in_fetches_the_rest() {
        let tile = |lat0: f64, first: u32, last: u32, overview: bool| WeatherTile { lat0, lon0: 10.0, size_deg: 5.0, first_hour: first, last_hour: last, object_id: String::new(), bytes: 0, overview };
        let tiles = [
            tile(30.0, 0, 9, false),
            tile(30.0, 10, 21, false),
            // A square fetched later, its hours stopped at 12.
            tile(35.0, 0, 12, false),
            tile(-90.0, 0, 9, true),
            tile(-90.0, 12, 18, true),
        ];
        let hours: Vec<u16> = (0..=24).collect();
        let coarse: Vec<u16> = (0..=30).step_by(3).collect();
        let (fine, world) = missing_hours(&tiles, &hours, &coarse);
        assert_eq!(fine, (13..=24).collect::<BTreeSet<u16>>(), "the later square's hours, and those neither holds");
        assert_eq!(world, BTreeSet::from([21, 24, 27, 30]), "hour 12–18 held, 21 on missing");
        // A run all in is missing nothing.
        let (fine, world) = missing_hours(&[tile(30.0, 0, 24, false), tile(-90.0, 0, 30, true)], &hours, &coarse);
        assert!(fine.is_empty() && world.is_empty());
    }

    #[test]
    fn a_reach_disk_takes_the_squares_it_touches_nearest_first() {
        // 31.05° N 7.9° W with 300 km: within the square at 30, -10 and reaching into its neighbours south and east.
        let t = tiles_for(&[(31.05, -7.9, 300_000.0)], 99, &|_| true);
        assert!(t.contains(&(30, -10)));
        assert!(t.contains(&(30, -5)), "2.9° east at 31° N is 276 km");
        assert!(!t.contains(&(35, -10)), "3.95° north is 439 km");
        assert!(t.contains(&(25, -10)), "1.05° south is 117 km");
        assert!(t.contains(&(30, -15)), "its east edge is 2.1° west, 200 km");
        assert!(!t.contains(&(30, -20)), "7.1° west");
        // Capped, nearest first.
        assert_eq!(tiles_for(&[(31.05, -7.9, 150_000.0)], 1, &|_| true), BTreeSet::from([(30, -10)]));
        // Across the dateline.
        let t = tiles_for(&[(-17.0, 179.5, 100_000.0)], 99, &|_| true);
        assert!(t.contains(&(-20, 175)) && t.contains(&(-20, -180)), "{t:?}");
        let t = tiles_for(&[(-17.0, -179.5, 100_000.0)], 99, &|_| true);
        assert!(t.contains(&(-20, 175)) && t.contains(&(-20, -180)), "{t:?}");
    }

    #[test]
    fn a_view_takes_the_squares_it_covers_nearest_its_centre_first() {
        let b = |s, w, n, e| crate::pb::WeatherBox { south: s, west: w, north: n, east: e };
        // A view over Sicily, 36–39° N 12–16° E: the squares at 35 and 10 / 15.
        assert_eq!(tiles_in(&[b(36.0, 12.0, 39.0, 16.0)], 99, &|_| true), BTreeSet::from([(35, 10), (35, 15)]));
        // Across the dateline.
        assert_eq!(tiles_in(&[b(-18.0, 178.0, -16.0, -178.0)], 99, &|_| true), BTreeSet::from([(-20, 175), (-20, -180)]));
        // Capped, the centre's square kept.
        assert_eq!(tiles_in(&[b(32.0, -21.0, 50.0, 0.0)], 1, &|_| true), BTreeSet::from([(40, -15)]));
    }

    #[test]
    fn touching_squares_make_one_box_apart_ones_two() {
        let set = BTreeSet::from([(30, -10), (30, -5), (35, -10), (50, 0)]);
        let mut boxes = clusters(&set, FINE);
        boxes.sort_by(|a, b| a.lat0.total_cmp(&b.lat0));
        assert_eq!(boxes.len(), 2);
        assert_eq!((boxes[0].lat0, boxes[0].lon0, boxes[0].north(), boxes[0].east()), (30.0, -10.0, 40.0, 0.0));
        assert_eq!((boxes[0].nlat, boxes[0].nlon), (41, 41));
        assert_eq!((boxes[1].lat0, boxes[1].north()), (50.0, 55.0));
    }

    #[test]
    fn the_runs_taken_are_the_latest_whose_files_are_out() {
        let f = file::WeatherFile::parse(
            r#"
id = "wx-gfs"
name = "GFS"
group = "Weather"
shape = "grid"
tier = "perishable"
format = "gfs-filter"
model = "GFS"
url = "https://x"
runs = [0, 6, 12, 18]
available_after = "4h"
steps = "0-12"
levels = [1000, 850]
licence = "PD"
attribution = "NOAA"
"#,
        )
        .unwrap();
        let day = 1_793_664_000_000; // 2026-11-03 00:00 UTC
        let h = 3_600_000;
        // At 05:00 the 00Z run is out (4 h after), the 06Z isn't.
        assert_eq!(latest_runs(&f, day + 5 * h), vec![day, day - 6 * h]);
        // At 03:00, yesterday's 18Z.
        assert_eq!(latest_runs(&f, day + 3 * h)[0], day - 6 * h);
    }

    #[test]
    fn a_box_cut_into_squares_keeps_each_value_in_its_place() {
        let grid = Grid::spanning(30.0, -10.0, 35.0, 0.0, FINE);
        let mut boxed = Tile::new("GFS", 0, (30.0, -10.0), (FINE, FINE), (grid.nlat, grid.nlon), vec![0], vec![850]);
        let n = boxed.len_of(false);
        let mut vals = vec![0.0; n];
        for i in 0..grid.nlat {
            for j in 0..grid.nlon {
                vals[i * grid.nlon + j] = (i * 1000 + j) as f32;
            }
        }
        boxed.field_mut("t2").values = vals;
        let east = cut(&boxed, &grid, 30.0, -5.0, SIZE);
        assert_eq!((east.nlat, east.nlon), (21, 21));
        // Its south-west point is the box's column 20.
        assert_eq!(east.field("t2").unwrap().values[0], 20.0);
        assert_eq!(east.field("t2").unwrap().values[east.index(false, 0, 0, 20, 20)], 20_040.0);
    }
}
