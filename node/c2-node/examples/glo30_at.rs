//! A GLO-30 tile's layers read from disk, as the node reads them (TERRAIN_PLAN.md step 1):
//!
//! `cargo run -p c2-node --example glo30_at -- <folder with the tile's .tif files> <lat> <lon> [raw-out-dir]`
//!
//! prints every layer at the post nearest the point, and with `raw-out-dir` writes each layer's posts as raw
//! little-endian f32 (`<suffix>.f32`), for comparing value for value with an independent reader.

use c2_node::weather::glo30;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [dir, lat, lon, rest @ ..] = &args[..] else {
        return Err("usage: glo30_at <dir> <lat> <lon> [raw-out-dir]".into());
    };
    let (lat, lon): (f64, f64) = (lat.parse().map_err(|_| "lat")?, lon.parse().map_err(|_| "lon")?);
    for entry in std::fs::read_dir(dir).map_err(|e| e.to_string())? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let file = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let Some(part) = glo30::PARTS.into_iter().find(|p| file.ends_with(&format!("_{}.tif", p.suffix()))) else { continue };
        let t = std::time::Instant::now();
        let r = glo30::decode(&std::fs::read(&path).map_err(|e| e.to_string())?)?;
        let row = ((r.north - lat) / r.dlat).round() as usize;
        let col = ((lon - r.west) / r.dlon).round() as usize;
        println!(
            "{:<4} {}×{}  first post {}, {}  post ({row}, {col}) at {:.6}, {:.6}: {}  ({} ms)",
            part.suffix(),
            r.width,
            r.height,
            r.north,
            r.west,
            r.north - row as f64 * r.dlat,
            r.west + col as f64 * r.dlon,
            r.at(row, col),
            t.elapsed().as_millis()
        );
        if let Some(out) = rest.first() {
            let bytes: Vec<u8> = r.values.iter().flat_map(|v| v.to_le_bytes()).collect();
            std::fs::write(format!("{out}/{}.f32", part.suffix()), bytes).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}
