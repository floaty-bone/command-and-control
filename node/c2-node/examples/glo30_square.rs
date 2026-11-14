//! A terrain square made from a terrain store as the node makes it (TERRAIN_PLAN.md step 2), checked post for post
//! against the tile it came from:
//!
//! `cargo run -p c2-node --example glo30_square -- <store dir> <egm2008-1.pgm> <lat0> <lon0>`
//!
//! Every height must be GLO-30's own plus N_2008 − N_96 there and nothing else; every error and mask value GLO-30's.
//! Prints the square's bytes as it travels and how long it took.

use c2_node::weather::{glo30, store, terrain};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [dir, grid, lat0, lon0] = &args[..] else {
        return Err("usage: glo30_square <store dir> <egm2008-1.pgm> <lat0> <lon0>".into());
    };
    let (lat0, lon0): (f64, f64) = (lat0.parse().map_err(|_| "lat0")?, lon0.parse().map_err(|_| "lon0")?);
    c2_route::geoid2008::load(std::path::Path::new(grid))?;
    let st = store::Store::open(std::path::Path::new(dir), store::AWS, 50.0)?;
    let t = std::time::Instant::now();
    let sq = terrain::glo30_square(&st, lat0, lon0).await?;
    let made_ms = t.elapsed().as_millis();
    let bytes = sq.encode();
    let back = c2_wx::Tile::decode(&bytes).map_err(|e| e.to_string())?;
    // Every post against the tile itself.
    let (mut checked, mut wrong, mut nan) = (0usize, 0usize, 0usize);
    let mut worst_shift: f64 = 0.0;
    for i in 0..sq.nlat {
        for j in 0..sq.nlon {
            let (la, lo) = ((lat0 * 3600.0).round() as i64 + i as i64, (lon0 * 3600.0).round() + j as f64 * sq.dlon * 3600.0);
            let tlat = ((la + 3599).div_euclid(3600) - 1) as i32;
            let tlon = (lo / 3600.0).floor() as i32;
            // A tile GLO-30 withholds: every post must be missing, never sea.
            if st.is_withheld((tlat, tlon)) {
                let got = back.field("elev").unwrap().values[i * sq.nlon + j];
                if got.is_nan() { nan += 1 } else { wrong += 1 }
                checked += 1;
                continue;
            }
            let Some(tile) = st.get((tlat, tlon)).await? else { continue };
            let (row, col) = ((i64::from(tlat + 1) * 3600 - la) as usize, (lo - f64::from(tlon) * 3600.0).round() as usize);
            let k = i * sq.nlon + j;
            let (lat, lon) = (la as f64 / 3600.0, lo / 3600.0);
            let raw = tile.layer(glo30::Part::Dem).at(row, col);
            let want = c2_route::geoid2008::glo30_to_msl(lat, lon, f64::from(raw)).unwrap() as f32;
            let got = back.field("elev").unwrap().values[k];
            if got.is_nan() {
                nan += 1;
            } else if got.to_bits() != want.to_bits() {
                wrong += 1;
            }
            worst_shift = worst_shift.max((f64::from(got) - f64::from(raw)).abs());
            for p in [glo30::Part::Hem, glo30::Part::Edm, glo30::Part::Flm, glo30::Part::Wbm] {
                let v = tile.layer(p).at(row, col);
                let g = back.field(p.field()).unwrap().values[k];
                if !(g.to_bits() == v.to_bits() || (g.is_nan() && v == -32767.0)) {
                    wrong += 1;
                }
            }
            checked += 1;
        }
    }
    let elev = &back.field("elev").unwrap().values;
    let (lo_h, hi_h) = elev.iter().filter(|v| v.is_finite()).fold((f32::MAX, f32::MIN), |(a, b), &v| (a.min(v), b.max(v)));
    println!(
        "square {lat0}, {lon0}: {}×{} posts, {:.3} MB as it travels (exact elev and elev_err, masks quantised), made in {made_ms} ms",
        sq.nlat,
        sq.nlon,
        bytes.len() as f64 / 1e6
    );
    println!("heights {lo_h:.2} to {hi_h:.2} m; geoid shift at most {worst_shift:.3} m");
    println!("{checked} posts checked: {wrong} values differ from GLO-30, {nan} heights missing");
    if wrong == 0 { Ok(()) } else { Err("a value differs".into()) }
}
