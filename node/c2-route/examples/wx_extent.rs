//! Temporary: what an archive of forecast tiles covers (models, runs, the box, the hours, the levels).
use c2_wx::Tile;

fn main() {
    let dir = std::env::args().nth(1).expect("an archive dir");
    let mut seen: std::collections::BTreeMap<(String, i64), (f64, f64, f64, f64, usize, u16, u16, usize, f64)> = Default::default();
    for e in std::fs::read_dir(dir).unwrap() {
        let Ok(b) = std::fs::read(e.unwrap().path()) else { continue };
        let Ok(t) = Tile::decode(&b) else { continue };
        let lat1 = t.lat0 + t.dlat * (t.nlat as f64 - 1.0);
        let lon1 = t.lon0 + t.dlon * (t.nlon as f64 - 1.0);
        let k = seen.entry((t.model.clone(), t.run_ms)).or_insert((90.0, 180.0, -90.0, -180.0, 0, u16::MAX, 0, 0, t.dlat));
        k.0 = k.0.min(t.lat0.min(lat1));
        k.1 = k.1.min(t.lon0.min(lon1));
        k.2 = k.2.max(t.lat0.max(lat1));
        k.3 = k.3.max(t.lon0.max(lon1));
        k.4 += 1;
        k.5 = k.5.min(*t.steps.first().unwrap_or(&0));
        k.6 = k.6.max(*t.steps.last().unwrap_or(&0));
        k.7 = k.7.max(t.levels.len());
    }
    for ((m, run), v) in seen {
        println!("{m} run {} h: {} tiles, lat {:.1}..{:.1}, lon {:.1}..{:.1}, steps {}..{} h, {} levels, {:.2}°", run / 3_600_000, v.4, v.0, v.2, v.1, v.3, v.5, v.6, v.7, v.8);
    }
}
