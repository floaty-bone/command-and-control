//! Lightning (WEATHER_PLAN.md step 4): where it struck in the last quarter of an hour, as ForeFlight and Garmin Pilot
//! show it. Two satellites watch our first regions from geostationary orbit:
//!
//! - **GOES-19's Geostationary Lightning Mapper** over the Americas (`format = "glm"`): NOAA's flash files, one
//!   every 20 seconds, open on its public bucket. Each flash's place, read from its netCDF-4 file.
//! - **Meteosat's Lightning Imager** (MTG) over Europe and Africa (`format = "li-afa"`): EUMETSAT's accumulated
//!   flash area, every 5 minutes, as EUMETView draws it. The flashes themselves are in EUMETSAT's Data Store behind
//!   a free account; until one is set, the picture's colours are read back into flash counts on its own legend.
//!
//! Flashes are counted into cells of `CELL` degrees (about 5 km) per 5 minutes, only inside the file's `bounds`,
//! and each cell is a live item that expires 15 minutes after its 5 minutes end: a few hundred items in a storm,
//! not a flash each. A cell is published once, and again only if its count grows.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

use super::adapters::Item;
use super::file::SourceFile;
use super::{entity_of, http, live_entity, publish, source_of, Status};
use crate::node::Node;
use crate::pb::SourceState;

/// The cell flashes are counted in, degrees, and the time they are counted over.
pub const CELL: f64 = 0.05;
pub const BUCKET_MS: i64 = 5 * 60_000;
/// How long a cell is shown after its five minutes end, and at least how long after it arrives: EUMETView's frames
/// come a quarter of an hour late, and a strike shown for a moment is worse than one shown old (it fades by its
/// real age on the map).
pub const SHOWN_MS: i64 = 15 * 60_000;
pub const LEAST_SHOWN_MS: i64 = 10 * 60_000;
/// The picture's resolution, degrees: about the Lightning Imager's own 2 km at our latitudes, so no flash's pixel
/// falls between the ones asked for.
const AFA_RES: f64 = 0.02;
const TIMEOUT: Duration = Duration::from_secs(60);

pub fn is_lightning(format: &str) -> bool {
    matches!(format, "glm" | "li-afa")
}

/// A cell: its south-west corner in cells, and the start of its five minutes.
type Key = (i32, i32, i64);

/// What a cell holds: its flashes, and where the lightning was in it (the flashes' mean place for GLM, the busiest
/// pixel for Meteosat's picture), so the marks fall where it struck rather than on a lattice.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cell {
    pub n: f32,
    pub lat: f64,
    pub lon: f64,
}

fn key_of(lat: f64, lon: f64, time_ms: i64) -> Key {
    ((lat / CELL).floor() as i32, (lon / CELL).floor() as i32, time_ms.div_euclid(BUCKET_MS) * BUCKET_MS)
}

fn inside(bounds: [f64; 4], lat: f64, lon: f64) -> bool {
    let [s, w, n, e] = bounds;
    lat >= s && lat <= n && lon >= w && lon <= e
}

/// The time a GLM file starts, from its name: `..._s20263081753400_e..._c....nc` (year, day of year, hh mm ss and
/// tenths).
pub fn glm_start_ms(key: &str) -> Option<i64> {
    let s = key.split("_s").nth(1)?.get(..14)?;
    let year: i32 = s[0..4].parse().ok()?;
    let doy: u16 = s[4..7].parse().ok()?;
    let (h, m, sec, tenth): (u8, u8, u8, i64) = (s[7..9].parse().ok()?, s[9..11].parse().ok()?, s[11..13].parse().ok()?, s[13..14].parse().ok()?);
    let date = time::Date::from_ordinal_date(year, doy).ok()?;
    let t = date.with_hms(h, m, sec).ok()?.assume_utc();
    Some(t.unix_timestamp() * 1000 + tenth * 100)
}

/// Each flash's place in a GLM file.
pub fn glm_flashes(bytes: &[u8]) -> Result<Vec<(f64, f64)>, String> {
    let nc = netcdf_reader::NcFile::from_bytes(bytes).map_err(|e| format!("GLM file: {e}"))?;
    let lat = nc.read_variable_unpacked("flash_lat").map_err(|e| format!("GLM flash_lat: {e}"))?;
    let lon = nc.read_variable_unpacked("flash_lon").map_err(|e| format!("GLM flash_lon: {e}"))?;
    Ok(lat.iter().zip(lon.iter()).filter(|(a, b)| a.is_finite() && b.is_finite()).map(|(&a, &b)| (a, b)).collect())
}

/// EUMETView's legend for accumulated flash area, flashes in 5 minutes: its colours from 1 (pale) to 20 or more
/// (dark red), sampled from the legend itself (`GetLegendGraphic` for `mtg_fd:li_afa`).
const AFA_RAMP: &[([u8; 3], f32)] = &[
    ([255, 255, 233], 1.0),
    ([255, 246, 182], 1.8),
    ([255, 239, 166], 2.7),
    ([255, 232, 151], 3.5),
    ([254, 223, 132], 4.4),
    ([254, 215, 117], 5.2),
    ([254, 202, 102], 6.1),
    ([254, 189, 87], 6.9),
    ([254, 171, 72], 7.8),
    ([253, 158, 67], 8.6),
    ([253, 145, 61], 9.5),
    ([253, 119, 54], 10.3),
    ([252, 97, 47], 11.4),
    ([251, 76, 41], 12.4),
    ([242, 56, 36], 13.5),
    ([230, 34, 29], 14.6),
    ([219, 20, 29], 15.6),
    ([205, 11, 33], 16.7),
    ([188, 0, 37], 17.8),
    ([167, 0, 38], 18.8),
    ([145, 0, 38], 19.9),
    ([134, 0, 29], 20.0),
];

/// A pixel's flash count by the legend's nearest colour; None for a clear one.
pub fn afa_count(px: [u8; 4]) -> Option<f32> {
    if px[3] < 128 {
        return None;
    }
    let d = |c: [u8; 3]| (0..3).map(|k| (i32::from(c[k]) - i32::from(px[k])).pow(2)).sum::<i32>();
    let (c, n) = AFA_RAMP.iter().min_by_key(|(c, _)| d(*c))?;
    // White or anything far from the ramp (a coastline drawn by mistake) isn't lightning.
    (d(*c) < 600).then_some(*n)
}

/// The lit pixels of an accumulated-flash-area picture over `bounds` (EPSG:4326, `res` degrees a pixel, north up),
/// as cells with the most flashes any of their pixels saw, at that pixel.
pub fn afa_cells(png_bytes: &[u8], bounds: [f64; 4], res: f64, time_ms: i64) -> Result<BTreeMap<Key, Cell>, String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder.read_info().map_err(|e| format!("lightning picture: {e}"))?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(|e| format!("lightning picture: {e}"))?;
    let (w, h) = (info.width as usize, info.height as usize);
    let step = match (info.color_type, info.bit_depth) {
        (png::ColorType::Rgba, png::BitDepth::Eight) => 4,
        (png::ColorType::Rgb, png::BitDepth::Eight) => 3,
        other => return Err(format!("lightning picture: {other:?} pixels")),
    };
    let [_, west, north, _] = bounds;
    let mut out: BTreeMap<Key, Cell> = BTreeMap::new();
    for i in 0..h {
        for j in 0..w {
            let k = (i * w + j) * step;
            let px = [buf[k], buf[k + 1], buf[k + 2], if step == 4 { buf[k + 3] } else { 255 }];
            let Some(n) = afa_count(px) else { continue };
            let lat = north - (i as f64 + 0.5) * res;
            let lon = west + (j as f64 + 0.5) * res;
            let e = out.entry(key_of(lat, lon, time_ms)).or_insert(Cell { n: 0.0, lat, lon });
            if n > e.n {
                *e = Cell { n, lat, lon };
            }
        }
    }
    Ok(out)
}

/// The newest frame EUMETView holds for a layer, from its capabilities' time dimension: "start/end/PT5M".
pub fn latest_frame(caps: &str, layer: &str) -> Option<i64> {
    let at = caps.find(&format!("<Name>{layer}</Name>"))?;
    let rest = &caps[at..];
    let dim = rest.find("<Dimension name=\"time\"")?;
    let body = &rest[dim..];
    let text = &body[body.find('>')? + 1..body.find("</Dimension>")?];
    let end = text.split('/').nth(1)?;
    let t = time::OffsetDateTime::parse(end.trim(), &time::format_description::well_known::Rfc3339).ok()?;
    Some(t.unix_timestamp() * 1000)
}

fn rfc3339(ms: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(ms.div_euclid(1000))
        .ok()
        .and_then(|t| t.format(&time::format_description::well_known::Rfc3339).ok())
        .unwrap_or_default()
}

async fn get(url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let req = http::Request { url, form: None, timeout: TIMEOUT, max_bytes, range: None };
    http::fetch(&req).await.map(|b| b.to_vec())
}

/// What a source has counted, and what it has already read.
#[derive(Default)]
struct Held {
    cells: BTreeMap<Key, Cell>,
    /// GLM files, or Meteosat frames, already counted.
    done: BTreeSet<String>,
}

impl Held {
    /// Adds counts, returning the cells that are new or grew.
    fn add(&mut self, counts: BTreeMap<Key, Cell>) -> Vec<Key> {
        let mut changed = Vec::new();
        for (k, c) in counts {
            let e = self.cells.entry(k).or_insert(Cell { n: 0.0, ..c });
            if c.n > e.n {
                *e = c;
                changed.push(k);
            }
        }
        changed
    }

    fn forget_before(&mut self, ms: i64) {
        self.cells.retain(|k, _| k.2 >= ms);
    }
}

/// GOES's files of the last quarter hour not read yet, counted into cells.
async fn glm_pass(f: &SourceFile, bounds: [f64; 4], held: &mut Held, now: i64) -> Result<BTreeMap<Key, Cell>, String> {
    let since = now - SHOWN_MS;
    let mut keys = Vec::new();
    for t in [since, now] {
        let d = time::OffsetDateTime::from_unix_timestamp(t / 1000).map_err(|e| e.to_string())?;
        let prefix = format!("GLM-L2-LCFA/{}/{:03}/{:02}/", d.year(), d.ordinal(), d.hour());
        let list = get(&format!("{}/?list-type=2&prefix={prefix}", f.url), 4_000_000).await?;
        let text = String::from_utf8_lossy(&list);
        for part in text.split("<Key>").skip(1) {
            if let Some(k) = part.split("</Key>").next() {
                keys.push(k.to_string());
            }
        }
    }
    keys.sort();
    keys.dedup();
    // Each cell's flashes so far, from what was held: a cell's five minutes span fifteen files, read as they come.
    let mut counts: BTreeMap<Key, Cell> = BTreeMap::new();
    for k in keys {
        let Some(start) = glm_start_ms(&k) else { continue };
        if start < since || held.done.contains(&k) {
            continue;
        }
        let bytes = get(&format!("{}/{k}", f.url), 8_000_000).await?;
        for (lat, lon) in glm_flashes(&bytes)? {
            if inside(bounds, lat, lon) {
                let key = key_of(lat, lon, start);
                let held_cell = held.cells.get(&key).copied();
                let c = counts.entry(key).or_insert_with(|| held_cell.unwrap_or(Cell { n: 0.0, lat, lon }));
                // The mean place of its flashes.
                c.lat = (c.lat * f64::from(c.n) + lat) / f64::from(c.n + 1.0);
                c.lon = (c.lon * f64::from(c.n) + lon) / f64::from(c.n + 1.0);
                c.n += 1.0;
            }
        }
        held.done.insert(k);
    }
    Ok(counts)
}

/// Meteosat's frames of the last quarter hour not read yet, counted into cells.
async fn afa_pass(f: &SourceFile, bounds: [f64; 4], held: &mut Held) -> Result<BTreeMap<Key, Cell>, String> {
    let layer = "mtg_fd:li_afa";
    let caps = get(&format!("{}?service=WMS&version=1.3.0&request=GetCapabilities", f.url), 40_000_000).await?;
    let latest = latest_frame(&String::from_utf8_lossy(&caps), layer).ok_or("EUMETView lists no lightning frame")?;
    let [s, w, n, e] = bounds;
    let (width, height) = (((e - w) / AFA_RES).round() as usize, ((n - s) / AFA_RES).round() as usize);
    let mut counts = BTreeMap::new();
    for k in 0..3 {
        let t = latest - k * BUCKET_MS;
        let name = rfc3339(t);
        if held.done.contains(&name) {
            continue;
        }
        let url = format!(
            "{}?service=WMS&version=1.3.0&request=GetMap&layers={layer}&styles=&crs=EPSG:4326&bbox={s},{w},{n},{e}&width={width}&height={height}&format=image/png&transparent=true&time={name}",
            f.url
        );
        let png = get(&url, 40_000_000).await?;
        if !png.starts_with(b"\x89PNG") {
            return Err(format!("EUMETView answered without a picture: {}", String::from_utf8_lossy(&png[..png.len().min(120)]).trim()));
        }
        // A frame is the five minutes before its time.
        counts.extend(afa_cells(&png, bounds, AFA_RES, t - 1)?);
        held.done.insert(name);
    }
    Ok(counts)
}

/// A cell as the live item it is published as.
fn item_of(f: &SourceFile, (la, lo, t): Key, Cell { n, lat, lon }: Cell) -> Item {
    let at = time::OffsetDateTime::from_unix_timestamp((t + BUCKET_MS) / 1000).ok();
    let hhmm = at.map_or(String::new(), |a| format!("{:02}:{:02} UTC", a.hour(), a.minute()));
    let count = if f.format == "li-afa" && n >= 20.0 { "20 or more".to_string() } else { format!("{}", n.round() as u32) };
    Item {
        // Positive, so the id has no sign in it: cells from 90° S and 180° W.
        id: format!("{}-{}-{}", la + 1800, lo + 3600, t / 60_000),
        layer: 0,
        name: "Lightning".into(),
        kind: "flash".into(),
        coords: vec![(lat, lon)],
        tags: vec![("Flashes in 5 min".into(), count), ("Until".into(), hhmm)],
        time_ms: Some(t + BUCKET_MS),
        magnitude: f64::from(n),
        hazard: None,
    }
}

/// Fetches one lightning source every `every`, for as long as the gateway runs.
pub async fn keep(node: Arc<Node>, f: SourceFile) {
    let every = f.every().expect("checked when read");
    crate::sources::lease::turn(&node, &f.id).await;
    tokio::spawn(crate::sources::lease::renew(node.clone(), f.id.clone()));
    let Some(bounds) = f.bounds else {
        return;
    };
    let mut status = Status { state: SourceState::Starting, counts: vec![0; f.layers.len()], ..Default::default() };
    publish(&node, entity_of(&f.id, source_of(&f, &status))).await;
    let mut held = Held::default();
    loop {
        crate::sources::lease::turn(&node, &f.id).await;
        let now = Node::now_ms();
        let got = match f.format.as_str() {
            "glm" => glm_pass(&f, bounds, &mut held, now).await,
            _ => afa_pass(&f, bounds, &mut held).await,
        };
        match got {
            Ok(counts) => {
                let changed = held.add(counts);
                for k in &changed {
                    let item = item_of(&f, *k, held.cells[k]);
                    let expires = (k.2 + BUCKET_MS + SHOWN_MS).max(now + LEAST_SHOWN_MS);
                    if let Some(e) = live_entity(&f, &item, expires) {
                        publish(&node, e).await;
                    }
                }
                // Kept a little longer than shown, so a frame read again late doesn't publish its cells twice.
                held.forget_before(now - 2 * SHOWN_MS - BUCKET_MS);
                // Files and frames older than anything shown are never asked for again: forgotten.
                if held.done.len() > 400 {
                    let keep: Vec<String> = held.done.iter().rev().take(200).cloned().collect();
                    held.done = keep.into_iter().collect();
                }
                status.state = SourceState::Ok;
                status.error.clear();
                status.fetched_ms = now;
                status.counts = vec![held.cells.len() as u32];
                tracing::info!(source = f.id, new = changed.len(), shown = held.cells.len(), "lightning fetched");
            }
            Err(why) => {
                tracing::warn!(source = f.id, why, "lightning fetch failed; keeping what it had");
                status.state = SourceState::Unreachable;
                status.error = why;
            }
        }
        publish(&node, entity_of(&f.id, source_of(&f, &status))).await;
        tokio::time::sleep(every).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glm_file_names_its_start() {
        let k = "GLM-L2-LCFA/2026/308/17/OR_GLM-L2-LCFA_G19_s20263081753400_e20263081754000_c20263081754016.nc";
        // Day 308 of 2026 is 4 November.
        let t = time::OffsetDateTime::from_unix_timestamp(glm_start_ms(k).unwrap() / 1000).unwrap();
        assert_eq!((t.month() as u8, t.day(), t.hour(), t.minute(), t.second()), (11, 4, 17, 53, 40));
    }

    /// A GOES-19 file saved from NOAA's bucket on 2026-11-04 (17:53:40 UTC, 20 s).
    #[test]
    fn a_glm_file_gives_its_flashes() {
        let bytes = std::fs::read(format!("{}/tests/fixtures/weather/glm-g19-20s.nc", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let flashes = glm_flashes(&bytes).unwrap();
        assert!(!flashes.is_empty());
        // GOES-19 sees the Americas from 75° W.
        assert!(flashes.iter().all(|&(lat, lon)| (-82.0..82.0).contains(&lat) && (-160.0..10.0).contains(&lon)), "{:?}", &flashes[..3]);
    }

    #[test]
    fn the_legend_reads_back_into_flash_counts() {
        assert_eq!(afa_count([255, 255, 233, 255]), Some(1.0));
        assert_eq!(afa_count([253, 145, 61, 255]), Some(9.5));
        assert_eq!(afa_count([140, 0, 35, 255]), Some(19.9));
        assert_eq!(afa_count([0, 0, 0, 0]), None, "clear");
        assert_eq!(afa_count([30, 90, 200, 255]), None, "not on the ramp");
    }

    #[test]
    fn counts_fall_into_cells_and_five_minutes() {
        assert_eq!(key_of(31.07, -7.93, 1_793_814_000_000 + 125_000), (621, -159, 1_793_814_000_000));
        let mut held = Held::default();
        let k = (621, -159, 0);
        let c = |n| Cell { n, lat: 31.07, lon: -7.93 };
        assert_eq!(held.add(BTreeMap::from([(k, c(3.0))])), vec![k]);
        assert!(held.add(BTreeMap::from([(k, c(2.0))])).is_empty(), "a smaller count changes nothing");
        assert_eq!(held.add(BTreeMap::from([(k, c(5.0))])), vec![k]);
        held.forget_before(1);
        assert!(held.cells.is_empty());
    }

    #[test]
    fn eumetviews_time_dimension_gives_its_latest_frame() {
        let caps = r#"<Layer><Name>mtg_fd:li_afa</Name><Dimension name="time" default="2026-11-04T16:10:00Z" units="ISO8601">2025-05-30T15:00:00.000Z/2026-11-04T16:10:00.000Z/PT5M</Dimension></Layer>"#;
        assert_eq!(latest_frame(caps, "mtg_fd:li_afa"), Some(1_793_808_600_000));
        assert_eq!(latest_frame(caps, "mtg_fd:other"), None);
    }

    #[test]
    fn a_cell_is_an_item_with_its_count_and_time() {
        let f = SourceFile::parse(
            r#"
id = "lightning-glm"
name = "Lightning"
group = "Weather"
shape = "live"
tier = "perishable"
format = "glm"
url = "https://noaa-goes19.s3.amazonaws.com"
every = "1m"
bounds = [15.0, -130.0, 55.0, -60.0]
licence = "Public domain"
attribution = "NOAA GOES-19 GLM"

[[layers]]
id = "lightning"
name = "Lightning"
style = "point"
"#,
        )
        .unwrap();
        let item = item_of(&f, (621, -159, 1_793_814_000_000), Cell { n: 4.0, lat: 31.07, lon: -7.93 });
        assert_eq!(item.id, "2421-3441-29896900");
        assert_eq!(item.coords[0], (31.07, -7.93), "where it struck in the cell, not the cell's centre");
        assert_eq!(item.time_ms, Some(1_793_814_300_000));
        assert_eq!(item.tags[0].1, "4");
    }

    /// Live: `cargo test -p c2-node --lib lightning_live -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn lightning_live() {
        let file = |format: &str, url: &str, b: &str| {
            SourceFile::parse(&format!(
                "id = \"l\"
name = \"L\"
group = \"Weather\"
shape = \"live\"
tier = \"perishable\"
format = \"{format}\"
url = \"{url}\"
every = \"1m\"
bounds = {b}
licence = \"x\"
attribution = \"x\"
[[layers]]
id = \"lightning\"
name = \"Lightning\"
style = \"point\"
"
            ))
            .unwrap()
        };
        let g = file("glm", "https://noaa-goes19.s3.amazonaws.com", "[15.0, -130.0, 55.0, -60.0]");
        let t0 = std::time::Instant::now();
        let mut held = Held::default();
        let c = glm_pass(&g, g.bounds.unwrap(), &mut held, Node::now_ms()).await.unwrap();
        println!("GLM: {} files, {} cells, {:?}", held.done.len(), c.len(), t0.elapsed());
        let m = file("li-afa", "https://view.eumetsat.int/geoserver/ows", "[15.0, -25.0, 62.0, 45.0]");
        let t0 = std::time::Instant::now();
        let mut held = Held::default();
        let c = afa_pass(&m, m.bounds.unwrap(), &mut held).await.unwrap();
        let max = c.values().map(|x| x.n).fold(0.0f32, f32::max);
        println!("MTG LI: frames {:?}, {} cells, max {max}, {:?}", held.done, c.len(), t0.elapsed());
        for (k, x) in c.iter().take(5) {
            println!("  {:.3} {:.3} t {} n {}", x.lat, x.lon, rfc3339(k.2), x.n);
        }
    }
}
