//! The EGM2008 grid read as GeographicLib reads it (TERRAIN_PLAN.md step 1):
//!
//! `cargo run -p c2-route --example geoid2008_check -- <egm2008-1.pgm> [lat lon]...`
//!
//! Checks, over 100,000 seeded points, that the cubic and the bilinear readings agree within the two errors the grid
//! states (0.003 m and 0.025 m at worst against the model, so within 0.028 m of each other), that the poles are one
//! value round the circle, and prints N, and N_2008 − N_96, at the points given.

use c2_route::geoid2008;

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let path = args.first().ok_or("usage: geoid2008_check <egm2008-1.pgm> [lat lon]...")?;
    let t = std::time::Instant::now();
    let grid = geoid2008::parse(std::fs::read(path).map_err(|e| e.to_string())?)?;
    println!("read in {} ms", t.elapsed().as_millis());
    let mut seed = 0x2545_f491_4f6c_dd1du64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f64 / (1u64 << 53) as f64
    };
    let (mut worst, mut at, mut sum2) = (0.0f64, (0.0, 0.0), 0.0);
    let n = 100_000;
    for _ in 0..n {
        let (lat, lon) = (next() * 180.0 - 90.0, next() * 360.0 - 180.0);
        let d = (grid.height(lat, lon) - grid.bilinear(lat, lon)).abs();
        sum2 += d * d;
        if d > worst {
            worst = d;
            at = (lat, lon);
        }
    }
    println!("cubic − bilinear over {n} points: RMS {:.4} m, worst {worst:.4} m at {:.3}, {:.3}", (sum2 / n as f64).sqrt(), at.0, at.1);
    let north: Vec<f64> = (0..8).map(|k| grid.height(90.0, k as f64 * 45.0 - 180.0)).collect();
    let south: Vec<f64> = (0..8).map(|k| grid.height(-90.0, k as f64 * 45.0 - 180.0)).collect();
    let spread = |v: &[f64]| v.iter().fold(f64::MIN, |a, &b| a.max(b)) - v.iter().fold(f64::MAX, |a, &b| a.min(b));
    println!("north pole {:.4} m (spread {:.1e}), south pole {:.4} m (spread {:.1e})", north[0], spread(&north), south[0], spread(&south));
    let ok = worst <= 0.028 && spread(&north) < 1e-9 && spread(&south) < 1e-9;
    for p in args[1..].chunks_exact(2) {
        let (lat, lon): (f64, f64) = (p[0].parse().map_err(|_| "lat")?, p[1].parse().map_err(|_| "lon")?);
        let n08 = grid.height(lat, lon);
        println!("{lat}, {lon}: N_2008 {n08:.4} m, N_96 {:.4} m, N_2008 − N_96 {:+.4} m", c2_route::geoid::undulation(lat, lon), n08 - c2_route::geoid::undulation(lat, lon));
    }
    println!("{}", if ok { "geoid2008: pass" } else { "geoid2008: FAIL" });
    if ok { Ok(()) } else { Err("checks failed".into()) }
}
