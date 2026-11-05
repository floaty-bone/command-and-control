//! Each model's own way to its numbers, and its parameters mapped to our field names (`c2_wx::FIELDS`).
//!
//! - **GFS** through NOMADS's GRIB filter: the server cuts the box and the fields, so one forecast hour over a
//!   1,000 km box is about 180 KB. The 1° world grid comes the same way from the 1° filter.
//! - **ECMWF** open data: one file per forecast hour for the world, with an index of where each field's bytes
//!   are, so each field is fetched alone by byte range and cropped here. Its world fields give the 1° grid too.

use std::time::Duration;

use serde::Deserialize;

use super::grib::{self, Grid, Message};
use crate::sources::http;

/// One field at one forecast hour on a grid: what it is in our names, the level's index (None at the surface) and
/// its values.
#[derive(Debug, Clone)]
pub struct Layer {
    pub field: &'static str,
    pub level: Option<usize>,
    pub grid: Grid,
    pub values: Vec<f32>,
}

const TIMEOUT: Duration = Duration::from_secs(90);
/// Room for a 0.25° world field, a 1,500 km box of every field, and DAFS's turbulence on its levels to FL180.
const MAX_BYTES: usize = 64_000_000;
/// Between requests to one server, so a run's hundred requests don't trip its rate limit (NOMADS allows about
/// 120 a minute).
pub const SPACING: Duration = Duration::from_millis(600);

/// A run's date and hour as the servers spell them: "20261104", "06".
pub fn run_parts(run_ms: i64) -> (String, String) {
    let t = time::OffsetDateTime::from_unix_timestamp(run_ms.div_euclid(1000)).unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    (
        format!("{:04}{:02}{:02}", t.year(), u8::from(t.month()), t.day()),
        format!("{:02}", t.hour()),
    )
}

pub(super) async fn get(url: &str, range: Option<(u64, u64)>) -> Result<Vec<u8>, String> {
    let req = http::Request {
        url,
        form: None,
        timeout: TIMEOUT,
        max_bytes: MAX_BYTES,
        range,
    };
    // A dropped connection or a busy server is tried again, twice, after 2 s then 8 s: one of a run's thousand
    // requests failing shouldn't cost the run. A 4xx (the file isn't out yet) is an answer, not a failure.
    let mut wait = Duration::from_secs(2);
    for attempt in 0.. {
        match http::fetch(&req).await {
            Ok(b) => return Ok(b.to_vec()),
            Err(why) if attempt < 2 && !why.starts_with('4') => {
                tracing::debug!(why, attempt, "weather request failed; trying again");
                tokio::time::sleep(wait).await;
                wait *= 4;
            }
            Err(why) => return Err(why),
        }
    }
    unreachable!("the loop returns")
}

/// Our name for a GRIB2 parameter on a surface, the level's index when it is on a pressure level, and the factor
/// it is multiplied by into our unit. NCEP's and ECMWF's codes agree on these, so one table serves both.
fn name_of(m: &Message, levels: &[u16]) -> Option<(&'static str, Option<usize>, f32)> {
    let level_of = |pa: f64| levels.iter().position(|&l| (f64::from(l) * 100.0 - pa).abs() < 1.0);
    let key = (m.discipline, m.category, m.number);
    match m.surface {
        100 => {
            let l = level_of(m.surface_value)?;
            let name = match key {
                (0, 2, 2) => "u",
                (0, 2, 3) => "v",
                (0, 0, 0) => "t",
                (0, 1, 1) => "rh",
                (0, 3, 5) => "gh",
                (0, 2, 8) => "w",
                (0, 6, 1) => "cc",
                _ => return None,
            };
            Some((name, Some(l), 1.0))
        }
        103 if (m.surface_value - 10.0).abs() < 1e-6 => match key {
            (0, 2, 2) => Some(("u10", None, 1.0)),
            (0, 2, 3) => Some(("v10", None, 1.0)),
            (0, 2, 22) => Some(("gust", None, 1.0)),
            _ => None,
        },
        103 if (m.surface_value - 2.0).abs() < 1e-6 => (key == (0, 0, 0)).then_some(("t2", None, 1.0)),
        1 => match key {
            (0, 2, 22) => Some(("gust", None, 1.0)),
            (0, 19, 0) => Some(("vis", None, 1.0)),
            (0, 7, 6) => Some(("cape", None, 1.0)),
            // kg m⁻² s⁻¹ is mm a second.
            (0, 1, 7) | (0, 1, 52) => Some(("prate", None, 3600.0)),
            (0, 3, 5) => Some(("orog", None, 1.0)),
            _ => None,
        },
        101 => matches!(key, (0, 3, 1) | (0, 3, 0)).then_some(("pmsl", None, 0.01)),
        // RTMA's total cloud is over the atmosphere as one layer; its ceiling a height of its own.
        200 => (key == (0, 6, 1)).then_some(("tcc", None, 1.0)),
        10 => match key {
            (0, 6, 1) => Some(("tcc", None, 1.0)),
            // Composite reflectivity the model simulates (REFC): the forecast radar EFBs show past now.
            (0, 16, 196) => Some(("dbz", None, 1.0)),
            _ => None,
        },
        214 => (key == (0, 6, 3)).then_some(("lcc", None, 1.0)),
        224 => (key == (0, 6, 4)).then_some(("mcc", None, 1.0)),
        234 => (key == (0, 6, 5)).then_some(("hcc", None, 1.0)),
        215 => matches!(key, (0, 3, 5) | (0, 6, 13)).then_some(("ceil", None, 1.0)),
        _ => None,
    }
}

/// The fields in a GFS answer, in our names. Where a field comes both as a value at the hour and as an average
/// over the hours before (rain, cloud), the value at the hour is taken.
pub fn map_gfs(messages: Vec<Message>, levels: &[u16], grid: Grid) -> Vec<Layer> {
    let mut out: Vec<(Layer, u16)> = Vec::new();
    // Cloud tops (WEATHER_PLAN.md step 4): the pressure at the top of each cloud layer the model gives (low,
    // middle, high, convective), the highest of them as a height at the standard atmosphere, where any is.
    let tops: Vec<&Message> = messages.iter().filter(|m| (m.discipline, m.category, m.number) == (0, 3, 0) && matches!(m.surface, 213 | 223 | 233 | 243)).collect();
    if !tops.is_empty() {
        let values: Vec<f32> = (0..grid.len())
            .map(|k| {
                let p = tops.iter().map(|m| m.values[k]).filter(|v| v.is_finite() && *v > 1_000.0).fold(f32::INFINITY, f32::min);
                if p.is_finite() { (44_330.8 * (1.0 - (f64::from(p) / 101_325.0).powf(0.190_263))) as f32 } else { f32::NAN }
            })
            .collect();
        out.push((Layer { field: "ctop", level: None, grid, values }, 0));
    }
    for m in messages {
        let Some((field, level, factor)) = name_of(&m, levels) else {
            continue;
        };
        let values: Vec<f32> = m.values.iter().map(|v| v * factor).collect();
        match out.iter_mut().find(|(l, _)| l.field == field && l.level == level) {
            Some((held, template)) if *template != 0 && m.template == 0 => {
                held.values = values;
                *template = 0;
            }
            Some(_) => {}
            None => out.push((Layer { field, level, grid, values }, m.template)),
        }
    }
    out.into_iter().map(|(l, _)| l).collect()
}

/// What GFS is asked for: every field we keep, on the levels named.
fn gfs_query(levels: &[u16], overview: bool) -> String {
    let vars: &[&str] = if overview {
        // What the world grid keeps, and what its icing, turbulence and thunderstorm risk are worked out from.
        &["UGRD", "VGRD", "HGT", "TMP", "RH", "VVEL", "GUST", "VIS", "LCDC", "MCDC", "HCDC", "TCDC", "PRATE", "CAPE", "REFC", "PRES"]
    } else {
        &["UGRD", "VGRD", "TMP", "RH", "HGT", "VVEL", "TCDC", "GUST", "VIS", "LCDC", "MCDC", "HCDC", "CAPE", "PRATE", "PRMSL", "REFC", "PRES"]
    };
    let mut q = String::new();
    for v in vars {
        q.push_str(&format!("&var_{v}=on"));
    }
    for l in levels {
        q.push_str(&format!("&lev_{l}_mb=on"));
    }
    let surfaces: &[&str] = if overview {
        &[
            "10_m_above_ground",
            "2_m_above_ground",
            "surface",
            "low_cloud_layer",
            "middle_cloud_layer",
            "high_cloud_layer",
            "entire_atmosphere",
            "cloud_ceiling",
            "low_cloud_top_level",
            "middle_cloud_top_level",
            "high_cloud_top_level",
            "convective_cloud_top_level",
        ]
    } else {
        &[
            "10_m_above_ground",
            "2_m_above_ground",
            "surface",
            "mean_sea_level",
            "low_cloud_layer",
            "middle_cloud_layer",
            "high_cloud_layer",
            "entire_atmosphere",
            "cloud_ceiling",
            "low_cloud_top_level",
            "middle_cloud_top_level",
            "high_cloud_top_level",
            "convective_cloud_top_level",
        ]
    };
    for s in surfaces {
        q.push_str(&format!("&lev_{s}=on"));
    }
    q
}

/// The NOMADS filter's address for one forecast hour of a run, cut to `grid` (none: the world).
pub fn gfs_url(base: &str, run_ms: i64, hour: u16, levels: &[u16], grid: Option<&Grid>, overview: bool) -> String {
    let (day, hh) = run_parts(run_ms);
    let res = if overview { "1p00" } else { "0p25" };
    let mut url = format!(
        "{base}?dir=%2Fgfs.{day}%2F{hh}%2Fatmos&file=gfs.t{hh}z.pgrb2.{res}.f{hour:03}{}",
        gfs_query(levels, overview)
    );
    if let Some(g) = grid {
        url.push_str(&format!(
            "&subregion=&toplat={}&leftlon={}&rightlon={}&bottomlat={}",
            g.north(),
            g.lon0,
            g.east(),
            g.lat0
        ));
    }
    url
}

/// The NOMADS filter's address for a surface model's hour over a box (WEATHER_PLAN.md step 4): HRRR's 2D fields
/// (CONUS, 3 km, hourly runs to 18 h) or RTMA's analysis (CONUS, 2.5 km, every hour), the surface flight bags show
/// over the US.
pub fn surface_url(format: &str, base: &str, run_ms: i64, hour: u16, g: &Grid) -> String {
    let (day, hh) = run_parts(run_ms);
    let (dir, file, vars, levels): (String, String, &[&str], &[&str]) = if format == "rtma-filter" {
        (
            format!("%2Frtma2p5.{day}"),
            format!("rtma2p5.t{hh}z.2dvaranl_ndfd.grb2_wexp"),
            &["UGRD", "VGRD", "GUST", "TMP", "DPT", "VIS", "CEIL", "TCDC", "HGT"],
            &["10_m_above_ground", "2_m_above_ground", "surface", "cloud_ceiling", "entire_atmosphere_(considered_as_a_single_layer)"],
        )
    } else {
        (
            format!("%2Fhrrr.{day}%2Fconus"),
            format!("hrrr.t{hh}z.wrfsfcf{hour:02}.grib2"),
            &["UGRD", "VGRD", "GUST", "TMP", "VIS", "HGT", "TCDC", "REFC", "PRATE", "CAPE"],
            &["10_m_above_ground", "2_m_above_ground", "surface", "cloud_ceiling", "entire_atmosphere"],
        )
    };
    let mut url = format!("{base}?dir={dir}&file={file}");
    for v in vars {
        url.push_str(&format!("&var_{v}=on"));
    }
    for l in levels {
        url.push_str(&format!("&lev_{l}=on"));
    }
    url.push_str(&format!("&subregion=&toplat={}&leftlon={}&rightlon={}&bottomlat={}", g.north(), g.lon0, g.east(), g.lat0));
    url
}

/// A surface model's hour over a box: its Lambert grid put on the box, each point the mean of the model's in it.
pub async fn surface_hour(url: &str, grid: Grid) -> Result<Vec<Layer>, String> {
    let body = get(url, None).await?;
    if !body.starts_with(b"GRIB") {
        let head = String::from_utf8_lossy(&body[..body.len().min(120)]).replace('\n', " ");
        return Err(format!("NOMADS answered without GRIB: {}", head.trim()));
    }
    let messages = tokio::task::spawn_blocking(move || grib::decode_nearest(&body, &grid)).await.map_err(|e| e.to_string())??;
    Ok(map_gfs(messages, &[], grid))
}

/// One GFS forecast hour over a box (or the world, for the 1° grid).
pub async fn gfs_hour(url: &str, levels: &[u16], grid: Grid) -> Result<Vec<Layer>, String> {
    let body = get(url, None).await?;
    if !body.starts_with(b"GRIB") {
        let head = String::from_utf8_lossy(&body[..body.len().min(120)]).replace('\n', " ");
        return Err(format!("NOMADS answered without GRIB: {}", head.trim()));
    }
    let messages = grib::decode(&body, &grid)?;
    Ok(map_gfs(messages, levels, grid))
}

/// One line of ECMWF's index: where a field's bytes are in the hour's file.
#[derive(Debug, Clone, Deserialize)]
pub struct IndexLine {
    pub param: String,
    pub levtype: String,
    #[serde(default)]
    pub levelist: Option<String>,
    #[serde(rename = "_offset")]
    pub offset: u64,
    #[serde(rename = "_length")]
    pub length: u64,
}

/// ECMWF's parameter names for ours, with the factor into our unit.
fn ecmwf_name(line: &IndexLine, levels: &[u16]) -> Option<(&'static str, Option<usize>, f32)> {
    match line.levtype.as_str() {
        "pl" => {
            let level: u16 = line.levelist.as_deref()?.parse().ok()?;
            let l = levels.iter().position(|&x| x == level)?;
            let name = match line.param.as_str() {
                "u" => "u",
                "v" => "v",
                "t" => "t",
                "r" => "rh",
                "gh" => "gh",
                "w" => "w",
                _ => return None,
            };
            Some((name, Some(l), 1.0))
        }
        "sfc" => {
            let (name, factor) = match line.param.as_str() {
                "10u" => ("u10", 1.0),
                "10v" => ("v10", 1.0),
                "10fg" => ("gust", 1.0),
                "2t" => ("t2", 1.0),
                // Cloud cover as a fraction; ours is a percentage.
                "lcc" => ("lcc", 100.0),
                "mcc" => ("mcc", 100.0),
                "hcc" => ("hcc", 100.0),
                "tcc" => ("tcc", 100.0),
                "mucape" => ("cape", 1.0),
                "tprate" => ("prate", 3600.0),
                "msl" => ("pmsl", 0.01),
                _ => return None,
            };
            Some((name, None, factor))
        }
        _ => None,
    }
}

/// The address of one forecast hour's file (`.grib2`) or index (`.index`), for a run at 00 or 12 UTC (whose
/// stream is `oper`; 06 and 18 are `scda`).
pub fn ecmwf_url(base: &str, run_ms: i64, hour: u16, ext: &str) -> String {
    let (day, hh) = run_parts(run_ms);
    let stream = if hh == "06" || hh == "18" { "scda" } else { "oper" };
    format!("{base}/{day}/{hh}z/ifs/0p25/{stream}/{day}{hh}0000-{hour}h-{stream}-fc.{ext}")
}

pub fn read_index(text: &str) -> Vec<IndexLine> {
    text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

/// The world at 0.25°, as ECMWF's open data is laid out.
pub fn world_quarter() -> Grid {
    Grid::spanning(-90.0, -180.0, 90.0, 179.75, 0.25)
}

/// One ECMWF forecast hour: every field we keep, each fetched alone by its byte range, on the world's 0.25° grid.
/// The caller crops it.
pub async fn ecmwf_hour(base: &str, run_ms: i64, hour: u16, levels: &[u16]) -> Result<Vec<Layer>, String> {
    let index = get(&ecmwf_url(base, run_ms, hour, "index"), None).await?;
    let lines = read_index(&String::from_utf8_lossy(&index));
    if lines.is_empty() {
        return Err("ECMWF's index for the hour is empty".into());
    }
    let grid = world_quarter();
    let file = ecmwf_url(base, run_ms, hour, "grib2");
    let mut out = Vec::new();
    for line in &lines {
        let Some((field, level, factor)) = ecmwf_name(line, levels) else {
            continue;
        };
        if line.length == 0 {
            continue;
        }
        let bytes = get(&file, Some((line.offset, line.offset + line.length - 1))).await?;
        let mut messages = grib::decode(&bytes, &grid)?;
        let Some(m) = messages.pop() else {
            return Err(format!("ECMWF's {} held no field", line.param));
        };
        out.push(Layer {
            field,
            level,
            grid,
            values: m.values.into_iter().map(|v| v * factor).collect(),
        });
        tokio::time::sleep(SPACING / 6).await;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gfs_answer_maps_to_our_fields_taking_the_value_at_the_hour() {
        let bytes = std::fs::read(format!("{}/tests/fixtures/weather/gfs-f006.grib2", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let grid = Grid::spanning(30.0, -9.0, 32.0, -7.0, 0.25);
        let levels = [850, 700, 500];
        let layers = map_gfs(grib::decode(&bytes, &grid).unwrap(), &levels, grid);
        let names: std::collections::BTreeSet<_> = layers.iter().map(|l| (l.field, l.level)).collect();
        for want in [("u", Some(0)), ("v", Some(2)), ("gh", Some(1)), ("w", Some(0)), ("cc", Some(1)), ("rh", Some(2))] {
            assert!(names.contains(&want), "{want:?} in {names:?}");
        }
        for want in ["u10", "v10", "gust", "t2", "vis", "cape", "prate", "pmsl", "orog", "ceil"] {
            assert!(names.contains(&(want, None)), "{want} in {names:?}");
        }
        // Each field once, though the answer had rain twice (at the hour and averaged).
        assert_eq!(layers.iter().filter(|l| l.field == "prate").count(), 1);
        // Pressure in hPa.
        let p = layers.iter().find(|l| l.field == "pmsl").unwrap();
        let k = grid.index_of(31.0, -8.0).unwrap();
        assert!((p.values[k] - 1018.2886).abs() < 0.01, "{}", p.values[k]);
    }

    #[test]
    fn the_urls_are_the_servers_own() {
        let run = 1_793_664_000_000; // 2026-11-03 00:00 UTC
        assert_eq!(run_parts(run), ("20261103".into(), "00".into()));
        let g = Grid::spanning(26.5, -13.25, 35.75, -2.5, 0.25);
        let u = gfs_url("https://nomads.ncep.noaa.gov/cgi-bin/filter_gfs_0p25.pl", run, 6, &[850], Some(&g), false);
        assert!(u.starts_with("https://nomads.ncep.noaa.gov/cgi-bin/filter_gfs_0p25.pl?dir=%2Fgfs.20261103%2F00%2Fatmos&file=gfs.t00z.pgrb2.0p25.f006&var_UGRD=on"));
        assert!(u.contains("&lev_850_mb=on") && u.ends_with("&subregion=&toplat=35.75&leftlon=-13.25&rightlon=-2.5&bottomlat=26.5"), "{u}");
        assert_eq!(
            ecmwf_url("https://data.ecmwf.int/forecasts", run, 6, "index"),
            "https://data.ecmwf.int/forecasts/20261103/00z/ifs/0p25/oper/20261103000000-6h-oper-fc.index"
        );
        assert!(ecmwf_url("https://x", run + 6 * 3_600_000, 0, "grib2").contains("/06z/ifs/0p25/scda/"));
    }

    #[test]
    fn ecmwfs_index_picks_our_fields() {
        let text = r#"{"domain": "g", "levtype": "pl", "levelist": "850", "param": "u", "_offset": 0, "_length": 10}
{"domain": "g", "levtype": "pl", "levelist": "10", "param": "u", "_offset": 10, "_length": 10}
{"domain": "g", "levtype": "sfc", "param": "lcc", "_offset": 20, "_length": 10}
{"domain": "g", "levtype": "sfc", "param": "ssrd", "_offset": 30, "_length": 10}
not json"#;
        let lines = read_index(text);
        assert_eq!(lines.len(), 4);
        let picked: Vec<_> = lines.iter().filter_map(|l| ecmwf_name(l, &[1000, 850])).collect();
        assert_eq!(picked, vec![("u", Some(1), 1.0), ("lcc", None, 100.0)]);
    }
}

#[cfg(test)]
mod surface_tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/tests/fixtures/weather/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    #[test]
    fn hrrr_and_rtma_lambert_grids_land_on_the_lattice_with_every_surface_field() {
        // Saved over 39–40° N 105–104° W: Colorado's Front Range.
        let grid = Grid::spanning(39.0, -105.0, 40.0, -104.0, 0.05);
        for (name, want) in [("hrrr-f001.grib2", &["u10", "v10", "gust", "t2", "vis", "ceil", "tcc", "dbz", "prate", "cape", "orog"][..]), ("rtma-anl.grib2", &["u10", "v10", "gust", "t2", "vis", "ceil", "tcc", "orog"][..])] {
            let layers = map_gfs(grib::decode_nearest(&fixture(name), &grid).unwrap(), &[], grid);
            for f in want {
                let l = layers.iter().find(|l| l.field == *f).unwrap_or_else(|| panic!("{name}: no {f}"));
                // The box's edge points may fall outside the cut; the inside is filled.
                let inside = (2..grid.nlat - 2).flat_map(|i| (2..grid.nlon - 2).map(move |j| i * grid.nlon + j));
                // A clear sky has no ceiling: missing there, as the model leaves it.
                if *f != "ceil" {
                    assert!(inside.clone().all(|k| l.values[k].is_finite()), "{name}: {f} has holes");
                }
            }
            let t2 = layers.iter().find(|l| l.field == "t2").unwrap();
            let k = grid.index_of(39.5, -104.5).unwrap();
            assert!((230.0..320.0).contains(&t2.values[k]), "{name}: t2 {}", t2.values[k]);
            let orog = layers.iter().find(|l| l.field == "orog").unwrap();
            assert!((1_500.0..2_500.0).contains(&orog.values[k]), "{name}: the ground at Denver {}", orog.values[k]);
        }
    }

    #[test]
    fn cloud_tops_are_the_highest_layers_top_as_a_height() {
        let grid = Grid::spanning(0.0, 0.0, 0.0, 0.25, 0.25);
        let top = |surface: u8, pa: f32| Message { discipline: 0, category: 3, number: 0, surface, surface_value: 0.0, template: 8, values: vec![pa, f32::NAN] };
        let layers = map_gfs(vec![top(213, 85_000.0), top(233, 30_000.0), top(243, f32::NAN)], &[], grid);
        let ctop = layers.iter().find(|l| l.field == "ctop").unwrap();
        // 300 hPa is 9,164 m at the standard atmosphere; no cloud reported is none.
        assert!((ctop.values[0] - 9_164.0).abs() < 5.0, "{}", ctop.values[0]);
        assert!(ctop.values[1].is_nan());
    }

    #[test]
    fn a_surface_models_filter_asks_for_its_own_file_and_the_box() {
        let g = Grid::spanning(35.0, -105.0, 40.0, -100.0, 0.05);
        let run = 1_793_890_800_000; // 2026-11-05 15:00 UTC
        let h = surface_url("hrrr-filter", "https://x/filter_hrrr_2d.pl", run, 3, &g);
        assert!(h.contains("dir=%2Fhrrr.20261105%2Fconus&file=hrrr.t15z.wrfsfcf03.grib2") && h.contains("var_REFC=on") && h.contains("toplat=40&leftlon=-105"), "{h}");
        let r = surface_url("rtma-filter", "https://x/filter_rtma2p5.pl", run, 0, &g);
        assert!(r.contains("dir=%2Frtma2p5.20261105&file=rtma2p5.t15z.2dvaranl_ndfd.grb2_wexp") && r.contains("var_CEIL=on"), "{r}");
    }
}
