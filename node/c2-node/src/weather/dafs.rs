//! NOAA's Domestic Aviation Forecast System (DAFS) over the US: GTG turbulence (EDR) and in-flight icing (IFI,
//! the successor of CIP and FIP) at 3 km, the grids ForeFlight's and Garmin's US icing and turbulence layers are
//! drawn from (WEATHER_PLAN.md, *The layers*). Open on NOMADS, no account; one file per forecast hour, with an index
//! of where each field's bytes are, so only the fields and heights kept are fetched, by byte range.
//!
//! DAFS is on a Lambert grid on heights above sea level, 1,000 ft apart for GTG and 500 ft for IFI. It is put on our
//! lattice (0.1°, `step` in the file) taking the **worst** value of the 3 km points in each cell, so a narrow band of
//! severe turbulence isn't averaged away; and on our levels, which for this source are flight levels (hundreds of
//! feet) with a `gh` field holding each one's height, so the 4D sampler reads it as it reads a model.

use std::collections::BTreeMap;

use grib::LatLons;

use super::grib::Grid;
use super::models::{self, Layer};

/// What a hazard grid's fields are kept as.
const EDR: &str = "edr";
const ICE: &str = "ice";
const GH: &str = "gh";
const FT: f64 = 0.3048;
/// IFI's levels are 500 ft apart; ours 1,000: each of ours (standing for 500 ft either side) takes the worst of
/// IFI's whose own 250 ft either side overlaps it.
const HALF_LEVEL_M: f64 = 750.0 * FT + 1.0;

/// A level of ours (hundreds of feet) as metres above sea level. FL001 is GTG's lowest, 30 m.
pub fn height_m(level: u16) -> f64 {
    f64::from(level) * 100.0 * FT
}

/// One line of an NCEP `.idx`: "12:12297372:d=2026110412:EDPARM:3048 m above mean sea level:3 hour fcst:".
#[derive(Debug, Clone, PartialEq)]
pub struct IdxLine {
    pub offset: u64,
    /// The next message's offset; None for the file's last.
    pub end: Option<u64>,
    pub var: String,
    /// Metres above sea level, for a field on a height.
    pub height_m: Option<f64>,
}

pub fn read_idx(text: &str) -> Vec<IdxLine> {
    let mut out: Vec<IdxLine> = Vec::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split(':').collect();
        if parts.len() < 5 {
            continue;
        }
        let Ok(offset) = parts[1].parse::<u64>() else {
            continue;
        };
        let height_m = parts[4].strip_suffix(" m above mean sea level").and_then(|h| h.trim().parse().ok());
        if let Some(last) = out.last_mut() {
            last.end = Some(offset);
        }
        out.push(IdxLine { offset, end: None, var: parts[3].to_string(), height_m });
    }
    out
}

/// IFI's severity (WMO 4.2-0-19 number 37) as NCEP's index names it, or by its number where its table has no name.
fn is_severity(var: &str) -> bool {
    var == "ICESEV" || var.contains("parmcat=19 parm=37")
}

/// IFI's severity classes (none, trace, light, moderate, heavy) on our icing index (0 none, 1 light, 2 moderate, 3
/// severe), trace counted with light, as a crew would treat it.
pub fn icing_of_severity(sev: f32) -> f32 {
    if !sev.is_finite() {
        return f32::NAN;
    }
    match sev.round() as i32 {
        i32::MIN..=0 => 0.0,
        1 => 0.6,
        2 => 1.0,
        3 => 2.0,
        _ => 3.0,
    }
}

/// The byte ranges for the lines chosen, adjacent ones merged into one request.
fn ranges(lines: &[&IdxLine]) -> Result<Vec<(u64, u64)>, String> {
    let mut out: Vec<(u64, u64)> = Vec::new();
    for l in lines {
        let end = l.end.ok_or("the file's last field has no known end")? - 1;
        match out.last_mut() {
            Some(r) if r.1 + 1 == l.offset => r.1 = end,
            _ => out.push((l.offset, end)),
        }
    }
    Ok(out)
}

/// The files of an hour of a run: `{url}/dafs.YYYYMMDD/dafs.tHHz.{gtg|ifi}.3km.conus.fFFF.grib2`.
pub fn url(base: &str, run_ms: i64, hour: u16, product: &str) -> String {
    let (day, hh) = models::run_parts(run_ms);
    format!("{base}/dafs.{day}/dafs.t{hh}z.{product}.3km.conus.f{hour:03}.grib2")
}

/// One forecast hour over each box: EDR and icing on `levels`, with their heights.
pub async fn hour(base: &str, run_ms: i64, hour: u16, levels: &[u16], boxes: &[Grid]) -> Result<Vec<Layer>, String> {
    let heights: Vec<f64> = levels.iter().map(|&l| height_m(l)).collect();
    let top = heights.last().copied().unwrap_or(0.0);
    let mut bytes: BTreeMap<&str, Vec<u8>> = BTreeMap::new();
    for product in ["gtg", "ifi"] {
        let file = url(base, run_ms, hour, product);
        let idx = models::get(&format!("{file}.idx"), None).await?;
        let lines = read_idx(&String::from_utf8_lossy(&idx));
        let chosen: Vec<&IdxLine> = lines
            .iter()
            .filter(|l| {
                let Some(h) = l.height_m else { return false };
                match product {
                    "gtg" => l.var == "EDPARM" && heights.iter().any(|&x| (x - h).abs() < 20.0),
                    _ => is_severity(&l.var) && h <= top + HALF_LEVEL_M,
                }
            })
            .collect();
        if chosen.is_empty() {
            return Err(format!("DAFS {product} +{hour} h: none of our fields in its index"));
        }
        let mut got = Vec::new();
        for (a, b) in ranges(&chosen)? {
            got.extend(models::get(&file, Some((a, b))).await?);
            tokio::time::sleep(models::SPACING).await;
        }
        bytes.insert(product, got);
    }
    let (levels, boxes) = (levels.to_vec(), boxes.to_vec());
    // Decoding two million points a field is seconds of work: off the async threads.
    tokio::task::spawn_blocking(move || regrid(&bytes["gtg"], &bytes["ifi"], &levels, &boxes))
        .await
        .map_err(|e| format!("DAFS regrid: {e}"))?
}

/// The fields of one hour put on each box at our levels, worst of each cell.
pub fn regrid(gtg: &[u8], ifi: &[u8], levels: &[u16], boxes: &[Grid]) -> Result<Vec<Layer>, String> {
    let heights: Vec<f64> = levels.iter().map(|&l| height_m(l)).collect();
    let mut out = Vec::new();
    let mut fields: Vec<(&'static str, Vec<Vec<Vec<f32>>>)> = Vec::new();
    // Where each 3 km point falls on each box, worked out once per file (every field shares the grid).
    for (name, bytes) in [(EDR, gtg), (ICE, ifi)] {
        let g = grib::from_bytes(bytes).map_err(|e| format!("DAFS {name}: not GRIB2: {e}"))?;
        // Per box, only the 3 km points inside it: (point, cell).
        let mut cells: Option<Vec<Vec<(u32, u32)>>> = None;
        let mut per_level: Vec<Vec<Vec<f32>>> = vec![boxes.iter().map(|b| vec![f32::NAN; b.len()]).collect(); levels.len()];
        for (_, sub) in g.iter() {
            let Some((first, _)) = sub.prod_def().fixed_surfaces() else {
                continue;
            };
            let h = first.value();
            let mine: Vec<usize> = match name {
                EDR => heights.iter().position(|&x| (x - h).abs() < 20.0).into_iter().collect(),
                _ => heights.iter().enumerate().filter(|(_, x)| (*x - h).abs() <= HALF_LEVEL_M).map(|(i, _)| i).collect(),
            };
            if mine.is_empty() {
                continue;
            }
            if cells.is_none() {
                let ll = sub.latlons().map_err(|e| format!("DAFS {name} grid: {e}"))?;
                let mut per_box: Vec<Vec<(u32, u32)>> = vec![Vec::new(); boxes.len()];
                for (k, (la, lo)) in ll.enumerate() {
                    for (bi, b) in boxes.iter().enumerate() {
                        let c = cell_of(b, la, lo);
                        if c != u32::MAX {
                            per_box[bi].push((k as u32, c));
                        }
                    }
                }
                cells = Some(per_box);
            }
            let cells = cells.as_ref().expect("set above");
            let values: Vec<f32> = grib::Grib2SubmessageDecoder::from(sub)
                .map_err(|e| format!("DAFS {name}: {e}"))?
                .dispatch()
                .map_err(|e| format!("DAFS {name}: {e}"))?
                .collect();
            for (bi, b) in cells.iter().enumerate() {
                for &l in &mine {
                    let dst = &mut per_level[l][bi];
                    for &(k, c) in b {
                        let v = values[k as usize];
                        let v = if name == ICE { icing_of_severity(v) } else { v };
                        if !v.is_finite() {
                            continue;
                        }
                        let d = &mut dst[c as usize];
                        if d.is_nan() || v > *d {
                            *d = v;
                        }
                    }
                }
            }
        }
        // EDR to a hundredth: finer than GTG's own skill, and it packs.
        if name == EDR {
            for l in &mut per_level {
                for b in l {
                    for v in b.iter_mut() {
                        *v = (*v * 100.0).round() / 100.0;
                    }
                }
            }
        }
        fields.push((name, per_level));
    }
    for (bi, b) in boxes.iter().enumerate() {
        for (name, per_level) in &fields {
            for (l, boxes_at) in per_level.iter().enumerate() {
                out.push(Layer { field: name, level: Some(l), grid: *b, values: boxes_at[bi].clone() });
            }
        }
        // Inside DAFS's domain each level's height; outside it none, so nothing there reads as held.
        let inside: Vec<bool> = (0..b.len()).map(|k| fields.iter().any(|(_, p)| p.iter().any(|lv| lv[bi][k].is_finite()))).collect();
        for (l, &h) in heights.iter().enumerate() {
            let values = inside.iter().map(|&i| if i { h as f32 } else { f32::NAN }).collect();
            out.push(Layer { field: GH, level: Some(l), grid: *b, values });
        }
    }
    Ok(out)
}

/// The box's lattice point nearest a point, as an index; `u32::MAX` outside the box.
fn cell_of(b: &Grid, lat: f64, lon: f64) -> u32 {
    let i = ((lat - b.lat0) / b.step).round();
    let lon = if lon > 180.0 { lon - 360.0 } else { lon };
    let j = ((lon - b.lon0) / b.step).round();
    if i < 0.0 || j < 0.0 || i as usize >= b.nlat || j as usize >= b.nlon {
        return u32::MAX;
    }
    (i as usize * b.nlon + j as usize) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/tests/fixtures/weather/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    #[test]
    fn ncep_index_lines_read_with_their_ends_and_heights() {
        let idx = "1:0:d=2026110412:MXEDPRM:entire atmosphere:3 hour fcst:\n\
                   2:1401911:d=2026110412:EDPARM:30 m above mean sea level:3 hour fcst:\n\
                   3:1943826:d=2026110412:EDPARM:304 m above mean sea level:3 hour fcst:\n\
                   4:2774420:d=2026110412:var discipline=0 master_table=2 parmcat=19 parm=37:152.4 m above mean sea level:3 hour fcst:\n";
        let l = read_idx(idx);
        assert_eq!(l.len(), 4);
        assert_eq!((l[1].offset, l[1].end, l[1].height_m), (1_401_911, Some(1_943_826), Some(30.0)));
        assert_eq!(l[0].height_m, None);
        assert!(is_severity(&l[3].var) && l[3].end.is_none());
        // Adjacent fields are one request.
        assert_eq!(ranges(&[&l[1], &l[2]]).unwrap(), vec![(1_401_911, 2_774_419)]);
        assert!(ranges(&[&l[3]]).is_err());
    }

    #[test]
    fn the_urls_are_nomads_own() {
        let run = 1_793_664_000_000 + 12 * 3_600_000; // 2026-11-03 12Z
        assert_eq!(
            url("https://nomads.ncep.noaa.gov/pub/data/nccf/com/dafs/prod", run, 3, "gtg"),
            "https://nomads.ncep.noaa.gov/pub/data/nccf/com/dafs/prod/dafs.20261103/dafs.t12z.gtg.3km.conus.f003.grib2"
        );
    }

    #[test]
    fn severity_classes_map_onto_ours() {
        assert_eq!(icing_of_severity(0.0), 0.0);
        assert_eq!(icing_of_severity(1.0), 0.6, "trace, counted with light");
        assert_eq!((icing_of_severity(2.0), icing_of_severity(3.0), icing_of_severity(4.0)), (1.0, 2.0, 3.0));
    }

    /// GTG at FL300 and IFI at FL100, saved from NOMADS on 2026-11-04 (12Z, +3 h).
    #[test]
    fn dafs_fields_land_on_our_lattice_worst_of_each_cell() {
        let b = Grid::spanning(35.0, -105.0, 40.0, -100.0, 0.1);
        let layers = regrid(&fixture("dafs-gtg-edr-9144m.grib2"), &fixture("dafs-ifi-sev-3048m.grib2"), &[100, 300], &[b]).unwrap();
        let get = |f: &str, l: usize| layers.iter().find(|x| x.field == f && x.level == Some(l)).unwrap();
        let edr = get(EDR, 1);
        assert_eq!(edr.values.len(), 51 * 51);
        assert!(edr.values.iter().all(|v| v.is_finite() && (0.0..=1.0).contains(v)), "every cell has GTG points");
        // The worst of a cell is at least its centre point's value, and the field isn't flat.
        let max = edr.values.iter().cloned().fold(0.0f32, f32::max);
        let min = edr.values.iter().cloned().fold(1.0f32, f32::min);
        assert!(max > min, "{min}..{max}");
        // IFI at 3,048 m is our FL100; FL300 has none of it in the fixture.
        assert!(get(ICE, 0).values.iter().all(|v| v.is_finite() && [0.0, 0.6, 1.0, 2.0, 3.0].contains(v)));
        assert!(get(ICE, 1).values.iter().all(|v| v.is_nan()));
        assert_eq!(get(GH, 1).values[0], (30_000.0 * FT) as f32);
        // Outside the US: nothing held.
        let sea = Grid::spanning(30.0, -10.0, 31.0, -9.0, 0.1);
        let layers = regrid(&fixture("dafs-gtg-edr-9144m.grib2"), &fixture("dafs-ifi-sev-3048m.grib2"), &[300], &[sea]).unwrap();
        assert!(layers.iter().all(|l| l.values.iter().all(|v| v.is_nan())));
    }

    /// Live from NOMADS: `cargo test -p c2-node --lib dafs_live -- --ignored --nocapture`.
    #[tokio::test]
    #[ignore]
    async fn dafs_live() {
        let now = time::OffsetDateTime::now_utc().unix_timestamp() * 1000;
        let run = (now - 2 * 3_600_000).div_euclid(3 * 3_600_000) * 3 * 3_600_000;
        let levels: Vec<u16> = std::iter::once(1).chain((10..=180).step_by(10)).collect();
        let b = Grid::spanning(35.0, -110.0, 45.0, -100.0, 0.1);
        let t0 = std::time::Instant::now();
        let mut block = Vec::new();
        for h in [1u16, 2, 3] {
            let layers = hour("https://nomads.ncep.noaa.gov/pub/data/nccf/com/dafs/prod", run, h, &levels, &[b]).await.unwrap();
            println!("hour {h}: {} layers, {:?}", layers.len(), t0.elapsed());
            block.push((h, layers));
        }
        let mut t = c2_wx::Tile::new("DAFS", run, (35.0, -110.0), (0.1, 0.1), (51, 51), vec![1, 2, 3], levels.clone());
        for (s, (_, layers)) in block.iter().enumerate() {
            for l in layers {
                for i in 0..51 {
                    for j in 0..51 {
                        let k = t.index(true, s, l.level.unwrap(), i, j);
                        t.field_mut(l.field).values[k] = l.values[i * b.nlon + j];
                    }
                }
            }
        }
        let bytes = t.encode();
        let ice = t.field("ice").unwrap().values.iter().filter(|v| **v > 0.0).count();
        let edr = t.field("edr").unwrap().values.iter().cloned().fold(0.0f32, f32::max);
        println!("tile 5° x 3 h: {} KB; icing cells {ice}; max EDR {edr}", bytes.len() / 1024);
    }
}
