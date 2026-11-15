//! The map's terrain zoomed out (TERRAIN_PLAN.md step 5): map tiles at zoom 0 to 8, made by the terrain store so the
//! map draws every zoom from the mesh, with no internet.
//!
//! Over the store's held regions they are GLO-30's: each pixel the mean of the posts under it (the honest way to draw
//! ground smaller: taking every n-th post shimmers, taking the highest exaggerates). Each held 1° tile's share is
//! worked out once, as sums and counts over the zoom-8 pixels it touches (`Part8`, kept beside the store's tiles);
//! a pixel at zoom z < 8 is exactly 2^(8−z) × 2^(8−z) zoom-8 pixels, so every zoom is made from those sums with no
//! further reading. Elsewhere they are Mapzen's Terrarium tiles, fetched by the store while the internet is up and
//! kept for good (the backdrop); with nothing kept and no internet, the pixel is drawn flat at sea level and the tile
//! is marked incomplete, made again once it can be.
//!
//! For the screen only: nothing that decides reads a map tile, and the planner keeps GLO-30's posts as published.
//!
//! The sea, as the map's ground shader wants it (`frontend/src/map/ground.ts`: flat ground at exactly 0 m is drawn as
//! sea): a GLO-30 pixel most of whose posts GLO-30 marks as ocean is 0 m; land between −5 m and 1 m is drawn at 1 m,
//! as the browser did with the coastline before. Mapzen's backdrop has no water mask: at or below 0 m is sea there.
#![cfg_attr(not(feature = "fetch"), allow(unused_imports, dead_code))]

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::node::Node;
use crate::pb::MapTerrainTile;
#[cfg(feature = "fetch")]
use crate::weather::glo30::{self, Part};
#[cfg(feature = "fetch")]
use crate::weather::store::{Region, Store};

/// The content type of a map terrain tile: a Terrarium PNG, 256 × 256.
pub const MAP_TILE: &str = "application/x-c2-terrain-map";
/// The zooms the store makes.
pub const ZOOMS: std::ops::RangeInclusive<u8> = 0..=8;
/// How tiles are made now: a source listing tiles of another version has them made again.
pub const VERSION: u32 = 1;
const BASE: u8 = 8;
const SIZE: usize = 256;
/// Zoom-8 pixels across the world.
const ACROSS: u32 = (SIZE as u32) << BASE;
/// Land between this and 0 m is drawn at `LAND_GAP_M`, so only the sea sits at exactly 0 (as `tileWorker.ts` did).
pub const NOISE_BELOW_M: f32 = -5.0;
pub const LAND_GAP_M: f32 = 1.0;
/// A tile drawn partly flat is tried again this often, for its backdrop.
const RETRY: Duration = Duration::from_secs(120);
const FETCH_TIMEOUT: Duration = Duration::from_secs(30);
/// What a 1° tile's share file starts with: its format.
const MAGIC: &[u8; 4] = b"OV8\x01";

/// Web Mercator: a point's zoom-8 pixel, fractional.
fn pixel8(lat: f64, lon: f64) -> (f64, f64) {
    let n = f64::from(ACROSS);
    let lat = lat.clamp(-85.051_128_78, 85.051_128_78).to_radians();
    ((lon + 180.0) / 360.0 * n, (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / std::f64::consts::PI) / 2.0 * n)
}

/// A tile's corners: (north, south, west, east), degrees.
pub fn bounds(z: u8, x: u32, y: u32) -> (f64, f64, f64, f64) {
    let n = f64::from(1u32 << z);
    let lat = |row: f64| (std::f64::consts::PI * (1.0 - 2.0 * row / n)).sinh().atan().to_degrees();
    (lat(f64::from(y)), lat(f64::from(y + 1)), f64::from(x) / n * 360.0 - 180.0, f64::from(x + 1) / n * 360.0 - 180.0)
}

#[cfg(feature = "fetch")]
/// One 1° tile's share of the zoom-8 pixels it touches: per pixel, the sum of its posts' heights above sea level, how
/// many posts, and how many GLO-30 marks as ocean. Posts GLO-30 has no height for are left out.
pub struct Part8 {
    px0: u32,
    py0: u32,
    w: u32,
    h: u32,
    sum: Vec<f64>,
    count: Vec<u32>,
    ocean: Vec<u32>,
}

#[cfg(feature = "fetch")]
impl Part8 {
    /// From a tile's posts: `dem` above EGM2008 and `wbm` (GLO-30's codes), or None for a tile GLO-30 has no file
    /// for (open sea: 0 m above EGM2008, all ocean). `t` is its south-west corner.
    pub fn of(t: (i32, i32), dem: Option<&glo30::Raster>, wbm: Option<&glo30::Raster>) -> Part8 {
        let (rows, cols, north, west, dlat, dlon) = match dem {
            Some(r) => (r.height, r.width, r.north, r.west, r.dlat, r.dlon),
            None => {
                let w = crate::weather::terrain::glo30_width(t.0) as usize;
                (3600, w, f64::from(t.0 + 1), f64::from(t.1), 1.0 / 3600.0, 1.0 / w as f64)
            }
        };
        // The pixel of each column and row (a tile holds latitudes (south, north] and longitudes [west, east)).
        let col_px: Vec<u32> = (0..cols).map(|c| pixel8(0.0, west + c as f64 * dlon).0.floor() as u32 % ACROSS).collect();
        let row_py: Vec<u32> = (0..rows).map(|r| pixel8(north - r as f64 * dlat, 0.0).1.floor().max(0.0) as u32).collect();
        let (px0, px1) = (*col_px.iter().min().unwrap_or(&0), *col_px.iter().max().unwrap_or(&0));
        let (py0, py1) = (*row_py.iter().min().unwrap_or(&0), *row_py.iter().max().unwrap_or(&0));
        let (w, h) = (px1 - px0 + 1, py1 - py0 + 1);
        let n = (w * h) as usize;
        let mut part = Part8 { px0, py0, w, h, sum: vec![0.0; n], count: vec![0; n], ocean: vec![0; n] };
        let Some(dem) = dem else {
            // Open sea: every post 0 m above EGM2008, all ocean. Its height above sea level is the two geoids'
            // difference, taken at each pixel's middle rather than at each of its posts (it moves by millimetres
            // across a pixel), which spares 13 million geoid readings for a tile drawn flat at 0 m anyway.
            for r in 0..rows {
                let base = ((row_py[r] - py0) * w) as usize;
                for &px in &col_px {
                    part.count[base + (px - px0) as usize] += 1;
                }
            }
            for k in 0..n {
                let (gx, gy) = (px0 + k as u32 % w, py0 + k as u32 / w);
                let nn = f64::from(ACROSS);
                let lon = (f64::from(gx) + 0.5) / nn * 360.0 - 180.0;
                let lat = (std::f64::consts::PI * (1.0 - 2.0 * (f64::from(gy) + 0.5) / nn)).sinh().atan().to_degrees();
                part.sum[k] = c2_route::geoid2008::glo30_to_msl(lat, lon, 0.0).unwrap_or(0.0) * f64::from(part.count[k]);
                part.ocean[k] = part.count[k];
            }
            return part;
        };
        for r in 0..rows {
            let lat = north - r as f64 * dlat;
            let base = ((row_py[r] - py0) * w) as usize;
            for c in 0..cols {
                let lon = west + c as f64 * dlon;
                let (v, sea) = (dem.at(r, c), wbm.is_some_and(|m| r < m.height && c < m.width && m.at(r, c) == 1.0));
                if v == -32767.0 || v.is_nan() {
                    continue;
                }
                let Some(msl) = c2_route::geoid2008::glo30_to_msl(lat, lon, f64::from(v)) else { continue };
                let k = base + (col_px[c] - px0) as usize;
                part.sum[k] += msl;
                part.count[k] += 1;
                part.ocean[k] += u32::from(sea);
            }
        }
        part
    }

    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(20 + self.sum.len() * 16);
        out.extend_from_slice(MAGIC);
        for v in [self.px0, self.py0, self.w, self.h] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for k in 0..self.sum.len() {
            out.extend_from_slice(&self.sum[k].to_le_bytes());
            out.extend_from_slice(&self.count[k].to_le_bytes());
            out.extend_from_slice(&self.ocean[k].to_le_bytes());
        }
        out
    }

    fn decode(b: &[u8]) -> Option<Part8> {
        if b.get(..4)? != MAGIC {
            return None;
        }
        let u = |i: usize| b.get(i..i + 4).map(|s| u32::from_le_bytes(s.try_into().expect("4 bytes")));
        let (px0, py0, w, h) = (u(4)?, u(8)?, u(12)?, u(16)?);
        let n = (w as usize).checked_mul(h as usize)?;
        if b.len() != 20 + n * 16 {
            return None;
        }
        let mut p = Part8 { px0, py0, w, h, sum: Vec::with_capacity(n), count: Vec::with_capacity(n), ocean: Vec::with_capacity(n) };
        for k in 0..n {
            let at = 20 + k * 16;
            p.sum.push(f64::from_le_bytes(b[at..at + 8].try_into().ok()?));
            p.count.push(u(at + 8)?);
            p.ocean.push(u(at + 12)?);
        }
        Some(p)
    }
}

#[cfg(feature = "fetch")]
/// Where a 1° tile's share is kept: beside the store's tiles, by the tile's name (known sea has no folder of its own).
fn part_file(store: &Store, t: (i32, i32)) -> PathBuf {
    store.dir().join("overview8").join(format!("{}.bin", glo30::name(t.0, t.1)))
}

/// The ground drawn for a pixel from its posts: the sea at 0 m, land kept off it.
pub fn drawn(mean: f32, sea: bool) -> f32 {
    if sea {
        0.0
    } else if mean > NOISE_BELOW_M && mean < LAND_GAP_M {
        LAND_GAP_M
    } else {
        mean
    }
}

#[cfg(feature = "fetch")]
/// The 256 × 256 heights of map tile z/x/y (rows north to south): GLO-30 where `parts` have posts, the backdrop
/// elsewhere (flat at sea level without one). Also whether every pixel had data.
pub fn compose(z: u8, x: u32, y: u32, parts: &[Arc<Part8>], backdrop: Option<&[f32]>) -> (Vec<f32>, bool) {
    let k = 1u32 << (BASE - z);
    let (gx0, gy0) = (x * SIZE as u32 * k, y * SIZE as u32 * k);
    let span = SIZE as u32 * k;
    let mut sum = vec![0.0f64; SIZE * SIZE];
    let mut count = vec![0u32; SIZE * SIZE];
    let mut ocean = vec![0u32; SIZE * SIZE];
    for p in parts {
        // Its pixels inside the tile.
        let (x0, x1) = (p.px0.max(gx0), (p.px0 + p.w).min(gx0 + span));
        let (y0, y1) = (p.py0.max(gy0), (p.py0 + p.h).min(gy0 + span));
        for gy in y0..y1 {
            let row = ((gy - gy0) / k) as usize * SIZE;
            let from = ((gy - p.py0) * p.w) as usize;
            for gx in x0..x1 {
                let i = from + (gx - p.px0) as usize;
                if p.count[i] == 0 {
                    continue;
                }
                let o = row + ((gx - gx0) / k) as usize;
                sum[o] += p.sum[i];
                count[o] += p.count[i];
                ocean[o] += p.ocean[i];
            }
        }
    }
    let mut complete = true;
    let heights = (0..SIZE * SIZE)
        .map(|o| {
            if count[o] > 0 {
                drawn((sum[o] / f64::from(count[o])) as f32, 2 * ocean[o] > count[o])
            } else if let Some(b) = backdrop {
                let h = b[o];
                drawn(h, h <= 0.0)
            } else {
                complete = false;
                0.0
            }
        })
        .collect();
    (heights, complete)
}

/// Heights as a Terrarium PNG (height = R·256 + G + B/256 − 32768, steps of 1/256 m), 256 × 256, rows north first.
pub fn terrarium_png(heights: impl Iterator<Item = f64>) -> Vec<u8> {
    let mut rgb = Vec::with_capacity(SIZE * SIZE * 3);
    for h in heights {
        let q = ((h + 32768.0) * 256.0).round().clamp(0.0, f64::from(0xFF_FFFFu32)) as u32;
        rgb.extend_from_slice(&[(q >> 16) as u8, (q >> 8) as u8, q as u8]);
    }
    let mut out = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut out, SIZE as u32, SIZE as u32);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_compression(png::Compression::Fast);
        let mut w = enc.write_header().expect("png header");
        w.write_image_data(&rgb).expect("png data");
    }
    out
}

#[cfg(feature = "fetch")]
/// The tiles at zooms 0–8 over a region.
fn tiles_over(r: &Region) -> Vec<(u8, u32, u32)> {
    let mut out = Vec::new();
    for z in ZOOMS {
        let n = 1u32 << z;
        let scale = f64::from(SIZE as u32) * f64::from(1u32 << (BASE - z));
        let (wx, ny) = pixel8(r.north, r.west);
        let (ex, sy) = pixel8(r.south, r.east);
        let (x0, x1) = ((wx / scale).floor() as u32, ((ex / scale).ceil() as u32).saturating_sub(1).min(n - 1));
        let (y0, y1) = ((ny / scale).floor() as u32, ((sy / scale).ceil() as u32).saturating_sub(1).min(n - 1));
        for y in y0..=y1 {
            for x in x0..=x1 {
                out.push((z, x, y));
            }
        }
    }
    out
}

#[cfg(feature = "fetch")]
/// The held 1° tiles under a map tile.
fn held_under(held: &[Region], z: u8, x: u32, y: u32) -> Vec<(i32, i32)> {
    let (n, s, w, e) = bounds(z, x, y);
    let mut out = Vec::new();
    for lat in s.floor() as i32..n.ceil() as i32 {
        for lon in w.floor() as i32..e.ceil() as i32 {
            if held.iter().any(|r| r.contains((lat, lon))) && !out.contains(&(lat, lon)) {
                out.push((lat, lon));
            }
        }
    }
    out
}

#[cfg(feature = "fetch")]
/// The map tiles the store has made, by z/x/y, shared with the terrain source that lists them.
pub type Made = Arc<Mutex<BTreeMap<(u8, u32, u32), MapTerrainTile>>>;

#[cfg(feature = "fetch")]
/// Why an incomplete tile was made as it was: how many held tiles it had a share from, and when.
struct Tried {
    parts: usize,
    at: Instant,
}

#[cfg(feature = "fetch")]
/// Makes and keeps the map tiles at zoom 0–8 (see the module's comment), for as long as the node runs: the shares of
/// held tiles as they come, the tiles over the held regions, and any a map asks for. `changed` is rung when the list
/// changes, for the source to say so.
pub async fn keep(node: Arc<Node>, store: Arc<Store>, backdrop: Option<String>, made: Made, changed: Arc<tokio::sync::Notify>) {
    let wanted = Arc::new(tokio::sync::Notify::new());
    tokio::spawn(watch_wanted(node.clone(), wanted.clone()));
    let mut parts: HashMap<(i32, i32), Arc<Part8>> = HashMap::new();
    let mut tried: HashMap<(u8, u32, u32), Tried> = HashMap::new();
    loop {
        let held = store.held();
        // The shares on disk, read once.
        for t in held.iter().flat_map(Region::tiles) {
            if !parts.contains_key(&t)
                && let Some(p) = std::fs::read(part_file(&store, t)).ok().and_then(|b| Part8::decode(&b))
            {
                parts.insert(t, Arc::new(p));
            }
        }
        // Tiles asked for by maps first (an operator is looking), then those over the held regions, then every one
        // made partly flat: a node serving one doesn't ask for it again, so the store comes back to it itself.
        let asked: Vec<(u8, u32, u32)> = {
            let st = node.state.lock().await;
            crate::weather::maptiles::map_tiles_wanted_in(&st)
        };
        let partial: Vec<(u8, u32, u32)> =
            made.lock().expect("map tiles").iter().filter(|(_, t)| !t.complete).map(|(k, _)| *k).collect();
        let mut due: Vec<(u8, u32, u32)> = Vec::new();
        for key in asked.into_iter().chain(held.iter().flat_map(tiles_over)).chain(partial) {
            if due.contains(&key) {
                continue;
            }
            let have = made.lock().expect("map tiles").get(&key).map(|t| t.complete);
            let ready = match have {
                None => true,
                Some(true) => false,
                Some(false) => tried.get(&key).is_none_or(|t| {
                    let shares = held_under(&held, key.0, key.1, key.2).iter().filter(|t| parts.contains_key(t)).count();
                    shares > t.parts || t.at.elapsed() >= RETRY
                }),
            };
            if ready {
                due.push(key);
            }
        }
        let mut any = false;
        // Once a backdrop fetch fails, the internet is taken to be down for the rest of the round: the tiles left are
        // made partly flat at once rather than each waiting out a fetch.
        let mut online = true;
        for (z, x, y) in due {
            let under = held_under(&held, z, x, y);
            let have: Vec<Arc<Part8>> = under.iter().filter_map(|t| parts.get(t).cloned()).collect();
            let (heights, complete) = match make(&store, backdrop.as_deref(), &mut online, z, x, y, &have).await {
                Ok(v) => v,
                Err(why) => {
                    tracing::warn!(z, x, y, why, "a map terrain tile wasn't made");
                    continue;
                }
            };
            let complete = complete && have.len() == under.len();
            let png = tokio::task::spawn_blocking(move || terrarium_png(heights.into_iter().map(f64::from))).await;
            let Ok(png) = png else { continue };
            match node.put_object(&png, MAP_TILE).await {
                Ok(id) => {
                    made.lock().expect("map tiles").insert((z, x, y), MapTerrainTile { z: u32::from(z), x, y, object_id: id, complete });
                    any = true;
                }
                Err(why) => tracing::warn!(z, x, y, why, "a map terrain tile wasn't stored"),
            }
            if complete {
                tried.remove(&(z, x, y));
            } else {
                tried.insert((z, x, y), Tried { parts: have.len(), at: Instant::now() });
            }
        }
        if any {
            changed.notify_one();
        }
        // One held tile's share at a time, then round again: the tiles over it are made again with it.
        // A withheld tile has no heights to share: the map draws it as it draws ground not held.
        let next = held.iter().flat_map(Region::tiles).find(|t| !parts.contains_key(t) && store.has(*t) && !store.is_withheld(*t));
        if let Some(t) = next {
            match share(&store, t).await {
                Ok(p) => {
                    parts.insert(t, Arc::new(p));
                    continue;
                }
                Err(why) => tracing::warn!(tile = glo30::name(t.0, t.1), why, "a GLO-30 tile's overview wasn't made"),
            }
        }
        tokio::select! {
            _ = tokio::time::sleep(RETRY) => {}
            _ = wanted.notified() => {}
        }
    }
}

#[cfg(feature = "fetch")]
/// Works out a held tile's share and keeps it on disk.
async fn share(store: &Arc<Store>, t: (i32, i32)) -> Result<Part8, String> {
    let began = Instant::now();
    let layers = if store.is_sea(t) { None } else { Some(store.read_layers(t, &[Part::Dem, Part::Wbm]).await?) };
    let file = part_file(store, t);
    let p = tokio::task::spawn_blocking(move || {
        let p = match &layers {
            Some(l) => Part8::of(t, l.get(&Part::Dem), l.get(&Part::Wbm)),
            None => Part8::of(t, None, None),
        };
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("overview: {e}"))?;
        }
        let part = file.with_extension("part");
        std::fs::write(&part, p.encode()).map_err(|e| format!("overview: {e}"))?;
        std::fs::rename(&part, &file).map_err(|e| format!("overview: {e}"))?;
        Ok::<Part8, String>(p)
    })
    .await
    .map_err(|e| e.to_string())??;
    tracing::info!(tile = glo30::name(t.0, t.1), ms = began.elapsed().as_millis() as u64, "GLO-30 overview share made");
    Ok(p)
}

#[cfg(feature = "fetch")]
/// One map tile's heights: from the held tiles' shares, and Mapzen's backdrop (kept on disk, fetched once) where they
/// have none.
async fn make(
    store: &Arc<Store>,
    backdrop: Option<&str>,
    online: &mut bool,
    z: u8,
    x: u32,
    y: u32,
    parts: &[Arc<Part8>],
) -> Result<(Vec<f32>, bool), String> {
    let parts_c: Vec<Arc<Part8>> = parts.to_vec();
    let (heights, complete) = tokio::task::spawn_blocking(move || compose(z, x, y, &parts_c, None)).await.map_err(|e| e.to_string())?;
    if complete {
        return Ok((heights, true));
    }
    let Some(template) = backdrop else { return Ok((heights, false)) };
    let back = match backdrop_tile(store, template, *online, z, x, y).await {
        Ok(b) => b,
        Err(why) => {
            tracing::debug!(z, x, y, why, "no backdrop for a map terrain tile: drawn flat for now");
            *online = false;
            return Ok((heights, false));
        }
    };
    let parts_c: Vec<Arc<Part8>> = parts.to_vec();
    tokio::task::spawn_blocking(move || compose(z, x, y, &parts_c, Some(&back))).await.map_err(|e| e.to_string())
}

#[cfg(feature = "fetch")]
/// Mapzen's tile z/x/y as heights: kept on the store's disk once fetched (fetched only when `fetch`).
async fn backdrop_tile(store: &Store, template: &str, fetch: bool, z: u8, x: u32, y: u32) -> Result<Vec<f32>, String> {
    let file = store.dir().join("backdrop").join(z.to_string()).join(x.to_string()).join(format!("{y}.png"));
    let bytes = match std::fs::read(&file) {
        Ok(b) => b,
        Err(_) if !fetch => return Err("not kept, and the internet is down".into()),
        Err(_) => {
            let url = template.replace("{z}", &z.to_string()).replace("{x}", &x.to_string()).replace("{y}", &y.to_string());
            let req = crate::sources::http::Request { url: &url, form: None, timeout: FETCH_TIMEOUT, max_bytes: 2 << 20, range: None };
            let body = crate::sources::http::fetch(&req).await?.to_vec();
            // Read before it is kept: a file that doesn't decode is never stored.
            crate::weather::terrain::decode_terrarium_raw(&body)?;
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir).map_err(|e| format!("backdrop: {e}"))?;
            }
            let part = file.with_extension("part");
            std::fs::write(&part, &body).map_err(|e| format!("backdrop: {e}"))?;
            std::fs::rename(&part, &file).map_err(|e| format!("backdrop: {e}"))?;
            body
        }
    };
    crate::weather::terrain::decode_terrarium_raw(&bytes)
}

#[cfg(feature = "fetch")]
/// Rings `wanted` whenever a node's map asks for map tiles.
async fn watch_wanted(node: Arc<Node>, wanted: Arc<tokio::sync::Notify>) {
    let mut rx = node.events.subscribe();
    loop {
        match rx.recv().await {
            Ok(event) => {
                if let crate::node::Event::Entity(c) = &*event
                    && c.entity.terrain_wanted.as_ref().is_some_and(|t| !t.map_tiles.is_empty())
                {
                    wanted.notify_one();
                }
            }
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
            Err(_) => return,
        }
    }
}

#[cfg(all(test, feature = "fetch"))]
mod tests {
    use super::*;

    /// A small raster placed as GLO-30's are: `n` posts a side across 1°.
    fn raster(t: (i32, i32), n: usize, f: impl Fn(usize, usize) -> f32) -> glo30::Raster {
        let values = (0..n * n).map(|i| f(i / n, i % n)).collect();
        let d = 1.0 / n as f64;
        glo30::Raster { north: f64::from(t.0 + 1), west: f64::from(t.1), dlat: d, dlon: d, width: n, height: n, values }
    }

    fn geoids() -> bool {
        // The EGM2008 grid lives only on a store node (not in git): without it every post is left out.
        let grid = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../geodesy/egm2008-1.pgm");
        let _ = c2_route::geoid2008::load(&grid);
        let ok = c2_route::geoid2008::undulation(31.0, -8.0).is_some();
        if !ok {
            eprintln!("skipped: no EGM2008 grid");
        }
        ok
    }

    #[test]
    fn a_pixel_is_the_mean_of_its_posts_at_every_zoom() {
        if !geoids() {
            return;
        }
        let t = (31, -8);
        let n = 720;
        // Rough ground, one post in 5 ocean-coded (never a majority), one missing.
        let dem = raster(t, n, |r, c| ((r * 7 + c * 13) % 900) as f32 + 0.25 * (c % 3) as f32);
        let mut dem = dem;
        dem.values[1234] = -32767.0;
        let wbm = raster(t, n, |r, c| if (r + c) % 5 == 0 { 1.0 } else { 0.0 });
        let p = Arc::new(Part8::of(t, Some(&dem), Some(&wbm)));
        assert_eq!(p.count.iter().sum::<u32>() as usize, n * n - 1, "every post counted once, the missing one left out");
        for z in [8u8, 7, 4, 0] {
            let k = 1u32 << (BASE - z);
            // By brute force: every post into its pixel at this zoom.
            let mut want: HashMap<(u32, u32), (f64, u32)> = HashMap::new();
            for r in 0..n {
                for c in 0..n {
                    let v = dem.at(r, c);
                    if v == -32767.0 {
                        continue;
                    }
                    let (lat, lon) = (dem.north - r as f64 * dem.dlat, dem.west + c as f64 * dem.dlon);
                    let (px, py) = pixel8(lat, lon);
                    let e = want.entry((px.floor() as u32 / k, py.floor() as u32 / k)).or_default();
                    e.0 += c2_route::geoid2008::glo30_to_msl(lat, lon, f64::from(v)).unwrap();
                    e.1 += 1;
                }
            }
            let mut checked = 0;
            for (&(gx, gy), &(sum, count)) in &want {
                let (h, _) = compose(z, gx / 256, gy / 256, &[p.clone()], None);
                let got = h[((gy % 256) * 256 + gx % 256) as usize];
                assert!((f64::from(got) - drawn((sum / f64::from(count)) as f32, false) as f64).abs() < 1e-3, "zoom {z}");
                checked += 1;
            }
            assert!(checked > 0);
        }
    }

    #[test]
    fn the_sea_is_level_and_low_land_is_kept_off_it() {
        assert_eq!(drawn(0.7, true), 0.0);
        assert_eq!(drawn(-3.0, false), LAND_GAP_M);
        assert_eq!(drawn(0.4, false), LAND_GAP_M);
        assert_eq!(drawn(-63.0, false), -63.0);
        assert_eq!(drawn(2914.0, false), 2914.0);
        // A known-sea tile: every pixel inside it is sea.
        if !geoids() {
            return;
        }
        let p = Arc::new(Part8::of((31, -11), None, None));
        let (px, py) = pixel8(31.5, -10.5);
        let (h, _) = compose(8, px as u32 / 256, py as u32 / 256, &[p], None);
        assert_eq!(h[((py as u32 % 256) * 256 + px as u32 % 256) as usize], 0.0);
    }

    #[test]
    fn the_backdrop_fills_what_glo30_doesnt_cover() {
        let back: Vec<f32> = (0..256 * 256).map(|i| if i % 2 == 0 { -1200.0 } else { 450.0 }).collect();
        let (h, complete) = compose(3, 3, 3, &[], Some(&back));
        assert!(complete);
        assert_eq!((h[0], h[1]), (0.0, 450.0));
        let (h, complete) = compose(3, 3, 3, &[], None);
        assert!(!complete && h.iter().all(|&v| v == 0.0));
    }

    #[test]
    fn a_share_reads_back_as_written() {
        let p = Part8 { px0: 3, py0: 4, w: 2, h: 1, sum: vec![1.5, -2.25], count: vec![3, 0], ocean: vec![1, 0] };
        let q = Part8::decode(&p.encode()).expect("decodes");
        assert_eq!((q.px0, q.py0, q.w, q.h, q.sum, q.count, q.ocean), (3, 4, 2, 1, vec![1.5, -2.25], vec![3, 0], vec![1, 0]));
        assert!(Part8::decode(b"OV8\x02").is_none());
    }

    #[test]
    fn the_held_region_is_covered_at_every_zoom() {
        let r = Region { name: "Morocco".into(), south: 27.0, north: 36.0, west: -14.0, east: -1.0 };
        let tiles = tiles_over(&r);
        for z in ZOOMS {
            let at: Vec<_> = tiles.iter().filter(|t| t.0 == z).collect();
            assert!(!at.is_empty());
            // Each corner of the region lies in one of them.
            for (lat, lon) in [(27.01, -13.99), (35.99, -1.01)] {
                let (px, py) = pixel8(lat, lon);
                let k = 256 * (1u32 << (BASE - z));
                assert!(at.iter().any(|t| t.1 == px as u32 / k && t.2 == py as u32 / k), "zoom {z}");
            }
        }
        assert_eq!(tiles.iter().filter(|t| t.0 == 0).count(), 1);
    }
}
