//! Terrain heights on board (WEATHER_PLAN.md step 3, TERRAIN_PLAN.md). 0.25° squares, each a `c2-wx` tile, made
//! once for the areas every asset can reach; an asset's node pins the squares over its own (`onboard`).
//!
//! `format = "glo30"` (TERRAIN_PLAN.md): Copernicus GLO-30 from this node's terrain store, made only by a node with
//! one. A square is GLO-30's own posts, copied, never resampled: 901 × 901 at 1″ below 50° (GLO-30's posts are wider
//! apart in longitude further north, and so are the square's). Fields, exact or GLO-30's codes: `elev`, GLO-30's
//! height converted from EGM2008 to our EGM96 (`c2_route::geoid2008::glo30_to_msl`), its height error map
//! `elev_err`, and its editing, filling and water body masks `edm`, `flm`, `wbm`. Nothing is added to a value or
//! taken from it; a post GLO-30 marks as no data (−32767) is missing (NaN). A tile in neither GLO-30's nor GLO-90's
//! tile list is open sea, as GLO-30 has it: height 0 above EGM2008, water body code 1 (ocean), no error or masks. A
//! tile GLO-30 withholds (in GLO-90's list only, `store.rs`) is missing: NaN, never sea.
//!
//! `format = "terrarium"`: the map's old terrain, AWS's Terrarium tiles at zoom 11 resampled to 3″, whole metres,
//! below −50 m read as sea. Kept for tests and for a mesh without a store; the demo doesn't use it.
#![cfg_attr(not(feature = "fetch"), allow(unused_imports, dead_code))]

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[cfg(feature = "fetch")]
use serde::Deserialize;

use c2_wx::Tile;

use crate::node::Node;
#[cfg(feature = "fetch")]
use crate::weather::glo30::{self, Part, PARTS};
#[cfg(feature = "fetch")]
use crate::weather::overview;
#[cfg(feature = "fetch")]
use crate::weather::store::{Region, Store};
use crate::pb::{
    Edition, MapTerrainTile, SheetPart, SignedEdition, Source, SourceRole, SourceShape, SourceState, StoreRegion, TerrainSet,
    TerrainStore, WeatherTile,
};
use crate::sources::{entity_of, publish, source_entity_id, timestamp};

/// The content type of a terrain square.
pub const TERRAIN_TILE: &str = "application/x-c2-terrain";
/// A square's side, degrees.
pub const SQUARE: f64 = 0.25;
#[cfg(feature = "fetch")]
/// Below this a Terrarium height is taken as sea.
const SEA_BELOW_M: f32 = -50.0;
#[cfg(feature = "fetch")]
/// How often the picture is looked at for squares it needs.
const CHECK_EVERY: Duration = Duration::from_secs(60);
#[cfg(feature = "fetch")]
const FETCH_TIMEOUT: Duration = Duration::from_secs(30);
#[cfg(feature = "fetch")]
/// Terrarium tiles kept decoded while squares are made: neighbouring squares share them.
const KEEP_DECODED: usize = 64;

#[cfg(feature = "fetch")]
/// A terrain source's file (`node/sources/terrain.toml`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerrainFile {
    pub id: String,
    pub name: String,
    pub group: String,
    /// "grid".
    pub shape: String,
    /// "glo30" or "terrarium".
    pub format: String,
    /// GLO-30: the bucket's address. Terrarium: the tiles, with {z}, {x} and {y}.
    pub url: String,
    /// The zoom fetched: 11 (76 m a pixel at the equator) for 3″.
    #[serde(default = "default_zoom")]
    pub zoom: u8,
    /// Between two heights, arc seconds.
    #[serde(default = "default_spacing")]
    pub spacing_arcsec: f64,
    /// The most squares made, so a picture spread over the world can't fetch the world.
    #[serde(default = "default_max")]
    pub max_tiles: usize,
    pub licence: String,
    pub attribution: String,
    #[serde(default)]
    pub onboard: Vec<String>,
    /// GLO-30: regions the store holds in full (TERRAIN_PLAN.md step 3).
    #[serde(default)]
    pub held: Vec<Region>,
    /// GLO-30: the map's terrain at zoom 0–8 outside the held regions, Terrarium tiles with {z}, {x} and {y}, fetched
    /// by the store and kept (TERRAIN_PLAN.md step 5). Without it that ground is drawn flat.
    /// A wrong value could put a drone into the ground (DATA_STRATEGY.md section 2): an order whose asset doesn't
    /// hold it along its route asks the operator to confirm (MESH_DATA_PLAN.md step 1).
    #[serde(default)]
    pub critical: bool,
    /// Its tier and the tier's limit (CRITICAL_DATA_PLAN.md step 1): `tier` is required.
    #[serde(default)]
    pub tier: Option<crate::sources::tier::Tier>,
    #[serde(default)]
    pub stale_after: Option<String>,
    #[serde(default)]
    pub max_age: Option<String>,
    #[serde(default)]
    pub backdrop: Option<String>,
}

#[cfg(feature = "fetch")]
fn default_zoom() -> u8 {
    11
}
#[cfg(feature = "fetch")]
fn default_spacing() -> f64 {
    3.0
}
#[cfg(feature = "fetch")]
fn default_max() -> usize {
    4_000
}

#[cfg(feature = "fetch")]
impl TerrainFile {
    /// Its tier's rules (CRITICAL_DATA_PLAN.md step 1), or why the file is refused.
    pub fn rules(&self) -> Result<crate::sources::tier::Rules, String> {
        let keys = crate::sources::tier::TierKeys { tier: self.tier, stale_after: self.stale_after.clone(), max_age: self.max_age.clone() };
        keys.rules(crate::sources::tier::Defaults::default())
    }

    pub fn parse(text: &str) -> Result<TerrainFile, String> {
        let f: TerrainFile = toml::from_str(text).map_err(|e| e.to_string().trim().to_string())?;
        crate::sources::check_onboard(&f.onboard)?;
        f.rules()?;
        if f.shape != "grid" || !(f.format == "terrarium" || f.format == "glo30") {
            return Err("a terrain file is shape = \"grid\", format = \"glo30\" or \"terrarium\"".into());
        }
        if f.format == "glo30" {
            if !f.url.starts_with("http") {
                return Err("url: the GLO-30 bucket's address".into());
            }
            if f.spacing_arcsec != 1.0 {
                return Err("spacing_arcsec: GLO-30's posts are 1″ apart".into());
            }
            for r in &f.held {
                let globe = r.south >= -90.0 && r.north <= 90.0 && r.west >= -180.0 && r.east <= 180.0;
                if !(r.south < r.north && r.west < r.east && globe) {
                    return Err(format!("held: {} is not a box of the globe", r.name));
                }
            }
        } else if !f.url.contains("{z}") || !f.url.contains("{x}") || !f.url.contains("{y}") {
            return Err("url: a tile address with {z}, {x} and {y}".into());
        } else if !f.held.is_empty() {
            return Err("held: only a GLO-30 source holds regions".into());
        }
        if !(1..=15).contains(&f.zoom) {
            return Err("zoom: 1 to 15".into());
        }
        let per = SQUARE * 3600.0 / f.spacing_arcsec;
        if !(1.0..=30.0).contains(&f.spacing_arcsec) || (per - per.round()).abs() > 1e-6 {
            return Err("spacing_arcsec: 1 to 30, dividing 0.25° into whole steps".into());
        }
        Ok(f)
    }

    fn spacing_deg(&self) -> f64 {
        self.spacing_arcsec / 3600.0
    }
}

#[cfg(feature = "fetch")]
/// Whether a source file is a terrain source's.
pub fn is_terrain(text: &str) -> bool {
    toml::from_str::<toml::Table>(text)
        .ok()
        .and_then(|t| t.get("format").and_then(|s| s.as_str()).map(|s| s == "terrarium" || s == "glo30"))
        .unwrap_or(false)
}

#[cfg(feature = "fetch")]
/// Makes the squares the picture needs, for as long as the node runs.
pub async fn keep(node: Arc<Node>, f: TerrainFile) {
    // Rung by the store's filler after each tile, so what the store holds is said as it fills.
    let filled = Arc::new(tokio::sync::Notify::new());
    // GLO-30 comes from a terrain store: a node without one leaves the source to a node with one.
    let store = if f.format == "glo30" {
        let Some(store) = crate::weather::store::of(&node.node_id) else {
            tracing::info!(source = f.id, "no terrain store here: GLO-30's squares are made by a node with one");
            return;
        };
        store.set_base(&f.url);
        store.set_held(f.held.clone());
        // Every store fills its own held regions, whichever node makes the squares.
        tokio::spawn(fill(node.clone(), store.clone(), filled.clone()));
        Some(store)
    } else {
        None
    };
    crate::sources::lease::turn(&node, &f.id).await;
    tokio::spawn(crate::sources::lease::renew(node.clone(), f.id.clone()));
    let mut tiles = restore(&node, &f).await;
    let mut signing = restore_signing(&node, &f).await;
    // The map's terrain zoomed out (step 5), made by the store that makes the squares; rung when its list changes.
    let maps: Option<overview::Made> = match &store {
        Some(store) => {
            let made = Arc::new(std::sync::Mutex::new(restore_maps(&node, &f).await));
            tokio::spawn(overview::keep(node.clone(), store.clone(), f.backdrop.clone(), made.clone(), filled.clone()));
            Some(made)
        }
        None => None,
    };
    let mut state = SourceState::Starting;
    let mut error = String::new();
    let mut fetched_ms = 0;
    say(&node, &f, store.as_ref(), maps.as_ref(), &tiles, state, &error, fetched_ms, &mut signing).await;
    let mut decoded: HashMap<(u32, u32), Arc<Vec<f32>>> = HashMap::new();
    // Rung when some node's map wants squares (`maptiles`): those are made before anything else.
    let viewed = Arc::new(tokio::sync::Notify::new());
    let view_changed = Arc::new(AtomicBool::new(false));
    tokio::spawn(watch_views(node.clone(), viewed.clone(), view_changed.clone()));
    loop {
        crate::sources::lease::turn(&node, &f.id).await;
        view_changed.store(false, Ordering::Relaxed);
        let (reach, in_view) = {
            let st = node.state.lock().await;
            let assets = crate::onboard::assets_held_for(&st, &node.node_id, false);
            let reach = crate::onboard::squares(&crate::onboard::areas(&st, &assets, crate::onboard::TERRAIN), SQUARE, f.max_tiles);
            (reach, crate::weather::maptiles::wanted_in(&st))
        };
        // The map's squares first, newest first (an operator is waiting on them), then the reach's, nearest first.
        let mut missing: Vec<((f64, f64), bool)> = Vec::new();
        for (o, view) in in_view.into_iter().map(|o| (o, true)).chain(reach.into_iter().map(|o| (o, false))) {
            if !tiles.contains_key(&key(o)) && !missing.iter().any(|(m, _)| key(*m) == key(o)) {
                missing.push((o, view));
            }
        }
        // Squares the store can make from what's on disk first, in that order still; then those that wait on a
        // download (a minute or more each), so one far tile doesn't hold up the squares round the assets.
        if let Some(store) = &store {
            missing.sort_by_key(|&((la, lo), _)| !square_on_disk(store, la, lo));
        }
        if !missing.is_empty() {
            tracing::info!(source = f.id, squares = missing.len(), "making terrain squares");
        }
        let mut made = 0;
        let (of, began) = (missing.len(), std::time::Instant::now());
        let mut said = std::time::Instant::now();
        for ((lat0, lon0), view) in missing {
            // A map wants others now: start again with those.
            if view_changed.swap(false, Ordering::Relaxed) {
                break;
            }
            let square = match &store {
                Some(store) => glo30_square(store, lat0, lon0).await,
                None => square(&f, lat0, lon0, &mut decoded).await,
            };
            match square {
                Ok(tile) => {
                    let bytes = tile.encode();
                    match node.put_object(&bytes, TERRAIN_TILE).await {
                        Ok(id) => {
                            tiles.insert(
                                key((lat0, lon0)),
                                WeatherTile { lat0, lon0, size_deg: SQUARE, object_id: id, bytes: bytes.len() as u32, ..Default::default() },
                            );
                            error.clear();
                            state = SourceState::Ok;
                            fetched_ms = Node::now_ms();
                        }
                        Err(why) => {
                            tracing::warn!(source = f.id, lat0, lon0, why, "a terrain square wasn't stored");
                            error = why;
                        }
                    }
                }
                Err(why) => {
                    tracing::warn!(source = f.id, lat0, lon0, why, "a terrain square wasn't made");
                    error = why;
                    if tiles.is_empty() {
                        state = SourceState::Unreachable;
                    }
                }
            }
            made += 1;
            // Said as it fills, so a node can start pinning the first ones, and a map drawing the ones it asked for
            // (every 2 s at most: the source lists every square, and goes to every node).
            if made % 16 == 0 || (view && said.elapsed() >= Duration::from_secs(2)) {
                said = std::time::Instant::now();
                tracing::info!(source = f.id, made, of, secs = began.elapsed().as_secs(), "terrain squares");
                say(&node, &f, store.as_ref(), maps.as_ref(), &tiles, state, &error, fetched_ms, &mut signing).await;
            }
        }
        if state == SourceState::Starting && !tiles.is_empty() {
            state = SourceState::Ok;
        }
        say(&node, &f, store.as_ref(), maps.as_ref(), &tiles, state, &error, fetched_ms, &mut signing).await;
        if view_changed.load(Ordering::Relaxed) {
            continue;
        }
        tokio::select! {
            _ = tokio::time::sleep(check_every()) => {}
            _ = filled.notified() => {}
            _ = viewed.notified() => {}
        }
    }
}

#[cfg(feature = "fetch")]
/// Rings `viewed` and sets `changed` whenever a node's map says which squares it wants.
async fn watch_views(node: Arc<Node>, viewed: Arc<tokio::sync::Notify>, changed: Arc<AtomicBool>) {
    let mut rx = node.events.subscribe();
    loop {
        match rx.recv().await {
            Ok(event) => {
                if let crate::node::Event::Entity(c) = &*event
                    && c.entity.terrain_wanted.is_some()
                {
                    changed.store(true, Ordering::Relaxed);
                    viewed.notify_one();
                }
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
            Err(_) => return,
        }
    }
}

#[cfg(feature = "fetch")]
/// How long the filler waits after a tile that wouldn't come, and once every held region is whole.
const FILL_RETRY: Duration = Duration::from_secs(120);

#[cfg(feature = "fetch")]
/// Downloads the store's held regions in full (TERRAIN_PLAN.md step 3), one tile at a time, nearest this node's
/// assets first; what's on disk is held already, so a restart carries on. A tile squares need now waits for at most
/// the one being fetched (the store fetches one at a time, in turn).
async fn fill(node: Arc<Node>, store: Arc<Store>, filled: Arc<tokio::sync::Notify>) {
    let near_now = || async {
        let st = node.state.lock().await;
        let assets = crate::onboard::assets_held_for(&st, &node.node_id, false);
        crate::onboard::areas(&st, &assets, crate::onboard::TERRAIN).iter().map(|d| (d.lat, d.lon)).collect::<Vec<(f64, f64)>>()
    };
    // Just started, the node hasn't heard its assets yet: up to a minute for them, so the first tile is near them.
    for _ in 0..12 {
        if !near_now().await.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_secs(5)).await;
    }
    loop {
        let near = near_now().await;
        let Some(t) = store.next_missing(&near) else {
            tokio::time::sleep(FILL_RETRY).await;
            continue;
        };
        match store.download(t).await {
            Ok(()) => filled.notify_one(),
            Err(why) => {
                tracing::warn!(tile = glo30::name(t.0, t.1), why, "a held GLO-30 tile didn't come; tried again later");
                tokio::time::sleep(FILL_RETRY).await;
            }
        }
    }
}

#[cfg(feature = "fetch")]
fn check_every() -> Duration {
    std::env::var("C2_WEATHER_CHECK_S")
        .ok()
        .and_then(|s| s.parse().ok())
        .map_or(CHECK_EVERY, Duration::from_secs)
}

#[cfg(feature = "fetch")]
fn key((lat, lon): (f64, f64)) -> (i64, i64) {
    ((lat * 1e4).round() as i64, (c2_wx::wrap_lon(lon) * 1e4).round() as i64)
}

#[cfg(feature = "fetch")]
/// What the last fetcher published, so a restart (or a node taking over) carries on from it: only squares of the same
/// format and spacing (a change of source makes every square again).
async fn restore(node: &Node, f: &TerrainFile) -> BTreeMap<(i64, i64), WeatherTile> {
    let held = node.state.lock().await.store.get(&source_entity_id(&f.id));
    held.and_then(|e| e.source)
        .filter(|s| s.format == f.format)
        .and_then(|s| s.terrain)
        .filter(|t| (t.spacing_deg - f.spacing_deg()).abs() < 1e-12)
        .map(|t| t.tiles.into_iter().map(|t| (key((t.lat0, t.lon0)), t)).collect())
        .unwrap_or_default()
}

#[cfg(feature = "fetch")]
/// Where the terrain's edition stands (CRITICAL_DATA_PLAN.md step 2): the last one this node signed, its revision,
/// and how many squares it lists, so a new one is signed only when squares are added.
#[derive(Default)]
struct Signing {
    revision: u32,
    signed: Option<SignedEdition>,
    squares: usize,
    /// Why this node can't sign one: then it publishes no squares.
    refused: Option<String>,
    /// The edition before (CRITICAL_DATA_PLAN.md step 4), published beside the newest while that isn't in effect yet
    /// or is of another version, so a node keeps using it until it holds the new one whole.
    previous: Option<SignedEdition>,
}

#[cfg(feature = "fetch")]
impl Signing {
    /// The editions published: the newest, and the one before while it is still needed.
    fn editions(&self) -> Vec<SignedEdition> {
        let Some(signed) = &self.signed else { return Vec::new() };
        let mut out = vec![signed.clone()];
        if let (Some(prev), Some(new)) = (&self.previous, crate::editions::read(signed))
            && let Some(old) = crate::editions::read(prev)
            && (old.version != new.version || !crate::editions::effective(&new, Node::now_ms()))
        {
            out.push(prev.clone());
        }
        out
    }
}

#[cfg(feature = "fetch")]
/// A test-only delay before a new edition takes effect (CRITICAL_DATA_PLAN.md step 4: no cycled source exists yet, so
/// switching at `effective_from` is tested on terrain).
fn effective_in() -> Option<i64> {
    std::env::var("C2_EDITION_EFFECTIVE_IN_S").ok().and_then(|s| s.parse::<i64>().ok()).filter(|s| *s > 0).map(|s| s * 1000)
}

/// Our conversion of the publisher's data: a change of how squares are made is a new version. GLO-30's bucket names
/// no release (its files are dated 2022-05); the inputs' checksums pin the files exactly.
pub const CONVERSION: &str = "EGM96 v1";

#[cfg(feature = "fetch")]
fn version_of(f: &TerrainFile) -> String {
    match f.format.as_str() {
        "glo30" => format!("GLO-30 · {CONVERSION}"),
        _ => format!("Terrarium · {CONVERSION}"),
    }
}

#[cfg(feature = "fetch")]
/// The edition this node signed last, if it is the one held: a restart carries on from its revision.
async fn restore_signing(node: &Node, f: &TerrainFile) -> Signing {
    let held = node.state.lock().await.store.get(&source_entity_id(&f.id));
    let Some(signed) = held.and_then(|e| e.source).and_then(|s| s.editions.into_iter().next()) else {
        return Signing::default();
    };
    match crate::editions::read(&signed) {
        Some(e) if e.made_by == node.node_id && e.version == version_of(f) => Signing {
            revision: e.revision,
            squares: e.sheets.iter().map(|s| s.parts as usize).sum(),
            signed: Some(signed),
            refused: None,
            previous: None,
        },
        // Of another version (how squares are made changed) or another maker: kept beside the new one.
        Some(_) => Signing { previous: Some(signed), ..Signing::default() },
        None => Signing::default(),
    }
}

#[cfg(feature = "fetch")]
/// Signs a new revision of the edition if squares were added since the last: every square in its 5° sheet, each
/// sheet stored as an object, and the publisher's files it was made from.
async fn sign(node: &Node, f: &TerrainFile, store: Option<&Arc<Store>>, tiles: &BTreeMap<(i64, i64), WeatherTile>, s: &mut Signing) {
    if s.signed.is_some() && s.squares == tiles.len() {
        return;
    }
    let Some(identity) = node.identity.get() else {
        s.refused = (!tiles.is_empty()).then(|| "Not on a mesh yet: nothing to sign its terrain with".into());
        return;
    };
    if !crate::editions::may_sign(identity, &f.id) {
        s.refused = Some(format!(
            "{} hasn't the data right for {}, so its terrain isn't published (c2-node pki --node {}:gateway:data/{})",
            node.node_id, f.id, node.node_id, f.id
        ));
        return;
    }
    s.refused = None;
    if tiles.is_empty() {
        return;
    }
    let parts = tiles.values().map(|t| SheetPart { lat0: t.lat0, lon0: t.lon0, size_deg: t.size_deg, object_id: t.object_id.clone() });
    let mut sheets = Vec::new();
    for (corner, list) in crate::editions::sheets(parts) {
        use prost::Message as _;
        match node.put_object(&list.encode_to_vec(), crate::editions::EDITION_SHEET).await {
            Ok(id) => sheets.push(crate::editions::sheet(corner, &list, id)),
            Err(why) => {
                tracing::warn!(source = f.id, why, "an edition sheet wasn't stored; signed later");
                return;
            }
        }
    }
    let inputs = match store {
        Some(store) => {
            let mut raw: Vec<(i32, i32)> = tiles.values().map(|t| (t.lat0.floor() as i32, t.lon0.floor() as i32)).collect();
            raw.sort_unstable();
            raw.dedup();
            let store = store.clone();
            tokio::task::spawn_blocking(move || store.inputs(&raw)).await.unwrap_or_default()
        }
        None => vec![f.url.clone()],
    };
    s.revision += 1;
    let made = Node::now_ms();
    // The edition in force before, kept beside this one while it is needed (`Signing::editions`).
    if let Some(prior) = s.signed.take() {
        let keep = crate::editions::read(&prior).is_some_and(|p| crate::editions::effective(&p, made));
        if keep || s.previous.is_none() {
            s.previous = Some(prior);
        }
    }
    let edition = Edition {
        source_id: source_entity_id(&f.id),
        version: version_of(f),
        revision: s.revision,
        made_time: Some(timestamp(made)),
        effective_from: effective_in().map(|d| timestamp(made + d)),
        vertical: "EGM96 m".into(),
        licence: f.licence.clone(),
        inputs,
        sheets,
        ..Default::default()
    };
    s.signed = Some(crate::editions::sign(identity, &node.node_id, edition));
    s.squares = tiles.len();
    tracing::info!(source = f.id, revision = s.revision, squares = s.squares, "terrain edition signed");
}

#[cfg(feature = "fetch")]
/// Signs what is new, then publishes the source as it stands.
#[allow(clippy::too_many_arguments)]
async fn say(
    node: &Node,
    f: &TerrainFile,
    store: Option<&Arc<Store>>,
    maps: Option<&overview::Made>,
    tiles: &BTreeMap<(i64, i64), WeatherTile>,
    state: SourceState,
    error: &str,
    fetched_ms: i64,
    signing: &mut Signing,
) {
    sign(node, f, store, tiles, signing).await;
    let mut source = source_of(f, store.map(|s| &**s), maps, tiles, state, error, fetched_ms);
    match &signing.refused {
        // Nothing unsigned goes out: no squares, and why.
        Some(why) => {
            if let Some(t) = source.terrain.as_mut() {
                t.tiles.clear();
            }
            source.item_count = 0;
            source.state = SourceState::Refused as i32;
            source.error = why.clone();
        }
        None => source.editions = signing.editions(),
    }
    publish(node, entity_of(&f.id, source)).await;
}

#[cfg(feature = "fetch")]
/// The map tiles the last fetcher published, made the same way (`overview::VERSION`).
async fn restore_maps(node: &Node, f: &TerrainFile) -> BTreeMap<(u8, u32, u32), MapTerrainTile> {
    let held = node.state.lock().await.store.get(&source_entity_id(&f.id));
    held.and_then(|e| e.source)
        .and_then(|s| s.terrain)
        .filter(|t| t.map_version == overview::VERSION)
        .map(|t| t.map_tiles.into_iter().map(|m| ((m.z as u8, m.x, m.y), m)).collect())
        .unwrap_or_default()
}

#[cfg(feature = "fetch")]
fn source_of(
    f: &TerrainFile,
    store: Option<&Store>,
    maps: Option<&overview::Made>,
    tiles: &BTreeMap<(i64, i64), WeatherTile>,
    state: SourceState,
    error: &str,
    fetched_ms: i64,
) -> Source {
    Source {
        name: f.name.clone(),
        group: f.group.clone(),
        shape: SourceShape::Grid as i32,
        state: state as i32,
        error: error.to_string(),
        fetched_time: (fetched_ms > 0).then(|| timestamp(fetched_ms)),
        item_count: tiles.len() as u32,
        licence: f.licence.clone(),
        attribution: f.attribution.clone(),
        role: SourceRole::Context as i32,
        format: f.format.clone(),
        url: f.url.clone(),
        onboard: f.onboard.clone(),
        terrain: Some(TerrainSet {
            spacing_deg: f.spacing_deg(),
            bytes: tiles.values().map(|t| u64::from(t.bytes)).sum(),
            tiles: tiles.values().cloned().collect(),
            store: store.map(|s| {
                let (regions, other_tiles, other_bytes) = s.account();
                TerrainStore {
                    regions: regions.into_iter().map(|(name, held, wanted, bytes)| StoreRegion { name, held, wanted, bytes }).collect(),
                    other_tiles,
                    other_bytes,
                    cap_bytes: 0,
                }
            }),
            map_tiles: maps.map(|m| m.lock().expect("map tiles").values().cloned().collect()).unwrap_or_default(),
            map_version: if maps.is_some() { overview::VERSION } else { 0 },
        }),
        critical: f.critical,
        ..crate::sources::tier::base(f.rules())
    }
}

#[cfg(feature = "fetch")]
/// GLO-30's no-data value.
const NO_DATA: f32 = -32767.0;

/// GLO-30's posts per degree of longitude in a tile, by the latitude of its south edge (the product handbook's bands;
/// a tile read whose width differs is refused).
pub fn glo30_width(tile_lat: i32) -> u32 {
    match tile_lat {
        -50..=49 => 3600,
        -60..=-51 | 50..=59 => 2400,
        -70..=-61 | 60..=69 => 1800,
        -80..=-71 | 70..=79 => 1200,
        -85..=-81 | 80..=84 => 720,
        _ => 360,
    }
}

#[cfg(feature = "fetch")]
/// Where a post is: its tile's south-west corner, its row from the tile's north edge, and its column from the west
/// edge (None if it isn't on that tile's posts: a square's edge row from a band of another width). In arc seconds:
/// `la` whole, `lo` a multiple of the square's own spacing.
fn post_of(la: i64, lo: f64) -> ((i32, i32), usize, Option<usize>) {
    let tlat = ((la + 3599).div_euclid(3600) - 1) as i32;
    let tlon = (lo / 3600.0).floor() as i32;
    let row = (i64::from(tlat + 1) * 3600 - la) as usize;
    let col = (lo - f64::from(tlon) * 3600.0) * f64::from(glo30_width(tlat)) / 3600.0;
    let on = (col - col.round()).abs() < 1e-6;
    ((tlat, (tlon + 180).rem_euclid(360) - 180), row, on.then_some(col.round() as usize))
}

#[cfg(feature = "fetch")]
/// One square of GLO-30's own posts from the store (see the module's comment). Its south row and east column are the
/// neighbouring tiles' first ones when they fall on a whole degree.
/// A square's posts: (south row and west column in arc seconds, its rows, its columns, the spacing across in arc
/// seconds), and the GLO-30 tiles its corners lie in (its edge rows and columns may come from a neighbour).
fn square_posts(lat0: f64, lon0: f64) -> ((i64, f64, usize, usize, f64), Vec<(i32, i32)>) {
    let la0 = (lat0 * 3600.0).round() as i64;
    let lo0 = (lon0 * 3600.0).round() as f64;
    let side = (SQUARE * 3600.0).round() as i64;
    // The square's own spacing is its inside's: the tile holding its middle.
    let width = glo30_width(((la0 + side / 2).div_euclid(3600)) as i32);
    let step = 3600.0 / f64::from(width);
    let (nlat, nlon) = (side as usize + 1, (side as f64 / step).round() as usize + 1);
    let mut tiles = Vec::new();
    for la in [la0, la0 + side] {
        for lo in [lo0, lo0 + (nlon - 1) as f64 * step] {
            let t = post_of(la, lo).0;
            if !tiles.contains(&t) {
                tiles.push(t);
            }
        }
    }
    ((la0, lo0, nlat, nlon, step), tiles)
}

#[cfg(feature = "fetch")]
/// Whether the store can make this square without downloading.
fn square_on_disk(store: &Store, lat0: f64, lon0: f64) -> bool {
    square_posts(lat0, lon0).1.into_iter().all(|t| store.has(t))
}

#[cfg(feature = "fetch")]
pub async fn glo30_square(store: &Store, lat0: f64, lon0: f64) -> Result<Tile, String> {
    let ((la0, lo0, nlat, nlon, step), corners) = square_posts(lat0, lon0);
    let mut tiles: HashMap<(i32, i32), Option<Arc<crate::weather::store::Tile>>> = HashMap::new();
    for t in corners {
        // A tile GLO-30 withholds isn't in `tiles`: its posts stay NaN, no data, never sea.
        store.download(t).await?;
        if store.is_withheld(t) {
            continue;
        }
        let tile = store.get(t).await?;
        if let Some(tile) = &tile {
            let w = tile.layer(Part::Dem).width as u32;
            if w != glo30_width(t.0) {
                return Err(format!("GLO-30 {}: {w} posts across, not {}", glo30::name(t.0, t.1), glo30_width(t.0)));
            }
        }
        tiles.insert(t, tile);
    }
    tokio::task::spawn_blocking(move || {
        let mut out = Tile::new(c2_wx::TERRAIN, 0, (lat0, lon0), (1.0 / 3600.0, step / 3600.0), (nlat, nlon), vec![0], Vec::new());
        let n = nlat * nlon;
        let mut fields: Vec<Vec<f32>> = PARTS.iter().map(|_| vec![f32::NAN; n]).collect();
        for i in 0..nlat {
            let la = la0 + i as i64;
            let lat = la as f64 / 3600.0;
            for j in 0..nlon {
                let lo = lo0 + j as f64 * step;
                let lon = lo / 3600.0;
                let (t, row, col) = post_of(la, lo);
                let k = i * nlon + j;
                // Off the neighbour's posts (a band edge): not held rather than made up.
                let Some(col) = col else { continue };
                match tiles.get(&t) {
                    // Withheld: no heights published. Left NaN, which every reader takes as not held.
                    None => {}
                    Some(Some(tile)) => {
                        for (f, p) in fields.iter_mut().zip(PARTS) {
                            let r = tile.layer(p);
                            if row >= r.height || col >= r.width {
                                continue;
                            }
                            let v = r.at(row, col);
                            f[k] = match p {
                                Part::Dem if v == NO_DATA || v.is_nan() => f32::NAN,
                                Part::Dem => c2_route::geoid2008::glo30_to_msl(lat, lon, f64::from(v)).map_or(f32::NAN, |h| h as f32),
                                Part::Hem if v == NO_DATA => f32::NAN,
                                _ => v,
                            };
                        }
                    }
                    // In neither tile list: open sea, as GLO-30 has it.
                    Some(None) => {
                        fields[0][k] = c2_route::geoid2008::glo30_to_msl(lat, lon, 0.0).map_or(f32::NAN, |h| h as f32);
                        fields[4][k] = 1.0;
                    }
                }
            }
        }
        for (f, p) in fields.into_iter().zip(PARTS) {
            out.field_mut(p.field()).values = f;
        }
        out
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(feature = "fetch")]
/// Web Mercator: a point's pixel at zoom `z`, 256 pixels a tile.
fn pixel(lat: f64, lon: f64, z: u8) -> (f64, f64) {
    let n = 256.0 * f64::from(1u32 << z);
    let lat = lat.clamp(-85.0511, 85.0511).to_radians();
    let x = (lon + 180.0) / 360.0 * n;
    let y = (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / std::f64::consts::PI) / 2.0 * n;
    (x, y)
}

#[cfg(feature = "fetch")]
/// One square, from the Terrarium tiles under it.
async fn square(f: &TerrainFile, lat0: f64, lon0: f64, decoded: &mut HashMap<(u32, u32), Arc<Vec<f32>>>) -> Result<Tile, String> {
    let sp = f.spacing_deg();
    let n = (SQUARE / sp).round() as usize + 1;
    let z = f.zoom;
    let tiles_across = 1u32 << z;
    let mut t = Tile::new(c2_wx::TERRAIN, 0, (lat0, lon0), (sp, sp), (n, n), vec![0], Vec::new());
    let mut values = vec![f32::NAN; n * n];
    for i in 0..n {
        let lat = lat0 + sp * i as f64;
        for j in 0..n {
            let lon = c2_wx::wrap_lon(lon0 + sp * j as f64);
            let (px, py) = pixel(lat, lon, z);
            // Bilinear between the four pixel centres round the point, each from the tile holding it.
            let (fx, fy) = (px - 0.5, py - 0.5);
            let (x0, y0) = (fx.floor(), fy.floor());
            let (dx, dy) = (fx - x0, fy - y0);
            let mut sum = 0.0;
            for (ox, oy, w) in [(0.0, 0.0, (1.0 - dx) * (1.0 - dy)), (1.0, 0.0, dx * (1.0 - dy)), (0.0, 1.0, (1.0 - dx) * dy), (1.0, 1.0, dx * dy)] {
                let gx = ((x0 + ox) as i64).rem_euclid(i64::from(tiles_across) * 256) as u32;
                let gy = ((y0 + oy) as i64).clamp(0, i64::from(tiles_across) * 256 - 1) as u32;
                let heights = heights(f, z, gx / 256, gy / 256, decoded).await?;
                sum += f64::from(heights[(gy % 256) as usize * 256 + (gx % 256) as usize]) * w;
            }
            values[i * n + j] = sum as f32;
        }
    }
    t.field_mut("elev").values = values;
    Ok(t)
}

#[cfg(feature = "fetch")]
/// A Terrarium tile's heights, 256 × 256, sea as 0.
async fn heights(f: &TerrainFile, z: u8, x: u32, y: u32, decoded: &mut HashMap<(u32, u32), Arc<Vec<f32>>>) -> Result<Arc<Vec<f32>>, String> {
    if let Some(h) = decoded.get(&(x, y)) {
        return Ok(h.clone());
    }
    let url = f.url.replace("{z}", &z.to_string()).replace("{x}", &x.to_string()).replace("{y}", &y.to_string());
    let req = crate::sources::http::Request { url: &url, form: None, timeout: FETCH_TIMEOUT, max_bytes: 2 * 1024 * 1024, range: None };
    let body = crate::sources::http::fetch(&req).await.map_err(|e| format!("terrain {z}/{x}/{y}: {e}"))?;
    let h = Arc::new(decode_terrarium(&body)?);
    if decoded.len() >= KEEP_DECODED {
        decoded.clear();
    }
    decoded.insert((x, y), h.clone());
    Ok(h)
}

#[cfg(feature = "fetch")]
/// Terrarium's encoding: height = R × 256 + G + B / 256 − 32768 metres; below `SEA_BELOW_M` read as sea.
pub fn decode_terrarium(png_bytes: &[u8]) -> Result<Vec<f32>, String> {
    Ok(decode_terrarium_raw(png_bytes)?.into_iter().map(|h| if h < SEA_BELOW_M { 0.0 } else { h }).collect())
}

#[cfg(feature = "fetch")]
/// A Terrarium tile's heights as encoded, 256 × 256, rows north first.
pub fn decode_terrarium_raw(png_bytes: &[u8]) -> Result<Vec<f32>, String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().map_err(|e| format!("terrain tile: {e}"))?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| format!("terrain tile: {e}"))?;
    let step = match (info.color_type, info.bit_depth) {
        (png::ColorType::Rgba, png::BitDepth::Eight) => 4,
        (png::ColorType::Rgb, png::BitDepth::Eight) => 3,
        other => return Err(format!("terrain tile: {other:?} pixels")),
    };
    if info.width != 256 || info.height != 256 {
        return Err(format!("terrain tile: {}×{}, not 256×256", info.width, info.height));
    }
    Ok((0..256 * 256)
        .map(|k| {
            let p = &buf[k * step..k * step + 3];
            f32::from(p[0]) * 256.0 + f32::from(p[1]) + f32::from(p[2]) / 256.0 - 32768.0
        })
        .collect())
}

#[cfg(all(test, feature = "fetch"))]
mod tests {
    use super::*;

    fn png_of(heights: impl Fn(usize, usize) -> f32) -> Vec<u8> {
        let mut out = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut out, 256, 256);
            enc.set_color(png::ColorType::Rgb);
            enc.set_depth(png::BitDepth::Eight);
            let mut w = enc.write_header().unwrap();
            let mut data = Vec::with_capacity(256 * 256 * 3);
            for y in 0..256 {
                for x in 0..256 {
                    let v = heights(x, y) + 32768.0;
                    data.extend([(v / 256.0).floor() as u8, (v % 256.0).floor() as u8, ((v.fract()) * 256.0) as u8]);
                }
            }
            w.write_image_data(&data).unwrap();
        }
        out
    }

    #[test]
    fn terrarium_heights_are_read_and_the_sea_is_level() {
        let png = png_of(|x, _| if x < 128 { 1234.5 } else { -4000.0 });
        let h = decode_terrarium(&png).unwrap();
        assert!((h[0] - 1234.5).abs() < 0.01, "{}", h[0]);
        assert_eq!(h[200], 0.0, "the sea floor reads as the sea");
    }

    #[test]
    fn a_pixel_is_where_web_mercator_puts_it() {
        let (x, y) = pixel(0.0, 0.0, 1);
        assert_eq!((x, y), (256.0, 256.0));
        let (x, _) = pixel(31.05, -7.9, 11);
        assert!((x - 256.0 * 2048.0 * (172.1 / 360.0)).abs() < 1e-6);
    }

    #[test]
    fn a_file_is_checked() {
        let ok = r#"
id = "terrain"
name = "Terrain"
group = "Terrain"
shape = "grid"
tier = "static"
format = "terrarium"
url = "https://x/{z}/{x}/{y}.png"
licence = "x"
attribution = "x"
onboard = ["asset", "operator"]
"#;
        assert!(TerrainFile::parse(ok).is_ok());
        assert!(TerrainFile::parse(&ok.replace("3.0", "7")).is_ok());
        assert!(TerrainFile::parse(&ok.replace("{y}", "y")).is_err());
        assert!(TerrainFile::parse(&ok.replace("\"asset\", ", "\"pilot\", ")).is_err());
        assert!(is_terrain(ok));
        let glo30 = r#"
id = "terrain"
name = "Terrain"
group = "Terrain"
shape = "grid"
tier = "static"
format = "glo30"
url = "https://copernicus-dem-30m.s3.amazonaws.com/"
spacing_arcsec = 1.0
licence = "x"
attribution = "x"
onboard = ["asset", "operator"]
held = [{ name = "Morocco and Algeria", south = 19.0, north = 37.0, west = -17.5, east = 12.0 }]
"#;
        let f = TerrainFile::parse(glo30).unwrap();
        assert_eq!(f.held.len(), 1);
        assert!(is_terrain(glo30));
        assert!(TerrainFile::parse(&glo30.replace("1.0\n", "3.0\n")).unwrap_err().contains("1″"));
        assert!(TerrainFile::parse(&glo30.replace("north = 37.0", "north = 17.0")).is_err());
        assert!(TerrainFile::parse(&ok.replace("onboard = [", "held = [{ name = \"x\", south = 1.0, north = 2.0, west = 1.0, east = 2.0 }]\nonboard = [")).is_err());
    }

    #[test]
    fn a_post_is_found_in_its_tile() {
        // N31 W008 holds latitudes (31, 32] and longitudes [−8, −7): its first post is 32°N 8°W.
        assert_eq!(post_of(32 * 3600, -8.0 * 3600.0), ((31, -8), 0, Some(0)));
        assert_eq!(post_of(31 * 3600 + 1, -8.0 * 3600.0 + 1.0), ((31, -8), 3599, Some(1)));
        // 31°N on the dot is the next tile south's first row; −7° the next tile east's first column.
        assert_eq!(post_of(31 * 3600, -7.0 * 3600.0), ((30, -7), 0, Some(0)));
        // South of the equator and east of the antimeridian.
        assert_eq!(post_of(-3600 / 2, 179.5 * 3600.0), ((-1, 179), 1800, Some(1800)));
        assert_eq!(post_of(10 * 3600, 180.0 * 3600.0).0, (9, -180));
        // Past 50°N posts are 1.5″ apart in longitude: a 1″ position between them is not a post.
        assert_eq!(post_of(51 * 3600, 3.0).2, Some(2));
        assert_eq!(post_of(51 * 3600, 1.0).2, None);
        assert_eq!(glo30_width(31), 3600);
        assert_eq!(glo30_width(-51), 2400);
    }
}
