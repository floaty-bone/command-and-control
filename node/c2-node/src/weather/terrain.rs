//! Terrain heights on board (WEATHER_PLAN.md step 3). The map's own terrain, AWS's Terrarium tiles, fetched by a
//! node with internet at zoom 11 and resampled into 0.25° squares at 3″ (about 90 m: SRTM3's and Copernicus
//! GLO-90's spacing, finer than a TAWS database's en-route 30″), each a `c2-wx` tile of one field, `elev`, in whole
//! metres above mean sea level. Sea and bathymetry read 0: Terrarium gives the sea floor, and anything below
//! −50 m is taken as sea (a dry depression then reads higher than it is, which errs safe for clearance). Terrain
//! never changes, so a square is made once, for the areas every asset can reach; an asset's node pins the squares
//! over its own (`onboard`).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;

use c2_wx::Tile;

use crate::node::Node;
use crate::pb::{Source, SourceRole, SourceShape, SourceState, TerrainSet, WeatherTile};
use crate::sources::{entity_of, publish, source_entity_id, timestamp};

/// The content type of a terrain square.
pub const TERRAIN_TILE: &str = "application/x-c2-terrain";
/// A square's side, degrees.
pub const SQUARE: f64 = 0.25;
/// Below this a Terrarium height is taken as sea.
const SEA_BELOW_M: f32 = -50.0;
/// How often the picture is looked at for squares it needs.
const CHECK_EVERY: Duration = Duration::from_secs(60);
const FETCH_TIMEOUT: Duration = Duration::from_secs(30);
/// Terrarium tiles kept decoded while squares are made: neighbouring squares share them.
const KEEP_DECODED: usize = 64;

/// A terrain source's file (`node/sources/terrain.toml`).
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TerrainFile {
    pub id: String,
    pub name: String,
    pub group: String,
    /// "grid".
    pub shape: String,
    /// "terrarium".
    pub format: String,
    /// The tiles, with {z}, {x} and {y}.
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
}

fn default_zoom() -> u8 {
    11
}
fn default_spacing() -> f64 {
    3.0
}
fn default_max() -> usize {
    4_000
}

impl TerrainFile {
    pub fn parse(text: &str) -> Result<TerrainFile, String> {
        let f: TerrainFile = toml::from_str(text).map_err(|e| e.to_string().trim().to_string())?;
        crate::sources::check_onboard(&f.onboard)?;
        if f.shape != "grid" || f.format != "terrarium" {
            return Err("a terrain file is shape = \"grid\", format = \"terrarium\"".into());
        }
        if !f.url.contains("{z}") || !f.url.contains("{x}") || !f.url.contains("{y}") {
            return Err("url: a tile address with {z}, {x} and {y}".into());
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

/// Whether a source file is a terrain source's.
pub fn is_terrain(text: &str) -> bool {
    toml::from_str::<toml::Table>(text)
        .ok()
        .and_then(|t| t.get("format").and_then(|s| s.as_str()).map(|s| s == "terrarium"))
        .unwrap_or(false)
}

/// Makes the squares the picture needs, for as long as the node runs.
pub async fn keep(node: Arc<Node>, f: TerrainFile) {
    crate::sources::lease::turn(&node, &f.id).await;
    tokio::spawn(crate::sources::lease::renew(node.clone(), f.id.clone()));
    let mut tiles = restore(&node, &f).await;
    let mut state = SourceState::Starting;
    let mut error = String::new();
    let mut fetched_ms = 0;
    publish(&node, entity_of(&f.id, source_of(&f, &tiles, state, &error, fetched_ms))).await;
    let mut decoded: HashMap<(u32, u32), Arc<Vec<f32>>> = HashMap::new();
    loop {
        crate::sources::lease::turn(&node, &f.id).await;
        let wanted = {
            let st = node.state.lock().await;
            let assets = crate::onboard::assets_held_for(&st, &node.node_id, false);
            crate::onboard::squares(&crate::onboard::areas(&st, &assets, crate::onboard::TERRAIN), SQUARE, f.max_tiles)
        };
        let missing: Vec<(f64, f64)> = wanted.into_iter().filter(|o| !tiles.contains_key(&key(*o))).collect();
        if !missing.is_empty() {
            tracing::info!(source = f.id, squares = missing.len(), "making terrain squares");
        }
        let mut made = 0;
        for (lat0, lon0) in missing {
            match square(&f, lat0, lon0, &mut decoded).await {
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
                        Err(why) => error = why,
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
            // Said as it fills, so a node can start pinning the first ones.
            if made % 16 == 0 {
                publish(&node, entity_of(&f.id, source_of(&f, &tiles, state, &error, fetched_ms))).await;
            }
        }
        if state == SourceState::Starting && !tiles.is_empty() {
            state = SourceState::Ok;
        }
        publish(&node, entity_of(&f.id, source_of(&f, &tiles, state, &error, fetched_ms))).await;
        tokio::time::sleep(check_every()).await;
    }
}

fn check_every() -> Duration {
    std::env::var("C2_WEATHER_CHECK_S")
        .ok()
        .and_then(|s| s.parse().ok())
        .map_or(CHECK_EVERY, Duration::from_secs)
}

fn key((lat, lon): (f64, f64)) -> (i64, i64) {
    ((lat * 1e4).round() as i64, (c2_wx::wrap_lon(lon) * 1e4).round() as i64)
}

/// What the last fetcher published, so a restart (or a node taking over) carries on from it.
async fn restore(node: &Node, f: &TerrainFile) -> BTreeMap<(i64, i64), WeatherTile> {
    let held = node.state.lock().await.store.get(&source_entity_id(&f.id));
    held.and_then(|e| e.source)
        .and_then(|s| s.terrain)
        .map(|t| t.tiles.into_iter().map(|t| (key((t.lat0, t.lon0)), t)).collect())
        .unwrap_or_default()
}

fn source_of(f: &TerrainFile, tiles: &BTreeMap<(i64, i64), WeatherTile>, state: SourceState, error: &str, fetched_ms: i64) -> Source {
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
        }),
        ..Default::default()
    }
}

/// Web Mercator: a point's pixel at zoom `z`, 256 pixels a tile.
fn pixel(lat: f64, lon: f64, z: u8) -> (f64, f64) {
    let n = 256.0 * f64::from(1u32 << z);
    let lat = lat.clamp(-85.0511, 85.0511).to_radians();
    let x = (lon + 180.0) / 360.0 * n;
    let y = (1.0 - (lat.tan() + 1.0 / lat.cos()).ln() / std::f64::consts::PI) / 2.0 * n;
    (x, y)
}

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

/// Terrarium's encoding: height = R × 256 + G + B / 256 − 32768 metres.
pub fn decode_terrarium(png_bytes: &[u8]) -> Result<Vec<f32>, String> {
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
            let h = f32::from(p[0]) * 256.0 + f32::from(p[1]) + f32::from(p[2]) / 256.0 - 32768.0;
            if h < SEA_BELOW_M { 0.0 } else { h }
        })
        .collect())
}

#[cfg(test)]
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
    }
}
