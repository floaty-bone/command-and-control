//! One terrain, checked (TERRAIN_PLAN.md step 5), the planner's half: at seeded points in the High Atlas, on squares
//! made straight from the store, the readers that decide read the same ground.
//!
//! - TerrainAt and masking's rays read `Ground::ground_msl` (`HeldGround`): it must equal `Square::ground`, the
//!   reading between posts every reader shares.
//! - The planner's floor reads each 30 m cell's highest post (`Ground::highest_in`): it must equal the highest post in
//!   the cell found by brute force, and never be below the ground at a point inside the cell.
//!
//! The map's half (the node's tiles and `heightAt` against TerrainAt) is `frontend/sim/terrainCheck.ts`;
//! `npm run check:terrain` runs both.
//!
//! `cargo run -p c2-node --example terrain_check -- <store dir> <egm2008-1.pgm> [points]`

use std::collections::HashMap;
use std::sync::Arc;

use c2_node::onboard::HeldGround;
use c2_node::pb::WeatherTile;
use c2_node::weather::{store, terrain};
use c2_route::compile::Ground;
use c2_route::dem::Square;
use c2_route::geo::LatLon;

/// The High Atlas round Toubkal: steep ground, where readers that disagree would show it.
const BOX: (f64, f64, f64, f64) = (30.9, 31.3, -8.2, -7.6);
/// A planner cell's side, m (`TERRAIN_CELL_M` at GLO-30's spacing).
const CELL_M: f64 = 30.0;

/// The same points every run (xorshift), so a failure can be looked at again.
pub fn points(n: usize) -> Vec<(f64, f64)> {
    let mut s: u64 = 0x9E37_79B9_7F4A_7C15;
    let mut next = || {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 11) as f64 / (1u64 << 53) as f64
    };
    (0..n).map(|_| (BOX.0 + (BOX.1 - BOX.0) * next(), BOX.2 + (BOX.3 - BOX.2) * next())).collect()
}

#[tokio::main]
async fn main() -> Result<(), String> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (dir, grid) = match a.as_slice() {
        [d, g, ..] => (d.clone(), g.clone()),
        _ => return Err("usage: terrain_check <store dir> <egm2008-1.pgm> [points]".into()),
    };
    let n: usize = a.get(2).and_then(|s| s.parse().ok()).unwrap_or(100);
    c2_route::geoid2008::load(std::path::Path::new(&grid))?;
    let st = store::Store::open(std::path::Path::new(&dir), store::AWS, 50.0)?;
    let pts = points(n);
    // The squares under the points, made from the store as a store node makes them.
    let mut squares: HashMap<(i64, i64), Arc<Square>> = HashMap::new();
    for &(lat, lon) in &pts {
        let k = ((lat / terrain::SQUARE).floor() as i64, (lon / terrain::SQUARE).floor() as i64);
        if squares.contains_key(&k) {
            continue;
        }
        let t = terrain::glo30_square(&st, k.0 as f64 * terrain::SQUARE, k.1 as f64 * terrain::SQUARE).await?;
        let elev = t.fields.iter().find(|f| f.name == "elev").ok_or("no elev")?.values.clone();
        squares.insert(k, Arc::new(Square::new(t.lat0, t.lon0, t.dlat, t.dlon, t.nlat, t.nlon, elev)));
    }
    let held = HeldGround::new(
        squares
            .iter()
            .map(|(k, sq)| {
                let tile = WeatherTile { lat0: k.0 as f64 * terrain::SQUARE, lon0: k.1 as f64 * terrain::SQUARE, size_deg: terrain::SQUARE, ..Default::default() };
                (tile, sq.clone())
            })
            .collect(),
    );
    let mut failed = 0;
    let mut said = |what: String| {
        failed += 1;
        println!("  {what}");
    };
    for &(lat, lon) in &pts {
        let sq = &squares[&((lat / terrain::SQUARE).floor() as i64, (lon / terrain::SQUARE).floor() as i64)];
        let ground = sq.ground(lat, lon).ok_or("no ground at a point")?;
        // TerrainAt and masking.
        let read = held.ground_msl(LatLon { lat, lon });
        if read != Some(ground) {
            said(format!("{lat:.5},{lon:.5}: ground_msl {read:?}, the posts give {ground}"));
        }
        // The floor's cell round the point, its highest post by brute force over the posts in or on it (and those
        // just outside, as `highest_in` says).
        let dlat = CELL_M / 2.0 / 110_574.0;
        let dlon = dlat / lat.to_radians().cos();
        let (s, nn, w, e) = (lat - dlat, lat + dlat, lon - dlon, lon + dlon);
        let floor = held.highest_in(s, nn, w, e);
        let row = |l: f64, up: bool| {
            let f = (l - sq.lat0) / sq.dlat;
            (if up { (f - 1e-9).ceil() } else { (f + 1e-9).floor() }) as usize
        };
        let col = |l: f64, up: bool| {
            let f = (l - sq.lon0) / sq.dlon;
            (if up { (f - 1e-9).ceil() } else { (f + 1e-9).floor() }) as usize
        };
        let mut most = f32::NEG_INFINITY;
        for i in row(s, false)..=row(nn, true) {
            for j in col(w, false)..=col(e, true) {
                most = most.max(sq.post(i, j));
            }
        }
        if floor != Some(f64::from(most)) {
            said(format!("{lat:.5},{lon:.5}: the floor's cell reads {floor:?}, its highest post is {most}"));
        }
        if floor.is_some_and(|f| f < ground) {
            said(format!("{lat:.5},{lon:.5}: the floor {floor:?} is below the ground {ground}"));
        }
    }
    println!(
        "{} points in the High Atlas, {} squares: TerrainAt, masking and the planner's floor {}",
        pts.len(),
        squares.len(),
        if failed == 0 { "read the same posts".to_string() } else { format!("disagree {failed} times") }
    );
    if failed > 0 {
        std::process::exit(1);
    }
    Ok(())
}
