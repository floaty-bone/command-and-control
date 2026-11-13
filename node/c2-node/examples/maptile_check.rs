//! Checks a node's map terrain tile against the planner's heights (TERRAIN_PLAN.md step 4): every pixel of
//! `/terrain/{z}/{x}/{y}.png`, decoded, against `Square::ground` at that pixel on squares made straight from the store.
//!
//! `cargo run -p c2-node --example maptile_check -- <store dir> <egm2008-1.pgm> <tile.png> <z> <x> <y>`
//!
//! With `points <heights.json>` in place of the tile, the map's `heightAt` at points (`{view: [[lat, lon, h]…]}`, from
//! the browser) against the same ground.

use c2_node::weather::{store, terrain};

#[tokio::main]
async fn main() -> Result<(), String> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    if a.len() == 4 && a[2] == "points" {
        return points(&a[0], &a[1], &a[3]).await;
    }
    let [dir, grid, png_path, z, x, y] = a.as_slice() else {
        return Err("usage: maptile_check <store dir> <egm2008-1.pgm> <tile.png> <z> <x> <y>".into());
    };
    let (z, x, y): (u8, u32, u32) = (z.parse().map_err(|_| "z")?, x.parse().map_err(|_| "x")?, y.parse().map_err(|_| "y")?);
    c2_route::geoid2008::load(std::path::Path::new(grid))?;
    let st = store::Store::open(std::path::Path::new(dir), store::AWS, 50.0)?;
    let bytes = std::fs::read(png_path).map_err(|e| e.to_string())?;
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes)).read_info().map_err(|e| e.to_string())?;
    let mut rgb = vec![0u8; reader.output_buffer_size()];
    reader.next_frame(&mut rgb).map_err(|e| e.to_string())?;
    let n = f64::from(1u32 << z);
    let mut squares: std::collections::HashMap<(i64, i64), c2_route::dem::Square> = Default::default();
    let (mut worst, mut sum, mut count) = (0.0f64, 0.0f64, 0u32);
    for row in 0..256usize {
        for col in 0..256usize {
            let lon = (f64::from(x) + col as f64 / 255.0) / n * 360.0 - 180.0;
            let lat = (std::f64::consts::PI * (1.0 - 2.0 * (f64::from(y) + row as f64 / 255.0) / n)).sinh().atan().to_degrees();
            let k = ((lat / 0.25).floor() as i64, (lon / 0.25).floor() as i64);
            if !squares.contains_key(&k) {
                let t = terrain::glo30_square(&st, k.0 as f64 * 0.25, k.1 as f64 * 0.25).await?;
                let elev = t.fields.iter().find(|f| f.name == "elev").ok_or("no elev")?.values.clone();
                squares.insert(k, c2_route::dem::Square::new(t.lat0, t.lon0, t.dlat, t.dlon, t.nlat, t.nlon, elev));
            }
            let want = squares[&k].ground(lat, lon).ok_or("no ground")?;
            let i = (row * 256 + col) * 3;
            let got = f64::from(rgb[i]) * 256.0 + f64::from(rgb[i + 1]) + f64::from(rgb[i + 2]) / 256.0 - 32768.0;
            let d = (got - want).abs();
            worst = worst.max(d);
            sum += d;
            count += 1;
        }
    }
    println!("{count} pixels, {} squares: worst {worst:.5} m, mean {:.5} m (the encoding's step is {:.5} m)", squares.len(), sum / f64::from(count), 1.0 / 256.0);
    Ok(())
}

async fn points(dir: &str, grid: &str, file: &str) -> Result<(), String> {
    c2_route::geoid2008::load(std::path::Path::new(grid))?;
    let st = store::Store::open(std::path::Path::new(dir), store::AWS, 50.0)?;
    let views: std::collections::BTreeMap<String, Vec<(f64, f64, Option<f64>)>> =
        serde_json::from_str(&std::fs::read_to_string(file).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    for (view, pts) in views {
        let mut d: Vec<f64> = Vec::new();
        for (lat, lon, h) in pts {
            let Some(h) = h else { continue };
            let t = terrain::glo30_square(&st, (lat / 0.25).floor() * 0.25, (lon / 0.25).floor() * 0.25).await?;
            let elev = t.fields.iter().find(|f| f.name == "elev").ok_or("no elev")?.values.clone();
            let sq = c2_route::dem::Square::new(t.lat0, t.lon0, t.dlat, t.dlon, t.nlat, t.nlon, elev);
            d.push(h - sq.ground(lat, lon).ok_or("no ground")?);
        }
        d.sort_by(f64::total_cmp);
        let abs: Vec<f64> = { let mut a: Vec<f64> = d.iter().map(|v| v.abs()).collect(); a.sort_by(f64::total_cmp); a };
        let mean = d.iter().sum::<f64>() / d.len().max(1) as f64;
        println!("{view}: {} points, map − planner: mean {mean:+.2} m, median |d| {:.2} m, worst |d| {:.2} m", d.len(), abs.get(abs.len() / 2).copied().unwrap_or(0.0), abs.last().copied().unwrap_or(0.0));
    }
    Ok(())
}
