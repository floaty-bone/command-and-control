//! A plan the node dumped for the mesh viewer (`C2_MESH_DUMP`, `frontend/dev/meshes/*.json`) planned again here, for
//! working out why a search failed: its A, B, height and preset, its zones as keep-outs from the surface up, the ground
//! taken from the dump's terrain floor, and calm air (the dump holds no wind). Prints the search report and writes
//! the new mesh for the viewer.
//!
//! ```text
//! cargo run -p c2-route --release --example replay -- ../frontend/dev/meshes/last-a1.json [out.json] [KEY=VALUE ...]
//! ```

use c2_route::check::{walk, Limit, Limits, Walk, Waypoint};
use c2_route::compile::{Constraints, Ground, Inputs, Outline, Params, Vehicle, Window, Zone, ZoneKind};
use c2_route::geo::{Frame, LatLon, Sd};
use c2_route::perf::tables::Tables;
use c2_route::perf::Model;
use c2_route::reach::Calm;
use c2_route::search::{options_kept, report, Request};
use c2_route::settings::{resolve, Changes, PRESETS};
use c2_route::view;
use serde_json::Value;

/// The terrain under the dump's floor: the nearest point's floor less the clearance, on a grid of cells.
struct Floor {
    frame: Frame,
    cell: f64,
    cells: std::collections::HashMap<(i64, i64), Vec<(f64, f64, f64)>>,
    clearance: f64,
}

impl Ground for Floor {
    fn ground_msl(&self, p: LatLon) -> Option<f64> {
        let sd = self.frame.to_sd(p);
        let (i, j) = ((sd.s / self.cell).floor() as i64, (sd.d / self.cell).floor() as i64);
        let mut best: Option<(f64, f64)> = None;
        for di in -1..=1 {
            for dj in -1..=1 {
                for &(s, d, f) in self.cells.get(&(i + di, j + dj)).into_iter().flatten() {
                    let r = (s - sd.s).powi(2) + (d - sd.d).powi(2);
                    if best.is_none_or(|b| r < b.0) {
                        best = Some((r, f));
                    }
                }
            }
        }
        best.map(|b| b.1 - self.clearance)
    }

    fn may_hold(&self, at: LatLon, radius_m: f64) -> bool {
        let sd = self.frame.to_sd(at);
        let r = (radius_m / self.cell).ceil() as i64 + 2;
        let (i, j) = ((sd.s / self.cell).floor() as i64, (sd.d / self.cell).floor() as i64);
        (i - r..=i + r).any(|a| (j - r..=j + r).any(|b| self.cells.contains_key(&(a, b))))
    }
}

/// Archived forecast tiles (`node/archive/wx`, as `examples/fifo.rs` reads them): the latest GFS run.
mod wx {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use c2_route::geo::LatLon;
    use c2_route::perf::Wind;
    use c2_route::reach::{Aloft, Winds};
    use c2_wx::{Tile, Tiles};

    pub struct Held {
        tiles: Tiles,
        pub model: String,
        pub run_ms: i64,
        kept: Mutex<HashMap<(i64, i64, i64, i64), Option<Aloft>>>,
    }

    impl Held {
        pub fn load(dir: &str) -> Held {
            let mut tiles = Tiles::new();
            let mut runs: HashMap<String, i64> = HashMap::new();
            for entry in std::fs::read_dir(dir).expect("the archive") {
                let Ok(bytes) = std::fs::read(entry.expect("an entry").path()) else { continue };
                let Ok(t) = Tile::decode(&bytes) else { continue };
                let r = runs.entry(t.model.clone()).or_insert(0);
                *r = (*r).max(t.run_ms);
                tiles.add(t);
            }
            let (model, run_ms) = runs
                .iter()
                .find(|(m, _)| m.to_lowercase().contains("gfs"))
                .or_else(|| runs.iter().next())
                .map(|(m, r)| (m.clone(), *r))
                .expect("a run in the archive");
            Held { tiles, model, run_ms, kept: Mutex::new(HashMap::new()) }
        }
    }

    impl Winds for Held {
        fn aloft(&self, at: LatLon, alt: f64, t: i64) -> Option<Aloft> {
            let key = ((at.lat * 1e5) as i64, (at.lon * 1e5) as i64, alt.round() as i64, t);
            if let Some(v) = self.kept.lock().unwrap().get(&key) {
                return *v;
            }
            let v = self.tiles.sample(&self.model, at.lat, at.lon, alt, t).and_then(|s| {
                Some(Aloft {
                    wind: Wind { east_mps: s.get("u")?, north_mps: s.get("v")? },
                    temp_c: s.get("t").map(|k| k - 273.15),
                    gust_mps: None,
                })
            });
            self.kept.lock().unwrap().insert(key, v);
            v
        }
    }
}

/// A synthetic jet stream (`C2_REPLAY_JET=off_km,mps,half_km`): a band of wind along A→B, a tailwind for `mps` > 0
/// and a headwind below, its core `off_km` left of the line (negative is right), falling evenly to nothing `half_km`
/// either side; the same at every height and hour. For long routes where no forecast is held.
struct Jet {
    frame: Frame,
    off_m: f64,
    mps: f64,
    half_m: f64,
}

impl c2_route::reach::Winds for Jet {
    fn aloft(&self, at: LatLon, _: f64, _: i64) -> Option<c2_route::reach::Aloft> {
        let p = self.frame.to_sd(at);
        let speed = self.mps * (1.0 - ((-p.d) - self.off_m).abs() / self.half_m).max(0.0);
        // Along the frame's own axis there: the course from this point to one a kilometre on in s.
        let ahead = self.frame.to_latlon(Sd::new(p.s + 1000.0, p.d));
        let course = c2_route::geo::bearing_deg(at, ahead).to_radians();
        Some(c2_route::reach::Aloft {
            wind: c2_route::perf::Wind { east_mps: speed * course.sin(), north_mps: speed * course.cos() },
            temp_c: None,
            gust_mps: None,
        })
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (sets, pos): (Vec<&String>, Vec<&String>) = args.iter().partition(|a| a.contains('='));
    let path = pos.first().expect("a dumped plan's .json");
    let out = pos.get(1).map(|s| s.to_string());
    let d: Value = serde_json::from_str(&std::fs::read_to_string(path).expect("read")).expect("json");
    let meta = &d["meta"];
    let f = |v: &Value| v.as_f64().unwrap_or(0.0);
    let a = LatLon::new(f(&meta["from"][0]), f(&meta["from"][1]));
    let b = LatLon::new(f(&meta["to"][0]), f(&meta["to"][1]));
    let alt = f(&meta["from"][2]);
    let frame = Frame::new(a, b);
    let zones: Vec<Zone> = d["outlines"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["name"].as_str().is_some_and(|n| n.starts_with("ZONE")))
        .map(|o| Zone {
            id: o["name"].as_str().unwrap().into(),
            name: o["name"].as_str().unwrap().into(),
            kind: ZoneKind::KeepOut,
            outline: Outline::Polygon(
                o["pts"].as_array().unwrap().iter().map(|p| frame.to_latlon(Sd::new(f(&p[0]), f(&p[1])))).collect(),
            ),
            floor: None,
            ceiling: None,
            windows: Vec::new(),
            hostile: false,
        })
        .collect();
    let cell = 2000.0;
    let mut cells: std::collections::HashMap<(i64, i64), Vec<(f64, f64, f64)>> = Default::default();
    for n in d["nodes"].as_array().unwrap() {
        if let Some(fl) = n[3].as_f64() {
            let (s, dd) = (f(&n[0]), f(&n[1]));
            cells.entry(((s / cell).floor() as i64, (dd / cell).floor() as i64)).or_default().push((s, dd, fl));
        }
    }
    let ground = Floor { frame: frame.clone(), cell, cells, clearance: 150.0 };
    let preset = meta["preset"].as_str().unwrap_or("range");
    let base = PRESETS.iter().position(|p| p.id == preset).unwrap_or(0);
    let mut ch = Changes::default();
    for s in &sets {
        let (k, v) = s.split_once('=').unwrap();
        match v.parse::<f64>() {
            Ok(n) => ch.settings.insert(k.to_string(), n),
            Err(_) => ch.choices.insert(k.to_string(), v.to_string()).map(|_| 0.0),
        };
    }
    let e = resolve(base, &[&ch]);
    let vehicle = meta["model"].as_str().and_then(|m| m.split(' ').next()).unwrap_or("delta-vtol");
    let mut m = Model::builtin(vehicle).expect("a built-in vehicle");
    m.endless = !c2_route::settings::fuel_on(&e);
    let t = Tables::build(&m);
    let mut depart = meta["depart_ms"].as_i64().unwrap_or(0);
    // Real wind, for long routes whose search time is mostly the wind's: `C2_REPLAY_WX=<archive/wx>` flies the plan
    // through the archive's latest GFS run, departing 6 h into it (the dump holds no wind of its own).
    let archive = std::env::var("C2_REPLAY_WX").ok().map(|dir| wx::Held::load(&dir));
    if let Some(h) = &archive {
        depart = h.run_ms + 6 * 3_600_000;
        println!("Wind: {} run of {} h after the epoch, departing 6 h in", h.model, h.run_ms / 3_600_000);
    }
    let jet = std::env::var("C2_REPLAY_JET").ok().map(|s| {
        let v: Vec<f64> = s.split(',').map(|x| x.trim().parse().expect("C2_REPLAY_JET=off_km,mps,half_km")).collect();
        println!("Wind: a synthetic jet, {} m/s along A→B, its core {} km left of the line, {} km either side", v[1], v[0], v[2]);
        Jet { frame: frame.clone(), off_m: v[0] * 1000.0, mps: v[1], half_m: v[2] * 1000.0 }
    });
    let winds: &dyn c2_route::reach::Winds = match (&archive, &jet) {
        (Some(h), _) => h,
        (None, Some(j)) => j,
        (None, None) => &Calm,
    };
    let r = Request {
        a,
        b,
        alt_m: alt,
        depart_ms: depart,
        start: m.at_share(1.0, 0),
        model: &m,
        tables: &t,
        winds,
        inputs: Inputs { zones: &zones, ground: Some(&ground), ..Default::default() },
        settings: &e,
    };
    let began = std::time::Instant::now();
    let (o, corridor) = options_kept(&r);
    let wall_ms = began.elapsed().as_secs_f64() * 1000.0;
    for line in report(&o.plan, frame.length) {
        println!("{line}");
    }
    // One line to compare runs by: the time taken, and each route's cost and shape, for checking a change to the
    // search left its answers as they were.
    let said = |d: &c2_route::search::Described| {
        let h = d.points.iter().fold(0u64, |h, p| {
            let x = (p.at.lat * 1e6).round() as i64 ^ ((p.at.lon * 1e6).round() as i64) << 20 ^ (p.alt_m.round() as i64) << 40;
            h.wrapping_mul(1_000_003).wrapping_add(x as u64)
        });
        format!("{} {:.4} {} pts #{:016x}", d.label, d.cost.total, d.points.len(), h)
    };
    let main = o.plan.outcome().map(|x| x.stats);
    println!(
        "BENCH wall {:.0} ms · search {:.0} ms, {} expanded · {} · options: {}",
        wall_ms,
        main.map_or(0.0, |s| s.ms),
        main.map_or(0, |s| s.expanded),
        o.route.as_ref().map_or_else(|| o.why_none.clone().unwrap_or_default(), said),
        o.options.iter().map(said).collect::<Vec<_>>().join(" | "),
    );
    // What the MINCO refinement did with each route.
    for d in o.route.iter().chain(o.options.iter()) {
        if !d.refine.is_empty() {
            println!("REFINE {}: {}", d.label, d.refine);
        }
    }
    // The route checked as the node checks a new order before taking it: a hard finding refuses it.
    if let Some(route) = &o.route {
        let wps: Vec<Waypoint> =
            route.points.iter().map(|p| Waypoint { at: p.at, alt_m: p.alt_m, airspeed_mps: p.airspeed_mps }).collect();
        let vehicle = Vehicle { ceiling_m: m.limits.ceiling_m, wind_limit_mps: m.limits.wind_mps, gust_limit_mps: m.limits.gust_mps, rcs_m2: m.nav.rcs_m2 };
        let params = Params::from_settings(&e, &vehicle);
        // As the node's check: the straight corridor, or a tube along a route far off the line.
        let along: Vec<Sd> = route.points.iter().map(|p| frame.to_sd(p.at)).collect();
        let tube = c2_route::tube::Tube::holding(&along, frame.length, params.terrain_radius + 2_000.0);
        let window = Window { from_ms: depart, to_ms: depart + 24 * 3_600_000 };
        let inputs = Inputs { zones: &zones, ground: Some(&ground), ..Default::default() };
        let c = Constraints::compile_tube(frame.clone(), tube, params, window, inputs);
        let lim = |v: f64| Limit { value: v, hard: true };
        let w = Walk {
            constraints: &c,
            model: &m,
            start: m.at_share(1.0, 0),
            winds,
            forecasts: &[],
            model_risk: 1.0,
            reserve_at_b: if m.endless { 0.0 } else { 0.15 },
            limits: Limits { wind: lim(m.limits.wind_mps), gust: lim(m.limits.gust_mps), ceiling: lim(m.limits.ceiling_m), icing: lim(4.0), turbulence: lim(4.0) },
            fuel_trusted: true,
        };
        let found = walk(&w, &wps, depart, depart);
        match found.iter().find(|f| f.hard) {
            Some(f) => println!("CHECK refused: {} · {}", f.what, f.detail),
            None => println!("CHECK taken ({} cautions)", found.len()),
        }
    }
    if let (Some(out), Some(k)) = (out, corridor) {
        std::fs::write(&out, view::mesh_json(&k, &o, depart, "{\"title\":\"replay\",\"scene\":true}")).expect("written");
        eprintln!("{out} written");
    }
}
