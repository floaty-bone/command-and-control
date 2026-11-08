//! Orders planned over real terrain taken from a node's object store, timed the way the node plans them
//! (`search::options`): to see whether they plan within the budget or fall back to the direct line. Then, for each,
//! the height that direct line would hold (`compile::terrain::line_floor`) against the highest ground on it.
//!
//! ```text
//! cargo run -p c2-route --release --example plan_terrain -- <dir of terrain tiles> [setting=value…]
//! ```

use std::collections::HashMap;
use std::time::Instant;

use c2_route::compile::{Ground, Inputs};
use c2_route::geo::{distance_m, LatLon};
use c2_route::perf::tables::Tables;
use c2_route::perf::Model;
use c2_route::reach::Calm;
use c2_route::search::{options, Request};
use c2_route::settings::{resolve, Changes};
use c2_wx::Tile;

struct Terrain {
    tiles: Vec<Tile>,
    /// Whole-degree squares to the tiles that reach into them.
    by_deg: HashMap<(i32, i32), Vec<usize>>,
}

impl Ground for Terrain {
    fn ground_msl(&self, p: LatLon) -> Option<f64> {
        let k = (p.lat.floor() as i32, p.lon.floor() as i32);
        self.by_deg.get(&k)?.iter().find_map(|&i| c2_wx::ground(&self.tiles[i], p.lat, p.lon))
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = args.first().expect("a directory of terrain tiles");
    let mut tiles = Vec::new();
    for e in std::fs::read_dir(dir).expect("the directory") {
        let bytes = std::fs::read(e.unwrap().path()).unwrap();
        if let Ok(t) = Tile::decode(&bytes) {
            tiles.push(t);
        }
    }
    let mut by_deg: HashMap<(i32, i32), Vec<usize>> = HashMap::new();
    for (i, t) in tiles.iter().enumerate() {
        let lat1 = t.lat0 + t.dlat * (t.nlat.max(1) - 1) as f64;
        let lon1 = t.lon0 + t.dlon * (t.nlon.max(1) - 1) as f64;
        for la in t.lat0.min(lat1).floor() as i32..=t.lat0.max(lat1).floor() as i32 {
            for lo in t.lon0.min(lon1).floor() as i32..=t.lon0.max(lon1).floor() as i32 {
                by_deg.entry((la, lo)).or_default().push(i);
            }
        }
    }
    let ground = Terrain { tiles, by_deg };
    eprintln!("{} terrain tiles", ground.tiles.len());

    let mut ch = Changes::default();
    for s in args.iter().skip(1) {
        let (k, v) = s.split_once('=').expect("key=value");
        ch.settings.insert(k.to_string(), v.parse().expect("a number"));
    }
    let e = resolve(0, &[&ch]);
    let m = Model::builtin("delta-vtol").expect("the delta wing");
    let t = Tables::build(&m);
    // ALPHA-1 at home (vehicles/fleet.ts), at 1,000 m, to places in and over the High Atlas.
    let a = LatLon::new(31.72, -7.85);
    let to = [
        ("foothills", LatLon::new(31.45, -7.85)),
        ("Atlas 31.04 -7.92", LatLon::new(31.045, -7.925)),
        ("Toubkal side", LatLon::new(31.10, -7.70)),
        ("east", LatLon::new(31.50, -7.40)),
        ("over to Ouarzazate", LatLon::new(30.92, -6.91)),
    ];
    println!("| To | km | Ground at B | Order | Route | Proven | Note |");
    println!("| -- | -- | ----------- | ----- | ----- | ------ | ---- |");
    for (name, b) in to {
        let r = Request {
            a,
            b,
            alt_m: 1000.0,
            depart_ms: 1_800_000_000_000,
            start: m.at_share(0.76, 0),
            model: &m,
            tables: &t,
            winds: &Calm,
            inputs: Inputs { ground: Some(&ground), ..Default::default() },
            settings: &e,
        };
        let t0 = Instant::now();
        let o = options(&r);
        let ms = t0.elapsed().as_millis();
        let (route, proven) = match &o.route {
            Some(d) => {
                let top = d.points.iter().map(|p| p.alt_m).fold(0.0, f64::max);
                (format!("{:.2} kg, {:.0} min, top {:.0} m", d.cost.fuel_used, d.cost.time_s / 60.0, top), d.proven)
            }
            None => (format!("none: {}", o.why_none.clone().unwrap_or_default()), false),
        };
        let tr = o.plan.tries.last();
        let note = tr.map_or(String::new(), |t| {
            format!(
                "{} tries, last {:.0} km wide: {} points × {} levels; heur {:.0} ms, search {:.0} ms, expanded {}",
                o.plan.tries.len(),
                t.width_m / 1000.0,
                t.nodes,
                t.levels,
                t.heuristic_ms,
                t.outcome.stats.ms,
                t.outcome.stats.expanded
            )
        });
        println!(
            "| {name} | {:.0} | {} | {ms} ms | {route} | {proven} | {note}{} |",
            distance_m(a, b) / 1000.0,
            ground.ground_msl(b).map_or("—".into(), |g| format!("{g:.0} m")),
            if o.out_of_time { " · OUT OF TIME: the node keeps the direct line" } else { "" }
        );
    }
    println!();
    println!("| To | Highest ground on the line | Direct line's floor |");
    println!("| -- | -------------------------- | ------------------- |");
    for (name, b) in to {
        let n = (distance_m(a, b) / 45.0).ceil() as usize;
        let frame = c2_route::geo::Frame::new(a, b);
        let top = (0..=n)
            .filter_map(|k| ground.ground_msl(frame.to_latlon(c2_route::geo::Sd::new(frame.length * k as f64 / n as f64, 0.0))))
            .fold(f64::NEG_INFINITY, f64::max);
        let floor = c2_route::compile::terrain::line_floor(a, b, &ground, 300.0, 150.0, 1000.0);
        println!("| {name} | {top:.0} m | {} |", floor.map_or("—".into(), |f| format!("{f:.0} m")));
    }
}
