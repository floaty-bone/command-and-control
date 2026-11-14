//! The map's terrain from this node (TERRAIN_PLAN.md steps 4 and 5): `GET /terrain/{z}/{x}/{y}.png`, Web Mercator
//! tiles at zoom 0 to 14 in the Terrarium encoding the browser decodes (height = R·256 + G + B/256 − 32768, steps of
//! 1/256 m). The browser asks nothing else for terrain, so with the internet cut the map draws as before.
//!
//! Zoom 9 to 14 are made here from the same terrain squares the planner reads, so the map draws the ground the
//! planner decides on. Zoom 0 to 8 are the terrain store's (`overview`): GLO-30 over its held regions, Mapzen's kept
//! backdrop elsewhere; this node serves the store's object, and asks for one it hasn't made.
//!
//! The sea is drawn from GLO-30's water mask: a pixel whose nearest post GLO-30 marks as ocean is exactly 0 m, and
//! land between −5 m and 1 m is drawn at 1 m, so the map's ground shader (flat 0 m is sea) tells them apart. Only on
//! the map: the squares keep their heights.
//!
//! A tile is 256 × 256 heights, its edges shared with its neighbours': pixel `p` of a row is `p / 255` of the way
//! across the tile, in Mercator, so pixel 255 of one tile and pixel 0 of the next are the same place. Each height is
//! `Square::ground` there, the planner's own reading between GLO-30's posts.
//!
//! A tile over squares the node can't see yet answers 503: the squares are remembered (`terrainview-<node>`, at most
//! `MAX_WANTED`, for a quarter of an hour) and a terrain store makes them before anything else; the browser asks
//! again. A tile with no terrain source at all, or whose squares can't be fetched (the store unreachable), answers
//! 404, and the browser draws Mapzen's there.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, LazyLock, Mutex};

use crate::node::Node;
use crate::pb::{Aliases, Entity, MapTileKey, TerrainWanted, WeatherBox, WeatherTile};
use crate::sources::{publish, timestamp};
use crate::weather::terrain::SQUARE;

/// The zooms made here from squares: below 9 a tile spans too many squares to be worth making (the store makes those),
/// past 14 a pixel is finer than GLO-30's posts by four times over.
pub const ZOOMS: std::ops::RangeInclusive<u8> = 9..=14;
/// Water body masks of squares kept for the map, the most recently used last.
const KEEP_WATER: usize = 64;
const SIZE: usize = 256;
/// How long a wanted square counts, and how many are kept: the oldest go first.
const WANTED_LIFE_MS: i64 = 15 * 60_000;
const MAX_WANTED: usize = 400;
/// The entity is republished at least this often while squares are wanted, so it doesn't expire under a view.
const REPUBLISH_MS: i64 = 5 * 60_000;

/// Why a tile isn't served.
#[derive(Debug, PartialEq)]
pub enum NoTile {
    /// No terrain here, nor any to be had: 404.
    None,
    /// Its squares are being made: 503, ask again.
    Wait,
}

/// What each node's map wants (keyed by node, so a test mesh in one process keeps them apart): squares, by square, with
/// its corner and when last asked for; map tiles at zoom 0–8 and when last asked for; when the entity was last
/// published.
#[derive(Default)]
struct WantedHere {
    squares: BTreeMap<(i64, i64), (f64, f64, i64)>,
    tiles: BTreeMap<(u8, u32, u32), i64>,
    published: i64,
}
type Wanted = HashMap<String, WantedHere>;
static WANTED: LazyLock<Mutex<Wanted>> = LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn entity_id(node_id: &str) -> String {
    format!("terrainview-{node_id}")
}

/// A square's key: its south-west corner in whole squares.
fn key(lat: f64, lon: f64) -> (i64, i64) {
    ((lat / SQUARE).floor() as i64, (c2_wx::wrap_lon(lon) / SQUARE).floor() as i64)
}

/// Tile `x`, `y` at zoom `z`: pixel (row, col)'s latitude and longitude.
fn pixel(z: u8, x: u32, y: u32, row: usize, col: usize) -> (f64, f64) {
    let n = f64::from(1u32 << z);
    let f = |p: usize| p as f64 / (SIZE - 1) as f64;
    let lon = (f64::from(x) + f(col)) / n * 360.0 - 180.0;
    let my = (f64::from(y) + f(row)) / n;
    let lat = (std::f64::consts::PI * (1.0 - 2.0 * my)).sinh().atan().to_degrees();
    (lat, lon)
}

/// The terrain squares held, by square: those of the first terrain source that has one.
async fn squares_held(node: &Node) -> Option<HashMap<(i64, i64), WeatherTile>> {
    let mut sets: Vec<(String, crate::pb::Source)> = {
        let st = node.state.lock().await;
        st.store
            .matching(|e| e.source.as_ref().is_some_and(|s| s.terrain.is_some()))
            .into_iter()
            .filter_map(|e| Some((e.entity_id.clone(), e.source?)))
            .collect()
    };
    if sets.is_empty() {
        return None;
    }
    // GLO-30 before anything older.
    sets.sort_by_key(|(_, s)| s.format != "glo30");
    let mut out = HashMap::new();
    for (id, s) in sets {
        // Only the squares its edition in force names (CRITICAL_DATA_PLAN.md steps 3, 4).
        for t in crate::editions::named_tiles(node, &id, &s).await {
            if (t.size_deg - SQUARE).abs() < 1e-9 {
                out.entry(key(t.lat0 + SQUARE / 2.0, t.lon0 + SQUARE / 2.0)).or_insert(t);
            }
        }
    }
    Some(out)
}

/// The store's map tiles at zoom 0–8, by z/x/y, from the terrain source that lists them; None without one.
async fn map_tiles_held(node: &Node) -> Option<HashMap<(u8, u32, u32), crate::pb::MapTerrainTile>> {
    let st = node.state.lock().await;
    let sets: Vec<_> = st
        .store
        .matching(|e| e.source.as_ref().and_then(|s| s.terrain.as_ref()).is_some_and(|t| t.map_version > 0))
        .into_iter()
        .filter_map(|e| e.source.and_then(|s| s.terrain))
        .collect();
    if sets.is_empty() {
        return None;
    }
    Some(sets.into_iter().flat_map(|t| t.map_tiles).map(|m| ((m.z as u8, m.x, m.y), m)).collect())
}

/// The tile as a PNG, and whether it is whole (false: part of it is drawn flat for want of data, and will be made
/// again), or why not.
pub async fn tile(node: &Node, z: u8, x: u32, y: u32) -> Result<(Vec<u8>, bool), NoTile> {
    if z > *ZOOMS.end() || x >= 1 << z || y >= 1 << z {
        return Err(NoTile::None);
    }
    if crate::weather::overview::ZOOMS.contains(&z) {
        let held = map_tiles_held(node).await.ok_or(NoTile::None)?;
        let Some(m) = held.get(&(z, x, y)) else {
            want(node, &[], &[(z, x, y)]).await;
            return Err(NoTile::Wait);
        };
        let (_, png) = node.object(&m.object_id).await.ok_or(NoTile::None)?;
        return Ok((png, m.complete));
    }
    let held = squares_held(node).await.ok_or(NoTile::None)?;
    // The squares under its pixels: a tile is a box in latitude and longitude, so they are those between the squares
    // its corner pixels fall in (an edge pixel reads the square it falls in, as `encode` does).
    let (north_west, south_east) = (pixel(z, x, y, 0, 0), pixel(z, x, y, SIZE - 1, SIZE - 1));
    let (i1, j0) = key(north_west.0, north_west.1);
    let (i0, j1) = key(south_east.0, south_east.1);
    let per_turn = (360.0 / SQUARE).round() as i64;
    // Across the antimeridian the east corner wraps to the west.
    let j1 = if j1 < j0 { j1 + per_turn } else { j1 };
    let mut need: Vec<((i64, i64), (f64, f64))> = Vec::new();
    for i in i0..=i1 {
        for j in j0..=j1 {
            let jj = (j + per_turn / 2).rem_euclid(per_turn) - per_turn / 2;
            need.push(((i, jj), (i as f64 * SQUARE, jj as f64 * SQUARE)));
        }
    }
    let missing: Vec<(f64, f64)> = need.iter().filter(|(k, _)| !held.contains_key(k)).map(|(_, c)| *c).collect();
    if !missing.is_empty() {
        want(node, &missing, &[]).await;
        return Err(NoTile::Wait);
    }
    // Every square at once: from a peer each is a fetch of its own.
    let ids: Vec<String> = need.iter().map(|(k, _)| held[k].object_id.clone()).collect();
    let got = futures_util::future::join_all(ids.iter().map(|id| crate::onboard::square(node, id))).await;
    let water = futures_util::future::join_all(ids.iter().map(|id| water(node, id))).await;
    let mut squares = HashMap::new();
    for (((k, _), sq), w) in need.iter().zip(got).zip(water) {
        squares.insert(*k, (sq.ok_or(NoTile::None)?, w));
    }
    tokio::task::spawn_blocking(move || (encode(z, x, y, &squares), true)).await.map_err(|_| NoTile::None)
}

type SquareAndWater = (Arc<c2_route::dem::Square>, Option<Arc<Vec<u8>>>);

/// The heights under the tile, Terrarium-encoded, the sea level and land kept off it (see the module's comment).
fn encode(z: u8, x: u32, y: u32, squares: &HashMap<(i64, i64), SquareAndWater>) -> Vec<u8> {
    let heights = (0..SIZE * SIZE).map(|k| {
        let (lat, lon) = pixel(z, x, y, k / SIZE, k % SIZE);
        let Some((sq, water)) = squares.get(&key(lat, lon)) else { return 0.0 };
        let Some(h) = height(sq, lat, lon) else { return 0.0 };
        let sea = water.as_ref().is_some_and(|w| is_ocean(sq, w, lat, lon));
        f64::from(crate::weather::overview::drawn(h as f32, sea))
    });
    crate::weather::overview::terrarium_png(heights)
}

/// Whether GLO-30 marks the post nearest a point as ocean (water body code 1).
fn is_ocean(sq: &c2_route::dem::Square, water: &[u8], lat: f64, lon: f64) -> bool {
    let Some((i, j, ty, tx)) = sq.cell(lat, lon) else { return false };
    let (i, j) = (i + usize::from(ty >= 0.5), j + usize::from(tx >= 0.5));
    water.get(i * sq.nlon + j) == Some(&1)
}

/// A square's water body mask (GLO-30's codes), for the map; None for a square without one (older terrain).
async fn water(node: &Node, id: &str) -> Option<Arc<Vec<u8>>> {
    type Cache = Mutex<Vec<(String, Option<Arc<Vec<u8>>>)>>;
    static CACHE: LazyLock<Cache> = LazyLock::new(|| Mutex::new(Vec::new()));
    {
        let mut c = CACHE.lock().expect("water");
        if let Some(k) = c.iter().position(|(i, _)| i == id) {
            let hit = c.remove(k);
            let out = hit.1.clone();
            c.push(hit);
            return out;
        }
    }
    let (_, bytes) = node.object(id).await?;
    let w = tokio::task::spawn_blocking(move || {
        let t = c2_wx::Tile::decode(&bytes).ok()?;
        let f = t.fields.iter().find(|f| f.name == "wbm")?;
        Some(Arc::new(f.values.iter().map(|&v| if v.is_nan() { 0 } else { v as u8 }).collect::<Vec<u8>>()))
    })
    .await
    .ok()?;
    let mut c = CACHE.lock().expect("water");
    c.push((id.to_string(), w.clone()));
    if c.len() > KEEP_WATER {
        c.remove(0);
    }
    w
}

/// The ground as the planner reads it; where GLO-30 has no data at one of the four posts, the nearest post it has (on
/// the map only: something must be drawn, and nothing that decides reads this).
fn height(sq: &c2_route::dem::Square, lat: f64, lon: f64) -> Option<f64> {
    if let Some(h) = sq.ground(lat, lon) {
        return Some(h);
    }
    let (i, j, ty, tx) = sq.cell(lat, lon)?;
    let mut posts = [(i, j), (i, j + 1), (i + 1, j), (i + 1, j + 1)];
    let d = |&(a, b): &(usize, usize)| (a as f64 - i as f64 - ty).powi(2) + (b as f64 - j as f64 - tx).powi(2);
    posts.sort_by(|p, q| d(p).total_cmp(&d(q)));
    posts.iter().map(|&(a, b)| sq.post(a, b)).find(|h| !h.is_nan()).map(f64::from)
}

/// Remembers squares and map tiles the map wants, and publishes them when a new one is wanted (or the last publish is
/// getting old).
async fn want(node: &Node, corners: &[(f64, f64)], tiles: &[(u8, u32, u32)]) {
    let now = Node::now_ms();
    let publish_now: Option<(Vec<WeatherBox>, Vec<MapTileKey>)> = {
        let mut all = WANTED.lock().expect("terrain wanted");
        let mine = all.entry(node.node_id.clone()).or_default();
        let mut new = false;
        for &(lat0, lon0) in corners {
            new |= mine.squares.insert(key(lat0 + SQUARE / 2.0, lon0 + SQUARE / 2.0), (lat0, lon0, now)).is_none();
        }
        for &t in tiles {
            new |= mine.tiles.insert(t, now).is_none();
        }
        mine.squares.retain(|_, (_, _, at)| now - *at < WANTED_LIFE_MS);
        mine.tiles.retain(|_, at| now - *at < WANTED_LIFE_MS);
        while mine.squares.len() > MAX_WANTED {
            let oldest = mine.squares.iter().min_by_key(|(_, (_, _, at))| *at).map(|(k, _)| *k);
            oldest.map(|k| mine.squares.remove(&k));
        }
        while mine.tiles.len() > MAX_WANTED {
            let oldest = mine.tiles.iter().min_by_key(|(_, at)| **at).map(|(k, _)| *k);
            oldest.map(|k| mine.tiles.remove(&k));
        }
        (new || now - mine.published > REPUBLISH_MS).then(|| {
            mine.published = now;
            // Newest first: what the operator looks at now is made first.
            let mut v: Vec<_> = mine.squares.values().copied().collect();
            v.sort_by_key(|&(_, _, at)| std::cmp::Reverse(at));
            let squares = v
                .into_iter()
                .map(|(lat0, lon0, _)| WeatherBox { south: lat0, west: lon0, north: lat0 + SQUARE, east: lon0 + SQUARE })
                .collect();
            let mut t: Vec<_> = mine.tiles.iter().map(|(k, at)| (*k, *at)).collect();
            t.sort_by_key(|&(_, at)| std::cmp::Reverse(at));
            let tiles = t.into_iter().map(|((z, x, y), _)| MapTileKey { z: u32::from(z), x, y }).collect();
            (squares, tiles)
        })
    };
    if let Some((squares, tiles)) = publish_now {
        tracing::debug!(squares = squares.len(), tiles = tiles.len(), "terrain wanted by the map");
        publish(node, entity(&entity_id(&node.node_id), squares, tiles, now)).await;
    }
}

fn entity(id: &str, squares: Vec<WeatherBox>, map_tiles: Vec<MapTileKey>, now: i64) -> Entity {
    Entity {
        entity_id: id.to_string(),
        is_live: true,
        expiry_time: Some(timestamp(now + WANTED_LIFE_MS)),
        aliases: Some(Aliases { name: "Terrain in view".into(), ..Default::default() }),
        terrain_wanted: Some(TerrainWanted { squares, map_tiles }),
        ..Default::default()
    }
}

/// Every map tile at zoom 0–8 some node's map wants, newest first within each node.
pub fn map_tiles_wanted_in(st: &crate::node::State) -> Vec<(u8, u32, u32)> {
    let mut out: Vec<(u8, u32, u32)> = Vec::new();
    for e in st.store.matching(|e| e.terrain_wanted.is_some()) {
        for k in e.terrain_wanted.map(|t| t.map_tiles).unwrap_or_default() {
            let z = k.z.min(255) as u8;
            let t = (z, k.x, k.y);
            if crate::weather::overview::ZOOMS.contains(&z) && k.x < 1 << z && k.y < 1 << z && !out.contains(&t) {
                out.push(t);
            }
        }
    }
    out
}

/// Every square some node's map wants, newest first within each node: their south-west corners.
pub fn wanted_in(st: &crate::node::State) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    for e in st.store.matching(|e| e.terrain_wanted.is_some()) {
        for b in e.terrain_wanted.map(|t| t.squares).unwrap_or_default() {
            let c = (b.south, c2_wx::wrap_lon(b.west));
            if b.south.is_finite() && b.west.is_finite() && b.south.abs() < 90.0 && !out.contains(&c) {
                out.push(c);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tiles_edges_are_its_neighbours_edges() {
        // Pixel 255 of one tile is pixel 0 of the next, east and south.
        let (la, lo) = pixel(12, 2000, 1700, 0, 255);
        let (lb, lb_) = pixel(12, 2001, 1700, 0, 0);
        assert!((la - lb).abs() < 1e-12 && (lo - lb_).abs() < 1e-12);
        let (la, lo) = pixel(12, 2000, 1700, 255, 7);
        let (lb, lb_) = pixel(12, 2000, 1701, 0, 7);
        assert!((la - lb).abs() < 1e-12 && (lo - lb_).abs() < 1e-12);
        // Zoom 9's tile over Toubkal holds 31.06 N 7.92 W.
        let n = 512.0;
        let x = ((-7.92 + 180.0) / 360.0 * n) as u32;
        let (w, e) = (pixel(9, x, 0, 0, 0).1, pixel(9, x, 0, 0, 255).1);
        assert!(w <= -7.92 && -7.92 <= e);
    }

    #[test]
    fn terrarium_steps_are_a_256th_of_a_metre() {
        for h in [-412.3f64, 0.0, 0.5, 4167.123_456, 8848.86] {
            let q = ((h + 32768.0) * 256.0).round() as u32;
            let (r, g, b) = (q >> 16, (q >> 8) & 255, q & 255);
            let back = f64::from(r) * 256.0 + f64::from(g) + f64::from(b) / 256.0 - 32768.0;
            assert!((back - h).abs() <= 0.5 / 256.0 + 1e-9, "{h} {back}");
        }
    }
}
