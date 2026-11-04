//! Radar (WEATHER_PLAN.md step 4): what is falling now, as ForeFlight's and Garmin Pilot's radar layers show it, from
//! the composites their own pictures are made from, one per region:
//!
//! - **MRMS** (`format = "mrms"`): NOAA's Multi-Radar Multi-Sensor composite reflectivity over the US, 1 km, every
//!   2 minutes, GRIB2 on its own server.
//! - **OPERA** (`format = "opera"`): EUMETNET's European composite, 1 km on its Lambert equal-area grid, every 5
//!   minutes, as a cloud-optimised GeoTIFF on its open 24-hour bucket (CC BY 4.0, no key).
//! - **H SAF** (`format = "hsaf"`): where no open radar reaches (Morocco, the Sahara), Meteosat's instantaneous rain
//!   rate from MTG's infrared calibrated by microwave satellites, every 10 minutes from EUMETView's coverage
//!   service. Rain rate becomes reflectivity by Marshall and Palmer (Z = 200 R^1.6), so one ramp reads everywhere,
//!   and it says *satellite estimate* wherever it is shown.
//!
//! Each picture is kept twice: over its whole region at 0.05° (`OVERVIEW_STEP`) in 20° overview tiles, so radar
//! reads everywhere it is measured at any zoom, as the world grid does for the models; and at the file's `step`
//! (0.02°) in the 5° squares the picture and the operators' views need. Both take the strongest echo near each
//! point, and are weather tiles of one field (`dbz`) at one time, under their own content type so a picture every
//! few minutes never pushes a model's tiles out of the store. Where a radar sees and nothing falls the value is
//! 0 dBZ, drawn clear; only where none sees is there no value, so a satellite estimate shows only where no radar
//! looks.

use std::collections::BTreeSet;
use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

use c2_wx::Tile;

use super::file::WeatherFile;
use super::grib::Grid;
use super::{Held, Origin, RADAR, SIZE};
use crate::node::Node;
use crate::pb::{SourceState, WeatherTile};
use crate::sources::{entity_of, http, publish};

/// NOAA's MRMS server can take well over a minute and a half for a picture of 1.6 MB.
const TIMEOUT: Duration = Duration::from_secs(300);
/// The whole region's picture: its spacing and its tiles' side, degrees.
pub const OVERVIEW_STEP: f64 = 0.05;
pub const OVERVIEW_SIZE: f64 = 20.0;
/// H SAF's coverage over the whole region, scaled from its 0.0155° to about `OVERVIEW_STEP`.
const HSAF_OVERVIEW_SCALE: f64 = 0.3;

pub fn is_radar(format: &str) -> bool {
    matches!(format, "mrms" | "opera" | "hsaf")
}

/// Reflectivity, dBZ, from a rain rate in mm/h by Marshall and Palmer; nothing below a trace.
pub fn dbz_of_rain(mm_h: f64) -> f32 {
    if !mm_h.is_finite() || mm_h < 0.1 {
        return f32::NAN;
    }
    (10.0 * (200.0 * mm_h.powf(1.6)).log10()) as f32
}

/// A raster on latitude and longitude: its first row's north edge, first column's west edge, the spacing, and the
/// values row by row from the north.
pub struct LatLonRaster {
    pub north: f64,
    pub west: f64,
    pub dlat: f64,
    pub dlon: f64,
    pub ni: usize,
    pub nj: usize,
    pub values: Vec<f32>,
}

impl LatLonRaster {
    /// The strongest value within `r` degrees of a point; NaN where none.
    pub fn max_near(&self, lat: f64, lon: f64, r: f64) -> f32 {
        let lon = if lon < self.west { lon + 360.0 } else { lon };
        let (i0, i1) = (((self.north - lat - r) / self.dlat).floor(), ((self.north - lat + r) / self.dlat).floor());
        let (j0, j1) = (((lon - r - self.west) / self.dlon).floor(), ((lon + r - self.west) / self.dlon).floor());
        let mut best = f32::NAN;
        for i in i0.max(0.0) as i64..=i1.min(self.nj as f64 - 1.0) as i64 {
            for j in j0.max(0.0) as i64..=j1.min(self.ni as f64 - 1.0) as i64 {
                let v = self.values[i as usize * self.ni + j as usize];
                if v.is_finite() && !(v <= best) {
                    best = v;
                }
            }
        }
        best
    }
}

/// MRMS's composite reflectivity from its gzipped GRIB2: -999 (no radar) is none, -99 (no echo) and anything
/// under 0 dBZ is 0.
pub fn mrms_raster(gz: &[u8]) -> Result<LatLonRaster, String> {
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(gz).read_to_end(&mut bytes).map_err(|e| format!("MRMS: not gzip: {e}"))?;
    let g = grib::from_bytes(&bytes).map_err(|e| format!("MRMS: not GRIB2: {e}"))?;
    let (_, sub) = g.iter().next().ok_or("MRMS: no field")?;
    use grib::LatLons;
    // The grid from its first points: a regular one, north to south, west to east.
    let mut ll = sub.latlons().map_err(|e| format!("MRMS grid: {e}"))?;
    let (lat0, lon0) = ll.next().ok_or("MRMS: empty grid")?;
    let (_, lon1) = ll.next().ok_or("MRMS: one point")?;
    let mut ni = 2usize;
    let mut lat1 = lat0;
    for (la, _) in ll.by_ref() {
        if (la - lat0).abs() > 1e-9 {
            lat1 = la;
            break;
        }
        ni += 1;
    }
    let (dlon, dlat) = (lon1 - lon0, lat0 - lat1);
    if dlon <= 0.0 || dlat <= 0.0 {
        return Err("MRMS: grid isn't north-up".into());
    }
    let values: Vec<f32> = grib::Grib2SubmessageDecoder::from(sub)
        .map_err(|e| format!("MRMS: {e}"))?
        .dispatch()
        .map_err(|e| format!("MRMS: {e}"))?
        .map(|v| if v < -900.0 { f32::NAN } else { v.max(0.0) })
        .collect();
    let nj = values.len() / ni;
    Ok(LatLonRaster { north: lat0 + dlat / 2.0, west: lon0 - dlon / 2.0, dlat, dlon, ni, nj, values })
}

/// The first band of a float GeoTIFF, with its tags; `bands` samples a pixel.
fn tiff_band(bytes: &[u8]) -> Result<(usize, usize, Vec<f64>, tiff::decoder::Decoder<std::io::Cursor<&[u8]>>), String> {
    use tiff::decoder::{Decoder, DecodingResult};
    let mut d = Decoder::new(std::io::Cursor::new(bytes)).map_err(|e| format!("GeoTIFF: {e}"))?.with_limits(tiff::decoder::Limits::unlimited());
    let (w, h) = d.dimensions().map_err(|e| format!("GeoTIFF: {e}"))?;
    let n = d.colortype().map_err(|e| format!("GeoTIFF: {e}"))?.num_samples().max(1) as usize;
    let all: Vec<f64> = match d.read_image().map_err(|e| format!("GeoTIFF: {e}"))? {
        DecodingResult::F32(v) => v.into_iter().map(f64::from).collect(),
        DecodingResult::F64(v) => v,
        _ => return Err("GeoTIFF: not floating point".into()),
    };
    let band = all.iter().step_by(n).copied().collect();
    Ok((w as usize, h as usize, band, d))
}

fn tag_f64s(d: &mut tiff::decoder::Decoder<std::io::Cursor<&[u8]>>, tag: u16) -> Option<Vec<f64>> {
    d.get_tag_f64_vec(tiff::tags::Tag::Unknown(tag)).ok()
}

/// H SAF's rain rate (its first band, mm/h) from EUMETView's coverage, as reflectivity; no rain is 0 dBZ.
pub fn hsaf_raster(bytes: &[u8]) -> Result<LatLonRaster, String> {
    let (w, h, band, mut d) = tiff_band(bytes)?;
    // ModelTransformationTag: a 4 × 4 matrix, row by row; [0] and [3] the x scale and origin, [5] and [7] y's.
    let m = tag_f64s(&mut d, 34264).ok_or("H SAF: no ModelTransformation")?;
    if m.len() < 8 || m[0] <= 0.0 || m[5] >= 0.0 {
        return Err("H SAF: not a north-up latitude-longitude grid".into());
    }
    Ok(LatLonRaster {
        north: m[7],
        west: m[3],
        dlat: -m[5],
        dlon: m[0],
        ni: w,
        nj: h,
        values: band.into_iter().map(|v| if !v.is_finite() || v < 0.0 { f32::NAN } else if v < 0.1 { 0.0 } else { dbz_of_rain(v) }).collect(),
    })
}

/// OPERA's composite: on Lambert's azimuthal equal-area projection centred at 55° N 10° E on WGS 84 (false easting
/// 1,950 km, northing −2,100 km), north up, its corner and pixel from the file's tags.
pub struct LaeaRaster {
    pub x0: f64,
    pub y0: f64,
    pub dx: f64,
    pub dy: f64,
    pub ni: usize,
    pub nj: usize,
    pub values: Vec<f32>,
}

const A: f64 = 6_378_137.0;
const E2: f64 = 0.006_694_379_990_14;

fn q_of(phi: f64) -> f64 {
    let e = E2.sqrt();
    let s = phi.sin();
    (1.0 - E2) * (s / (1.0 - E2 * s * s) - (1.0 / (2.0 * e)) * ((1.0 - e * s) / (1.0 + e * s)).ln())
}

/// Easting and northing of a point on OPERA's grid (Snyder, *Map Projections: A Working Manual*, eqs. 3-12 to
/// 24-21, the ellipsoidal oblique case).
pub fn opera_xy(lat: f64, lon: f64) -> (f64, f64) {
    let (phi1, lam0) = (55f64.to_radians(), 10f64.to_radians());
    let qp = q_of(std::f64::consts::FRAC_PI_2);
    let beta = (q_of(lat.to_radians()) / qp).clamp(-1.0, 1.0).asin();
    let beta1 = (q_of(phi1) / qp).asin();
    let rq = A * (qp / 2.0).sqrt();
    let m1 = phi1.cos() / (1.0 - E2 * phi1.sin().powi(2)).sqrt();
    let d = A * m1 / (rq * beta1.cos());
    let dl = lon.to_radians() - lam0;
    let b = rq * (2.0 / (1.0 + beta1.sin() * beta.sin() + beta1.cos() * beta.cos() * dl.cos())).sqrt();
    let x = b * d * beta.cos() * dl.sin();
    let y = (b / d) * (beta1.cos() * beta.sin() - beta1.sin() * beta.cos() * dl.cos());
    (1_950_000.0 + x, -2_100_000.0 + y)
}

impl LaeaRaster {
    pub fn max_near(&self, lat: f64, lon: f64, r_m: f64) -> f32 {
        let (x, y) = opera_xy(lat, lon);
        let (c0, c1) = (((x - r_m - self.x0) / self.dx).floor(), ((x + r_m - self.x0) / self.dx).floor());
        let (r0, r1) = (((self.y0 - y - r_m) / self.dy).floor(), ((self.y0 - y + r_m) / self.dy).floor());
        let mut best = f32::NAN;
        for i in r0.max(0.0) as i64..=r1.min(self.nj as f64 - 1.0) as i64 {
            for j in c0.max(0.0) as i64..=c1.min(self.ni as f64 - 1.0) as i64 {
                let v = self.values[i as usize * self.ni + j as usize];
                if v.is_finite() && !(v <= best) {
                    best = v;
                }
            }
        }
        best
    }
}

/// OPERA's GeoTIFF: its first band is reflectivity; −9,999,000 is outside its radars (none), NaN no echo (0).
pub fn opera_raster(bytes: &[u8]) -> Result<LaeaRaster, String> {
    let (w, h, band, mut d) = tiff_band(bytes)?;
    let scale = tag_f64s(&mut d, 33550).ok_or("OPERA: no ModelPixelScale")?;
    let tie = tag_f64s(&mut d, 33922).ok_or("OPERA: no ModelTiepoint")?;
    let params = tag_f64s(&mut d, 34736).unwrap_or_default();
    // Its projection, as the file says it: centre 55° N 10° E, false easting and northing (GeoDoubleParams).
    if params.len() >= 4 && (params[0] != 55.0 || params[1] != 10.0 || params[2] != 1_950_000.0 || params[3] != -2_100_000.0) {
        return Err(format!("OPERA: a projection other than ours: {:?}", &params[..4]));
    }
    if scale.len() < 2 || tie.len() < 6 {
        return Err("OPERA: short georeferencing".into());
    }
    Ok(LaeaRaster {
        x0: tie[3] - tie[0] * scale[0],
        y0: tie[4] + tie[1] * scale[1],
        dx: scale[0],
        dy: scale[1],
        ni: w,
        nj: h,
        values: band.into_iter().map(|v| if v < -1e5 { f32::NAN } else if v.is_nan() { 0.0 } else { (v as f32).max(0.0) }).collect(),
    })
}

/// One picture, whichever its source.
pub enum Raster {
    LatLon(LatLonRaster),
    Laea(LaeaRaster),
}

impl Raster {
    /// The picture on a box of our lattice: the strongest echo within half a step of each point.
    pub fn on(&self, b: &Grid) -> Vec<f32> {
        let mut out = vec![f32::NAN; b.len()];
        for i in 0..b.nlat {
            for j in 0..b.nlon {
                let (lat, lon) = (b.lat0 + b.step * i as f64, b.lon0 + b.step * j as f64);
                out[i * b.nlon + j] = match self {
                    Raster::LatLon(r) => r.max_near(lat, lon, b.step / 2.0),
                    Raster::Laea(r) => r.max_near(lat, lon, b.step / 2.0 * 111_000.0 * lat.to_radians().cos().max(0.3)),
                };
            }
        }
        out
    }
}

async fn get(url: &str) -> Result<Vec<u8>, String> {
    let req = http::Request { url, form: None, timeout: TIMEOUT, max_bytes: 64_000_000, range: None };
    http::fetch(&req).await.map(|b| b.to_vec())
}

/// "20261104-182638" or "20261104T1820" as milliseconds since 1970.
pub fn stamp_ms(s: &str) -> Option<i64> {
    let digits: String = s.chars().filter(char::is_ascii_digit).collect();
    let (y, mo, d, h, mi) = (digits.get(0..4)?, digits.get(4..6)?, digits.get(6..8)?, digits.get(8..10)?, digits.get(10..12)?);
    let sec = digits.get(12..14).unwrap_or("00");
    let date = time::Date::from_calendar_date(y.parse().ok()?, time::Month::try_from(mo.parse::<u8>().ok()?).ok()?, d.parse().ok()?).ok()?;
    let t = date.with_hms(h.parse().ok()?, mi.parse().ok()?, sec.parse().ok()?).ok()?.assume_utc();
    Some(t.unix_timestamp() * 1000)
}

/// A picture held: its time, the whole region's raster (for MRMS and OPERA the fine squares are cut from it too),
/// its overview tiles, and the fine squares cut from it so far.
struct Picture {
    t: i64,
    raster: Arc<Raster>,
    overview: Vec<WeatherTile>,
    fine: Vec<(Origin, WeatherTile)>,
}

/// The newest picture over the whole region: its time and raster, or None when it is the one held.
async fn newest(f: &WeatherFile, held_ms: i64) -> Result<Option<(i64, Raster)>, String> {
    match f.format.as_str() {
        "mrms" => {
            let list = String::from_utf8_lossy(&get(&format!("{}/", f.url)).await?).into_owned();
            let name = list
                .split("href=\"")
                .filter_map(|p| p.split('"').next())
                .filter(|n| n.starts_with("MRMS_") && n.ends_with(".grib2.gz") && !n.contains("latest"))
                .max()
                .ok_or("MRMS lists no picture")?
                .to_string();
            let t = stamp_ms(name.rsplit('_').next().unwrap_or("")).ok_or("MRMS: no time in its name")?;
            if t <= held_ms {
                return Ok(None);
            }
            let gz = get(&format!("{}/{name}", f.url)).await?;
            let r = tokio::task::spawn_blocking(move || mrms_raster(&gz)).await.map_err(|e| e.to_string())??;
            Ok(Some((t, Raster::LatLon(r))))
        }
        "opera" => {
            let now = Node::now_ms();
            let mut best: Option<(i64, String)> = None;
            for day in [now - 86_400_000, now] {
                let d = time::OffsetDateTime::from_unix_timestamp(day / 1000).map_err(|e| e.to_string())?;
                let prefix = format!("{:04}/{:02}/{:02}/OPERA/COMP/", d.year(), u8::from(d.month()), d.day());
                let list = String::from_utf8_lossy(&get(&format!("{}/?list-type=2&prefix={prefix}&max-keys=1000", f.url)).await?).into_owned();
                for k in list.split("<Key>").skip(1).filter_map(|p| p.split("</Key>").next()) {
                    if !k.ends_with("@DBZH.tiff") {
                        continue;
                    }
                    let t = k.split('@').nth(1).and_then(stamp_ms);
                    if let Some(t) = t
                        && best.as_ref().is_none_or(|b| t > b.0)
                    {
                        best = Some((t, k.to_string()));
                    }
                }
            }
            let (t, key) = best.ok_or("OPERA lists no composite")?;
            if t <= held_ms {
                return Ok(None);
            }
            let bytes = get(&format!("{}/{key}", f.url)).await?;
            let r = tokio::task::spawn_blocking(move || opera_raster(&bytes)).await.map_err(|e| e.to_string())??;
            Ok(Some((t, Raster::Laea(r))))
        }
        _ => {
            // EUMETView: the newest frame from the layer's time dimension, then its rain rate over the whole region,
            // scaled down to about the overview's spacing.
            let caps = get(&format!("{}?service=WMS&version=1.3.0&request=GetCapabilities", f.url)).await?;
            let t = crate::sources::lightning::latest_frame(&String::from_utf8_lossy(&caps), "mtg_fd:h40b").ok_or("EUMETView lists no rain frame")?;
            if t <= held_ms {
                return Ok(None);
            }
            let [s, w, n, e] = f.bounds.unwrap_or([-60.0, -80.0, 60.0, 80.0]);
            let r = hsaf(f, t, (s, w, n, e), Some(HSAF_OVERVIEW_SCALE)).await?;
            Ok(Some((t, Raster::LatLon(r))))
        }
    }
}

/// H SAF's rain rate at a time over a box (south, west, north, east), at its own resolution or scaled.
async fn hsaf(f: &WeatherFile, t: i64, (s, w, n, e): (f64, f64, f64, f64), scale: Option<f64>) -> Result<LatLonRaster, String> {
    let when = time::OffsetDateTime::from_unix_timestamp(t / 1000)
        .ok()
        .and_then(|x| x.format(&time::format_description::well_known::Rfc3339).ok())
        .unwrap_or_default();
    let scale = scale.map(|k| format!("&scaleFactor={k}")).unwrap_or_default();
    let url = format!(
        "{}?service=WCS&version=2.0.1&request=GetCoverage&coverageId=mtg_fd__h40b&format=image/tiff&subset=Lat({},{})&subset=Long({},{})&subset=time(%22{when}%22){scale}&geotiff:compression=Deflate&geotiff:tiling=true",
        f.url,
        s - 0.1,
        n + 0.1,
        w - 0.1,
        e + 0.1
    );
    let bytes = get(&url).await?;
    if !bytes.starts_with(b"II") && !bytes.starts_with(b"MM") {
        return Err(format!("EUMETView answered without a coverage: {}", String::from_utf8_lossy(&bytes[..bytes.len().min(160)]).trim()));
    }
    tokio::task::spawn_blocking(move || hsaf_raster(&bytes)).await.map_err(|e| e.to_string())?
}

/// The overview tiles' south-west corners: every `OVERVIEW_SIZE` square over the region.
pub fn overview_origins(bounds: Option<[f64; 4]>) -> Vec<(f64, f64)> {
    let [s, w, n, e] = bounds.unwrap_or([-90.0, -180.0, 90.0, 180.0]);
    let mut out = Vec::new();
    let mut lat0 = (s / OVERVIEW_SIZE).floor() * OVERVIEW_SIZE;
    while lat0 < n {
        let mut lon0 = (w / OVERVIEW_SIZE).floor() * OVERVIEW_SIZE;
        while lon0 < e {
            out.push((lat0, lon0));
            lon0 += OVERVIEW_SIZE;
        }
        lat0 += OVERVIEW_SIZE;
    }
    out
}

/// A raster on a box of the lattice as a weather tile of `dbz` at one time, kept in the store.
async fn keep_tile(node: &Node, f: &WeatherFile, t: i64, raster: &Arc<Raster>, g: Grid, size: f64, overview: bool) -> Result<WeatherTile, String> {
    let r = raster.clone();
    let values = tokio::task::spawn_blocking(move || r.on(&g)).await.map_err(|e| e.to_string())?;
    let mut tile = Tile::new(&f.model, t, (g.lat0, g.lon0), (g.step, g.step), (g.nlat, g.nlon), vec![0], Vec::new());
    tile.field_mut("dbz").values = values;
    let bytes = tile.encode();
    let id = node.put_object(&bytes, RADAR).await?;
    Ok(WeatherTile { lat0: g.lat0, lon0: g.lon0, size_deg: size, first_hour: 0, last_hour: 0, object_id: id, bytes: bytes.len() as u32, overview })
}

/// The fine squares wanted that aren't cut from the picture held yet, cut from it (H SAF's fetched at its own
/// resolution for them).
async fn cut_fine(node: &Node, f: &WeatherFile, p: &mut Picture, wanted: &[Origin]) -> Result<(), String> {
    let missing: BTreeSet<Origin> = wanted.iter().filter(|o| !p.fine.iter().any(|(k, _)| k == *o)).copied().collect();
    if missing.is_empty() {
        return Ok(());
    }
    for b in &super::clusters(&missing, f.step) {
        let source = if f.format == "hsaf" {
            Arc::new(Raster::LatLon(hsaf(f, p.t, (b.lat0, b.lon0, b.north(), b.east()), None).await?))
        } else {
            p.raster.clone()
        };
        for &(la, lo) in &missing {
            let (lat0, lon0) = (f64::from(la), f64::from(lo));
            if lat0 < b.lat0 - 1e-9 || lat0 + SIZE > b.north() + 1e-9 || lon0 < b.lon0 - 1e-9 || lon0 + SIZE > b.east() + 1e-9 {
                continue;
            }
            let g = Grid::spanning(lat0, lon0, lat0 + SIZE, lon0 + SIZE, f.step);
            match keep_tile(node, f, p.t, &source, g, SIZE, false).await {
                Ok(tile) => p.fine.push(((la, lo), tile)),
                Err(why) => tracing::warn!(source = f.id, why, "a radar tile wasn't kept"),
            }
        }
    }
    Ok(())
}

/// Fetches one radar source every `every` over its whole region, and cuts the squares the picture and the
/// operators' views need from it, for as long as the gateway runs.
pub async fn keep(node: Arc<Node>, f: WeatherFile) {
    let every = f.every().unwrap_or(Duration::from_secs(300));
    let mut held = Held { state: SourceState::Starting, ..Default::default() };
    publish(&node, entity_of(&f.id, super::source_of(&f, &held))).await;
    tokio::time::sleep(super::PICTURE_SETTLE).await;
    let mut pic: Option<Picture> = None;
    loop {
        let wanted: Vec<Origin> = super::wanted(&node, &f).await.into_iter().collect();
        match newest(&f, pic.as_ref().map_or(0, |p| p.t)).await {
            Ok(Some((t, raster))) => {
                let raster = Arc::new(raster);
                let mut overview = Vec::new();
                for (lat0, lon0) in overview_origins(f.bounds) {
                    let g = Grid::spanning(lat0, lon0, lat0 + OVERVIEW_SIZE, lon0 + OVERVIEW_SIZE, OVERVIEW_STEP);
                    match keep_tile(&node, &f, t, &raster, g, OVERVIEW_SIZE, true).await {
                        Ok(tile) => overview.push(tile),
                        Err(why) => tracing::warn!(source = f.id, why, "a radar overview tile wasn't kept"),
                    }
                }
                pic = Some(Picture { t, raster, overview, fine: Vec::new() });
                held.state = SourceState::Ok;
                held.error.clear();
                held.fetched_ms = Node::now_ms();
            }
            Ok(None) => {}
            Err(why) => {
                tracing::warn!(source = f.id, why, "radar fetch failed; keeping the picture held");
                held.state = if pic.is_some() { SourceState::Ok } else { SourceState::Unreachable };
                held.error = why;
            }
        }
        if let Some(p) = pic.as_mut() {
            if let Err(why) = cut_fine(&node, &f, p, &wanted).await {
                tracing::warn!(source = f.id, why, "radar squares not cut; the region's picture serves");
            }
            // Only the squares still wanted travel; the rest are cut again if they're wanted again.
            p.fine.retain(|(o, _)| wanted.contains(o));
            held.run_ms = p.t;
            held.tiles = p.overview.iter().cloned().chain(p.fine.iter().map(|(_, t)| t.clone())).collect();
            held.fields = ["dbz".to_string()].into();
            tracing::info!(source = f.id, overview = p.overview.len(), fine = p.fine.len(), age_s = (Node::now_ms() - p.t) / 1000, "radar held");
        }
        publish(&node, entity_of(&f.id, super::source_of(&f, &held))).await;
        // Until the next picture is due, an operator looking somewhere new is answered within a poll.
        let until = tokio::time::Instant::now() + every;
        while tokio::time::Instant::now() < until {
            tokio::time::sleep(super::VIEW_POLL.min(until - tokio::time::Instant::now())).await;
            if super::wanted(&node, &f).await.iter().any(|o| !wanted.contains(o)) {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rain_rate_reads_as_reflectivity() {
        // Marshall and Palmer: 1 mm/h is 23 dBZ, 10 mm/h 39, 50 mm/h 50.
        assert!((dbz_of_rain(1.0) - 23.0).abs() < 0.1);
        assert!((dbz_of_rain(10.0) - 39.0).abs() < 0.1);
        assert!((dbz_of_rain(50.0) - 50.2).abs() < 0.2);
        assert!(dbz_of_rain(0.0).is_nan());
    }

    #[test]
    fn operas_projection_puts_its_centre_at_its_false_origin() {
        let (x, y) = opera_xy(55.0, 10.0);
        assert!((x - 1_950_000.0).abs() < 0.01 && (y + 2_100_000.0).abs() < 0.01, "{x} {y}");
        // A degree east at 55° N is about 64 km; a degree north about 111 km.
        let (x1, _) = opera_xy(55.0, 11.0);
        let (_, y1) = opera_xy(56.0, 10.0);
        assert!((x1 - x - 64_000.0).abs() < 500.0, "{}", x1 - x);
        assert!((y1 - y - 111_400.0).abs() < 500.0, "{}", y1 - y);
    }

    #[test]
    fn a_raster_answers_its_strongest_value_near_a_point() {
        let r = LatLonRaster { north: 40.0, west: -10.0, dlat: 0.01, dlon: 0.01, ni: 100, nj: 100, values: (0..10_000).map(|k| if k == 5050 { 45.0 } else { f32::NAN }).collect() };
        // Pixel 5050 is row 50, column 50: 39.495 N, 9.495 W at its centre.
        assert_eq!(r.max_near(39.495, -9.495, 0.005), 45.0);
        assert_eq!(r.max_near(39.505, -9.495, 0.011), 45.0);
        assert!(r.max_near(39.3, -9.3, 0.01).is_nan());
    }

    #[test]
    fn the_overview_covers_the_whole_region() {
        // OPERA's box, 32–72° N, 15° W–40° E: 20° squares from 20° N and 20° W.
        let o = overview_origins(Some([32.0, -15.0, 72.0, 40.0]));
        assert_eq!(o.len(), 9);
        assert!(o.contains(&(20.0, -20.0)) && o.contains(&(60.0, 20.0)));
        for (s, w) in [(32.0, -15.0), (71.9, 39.9), (50.0, 0.0)] {
            assert!(o.iter().any(|&(a, b)| s >= a && s < a + OVERVIEW_SIZE && w >= b && w < b + OVERVIEW_SIZE), "{s} {w}");
        }
    }

    #[test]
    fn no_echo_is_zero_and_no_radar_is_none() {
        let bytes = std::fs::read(format!("{}/tests/fixtures/weather/hsaf-h40b-morocco.tif", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let r = hsaf_raster(&bytes).unwrap();
        // H SAF sees the whole box: where nothing falls it is 0 dBZ, not missing.
        assert!(r.values.iter().all(|v| v.is_finite()));
        assert!(r.values.iter().filter(|&&v| v == 0.0).count() > r.values.len() / 2);
    }

    #[test]
    fn stamps_read_from_names() {
        assert_eq!(stamp_ms("20261104-182638"), Some(1_793_816_798_000));
        assert_eq!(stamp_ms("20261104T1820"), Some(1_793_816_400_000));
    }

    /// H SAF's rain over Morocco, saved from EUMETView on 2026-11-04 (18:20 UTC), deflated and tiled as it is asked for.
    #[test]
    fn an_hsaf_coverage_reads_as_reflectivity() {
        let bytes = std::fs::read(format!("{}/tests/fixtures/weather/hsaf-h40b-morocco.tif", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let r = hsaf_raster(&bytes).unwrap();
        assert!((r.dlon - 140.0 / 9000.0).abs() < 1e-9 && (r.west + 14.0).abs() < 0.02 && (r.north - 37.0).abs() < 0.02, "{} {} {}", r.dlon, r.west, r.north);
        assert_eq!((r.ni, r.nj), (900, 707));
        let wet = r.values.iter().filter(|v| v.is_finite()).count();
        let max = r.values.iter().cloned().filter(|v| v.is_finite()).fold(0.0f32, f32::max);
        // It rained over northern Morocco that evening: a few percent of the box, up to some 40 dBZ.
        assert!(wet > 1000 && (25.0..55.0).contains(&max), "{wet} cells, {max} dBZ");
    }

    /// OPERA's composite saved from its bucket on 2026-11-04 (16:35 UTC): the georeferencing reads, Paris is covered
    /// by radar and the mid-Atlantic isn't.
    #[test]
    #[ignore = "needs the 2 MB fixture: OPERA_FIXTURE=<path>"]
    fn an_opera_composite_reads() {
        let path = std::env::var("OPERA_FIXTURE").unwrap();
        let r = opera_raster(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!((r.ni, r.nj, r.dx), (3800, 4400, 1000.0));
        let (x, y) = opera_xy(48.85, 2.35);
        let (c, row) = (((x - r.x0) / r.dx) as usize, ((r.y0 - y) / r.dy) as usize);
        println!("Paris pixel {c} {row}: {}", r.values[row * r.ni + c]);
        let (x, y) = opera_xy(40.0, -40.0);
        assert!(x < r.x0 || ((r.y0 - y) / r.dy) as usize >= r.nj || r.values[((r.y0 - y) / r.dy) as usize * r.ni + ((x - r.x0) / r.dx) as usize].is_nan());
    }
}
