//! Times the reach and its parts as the node works them out (`c2-node::diverts::work`) on real forecasts archived
//! from a node, the way the forecast is read there: every field sampled at a point, kept by 0.05°, 100 m and a
//! quarter hour.
//!
//! ```text
//! cargo run -p c2-route --example reach_time -- archive/wx
//! ```

use std::sync::Mutex;
use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

use c2_route::compile::{Constraints, Inputs, Params, Vehicle, Weather, Window, Wx};
use c2_route::geo::{Frame, LatLon};
use c2_route::mesh::Mesh;
use c2_route::perf::{self, air, Model, Wind};
use c2_route::reach::{self, Aloft, Calm, Flyer, Speed, Way, Winds};
use c2_route::settings::resolve;
use c2_wx::{Tile, Tiles};

type Key = (i64, i64, i64, i64);

struct Held {
    tiles: Tiles,
    model: String,
    kept: Mutex<HashMap<Key, Option<[f64; 8]>>>,
    asked: Mutex<(u64, u64)>,
}

impl Held {
    fn sample(&self, lat: f64, lon: f64, alt: f64, t: i64) -> Option<[f64; 8]> {
        let key = ((lat * 20.0).round() as i64, (lon * 20.0).round() as i64, (alt / 100.0).round() as i64, t / 900_000);
        self.asked.lock().unwrap().0 += 1;
        if let Some(v) = self.kept.lock().unwrap().get(&key) {
            return *v;
        }
        self.asked.lock().unwrap().1 += 1;
        let v = self.tiles.fields(&self.model, &HELD, lat, lon, alt, t);
        self.kept.lock().unwrap().insert(key, v);
        v
    }
}

const HELD: [&str; 8] = ["u", "v", "t", "gust", "orog", "ice", "edr", "prate"];

fn field(v: &[f64; 8], name: &str) -> Option<f64> {
    let k = HELD.iter().position(|n| *n == name)?;
    Some(v[k]).filter(|x| x.is_finite())
}

impl Winds for Held {
    fn aloft(&self, at: LatLon, alt: f64, t: i64) -> Option<Aloft> {
        let v = self.sample(at.lat, at.lon, alt, t)?;
        Some(Aloft {
            wind: Wind { east_mps: field(&v, "u")?, north_mps: field(&v, "v")? },
            temp_c: field(&v, "t").map(|k| k - 273.15),
            gust_mps: None,
        })
    }
}

impl Weather for Held {
    fn at(&self, at: LatLon, alt: f64, t: i64) -> Option<Wx> {
        let v = self.sample(at.lat, at.lon, alt, t)?;
        Some(Wx {
            wind_mps: field(&v, "u")?.hypot(field(&v, "v")?),
            gust_mps: None,
            icing: field(&v, "ice").map_or(0, |i| i.round().clamp(0.0, 3.0) as u8),
            edr: field(&v, "edr").unwrap_or(f64::NAN),
            precip_mm_h: field(&v, "prate").unwrap_or(0.0),
        })
    }
}

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| "archive/wx".into());
    let mut tiles = Tiles::new();
    let mut run = 0;
    for entry in std::fs::read_dir(Path::new(&dir)).expect("the archive") {
        let Ok(bytes) = std::fs::read(entry.expect("an entry").path()) else { continue };
        let Ok(t) = Tile::decode(&bytes) else { continue };
        if t.model == "GFS" {
            run = run.max(t.run_ms);
            tiles.add(t);
        }
    }
    println!("{} GFS tiles", tiles.len());
    let held = Held { tiles, model: "GFS".into(), kept: Mutex::new(HashMap::new()), asked: Mutex::new((0, 0)) };
    let model = Model::builtin("delta-vtol").expect("the delta wing");
    let start = model.at_share(0.85, 0);
    let at = LatLon::new(31.0536, -7.9018);
    let alt = 5800.0;
    let now = run + 2 * 3_600_000;
    let e = resolve(0, &[]);

    {
        let t0 = Instant::now();
        let mut n = 0;
        for i in 0..100_000 {
            let (lat, lon) = (29.0 + (i % 317) as f64 * 0.013, -10.0 + (i % 293) as f64 * 0.017);
            n += held.tiles.sample("GFS", lat, lon, (i % 21) as f64 * 300.0, now + (i % 4) as i64 * 3_600_000).map_or(0, |s| s.values.len());
        }
        let first = held.tiles.iter().next().unwrap();
        println!(
            "100k raw samples: {:.0} ms, {} values; a tile: {} fields, {} levels, {} steps, {}x{}",
            t0.elapsed().as_secs_f64() * 1000.0,
            n,
            first.fields.len(),
            first.levels.len(),
            first.steps.len(),
            first.nlat,
            first.nlon
        );
        let t0 = Instant::now();
        let e = resolve(0, &[]);
        let vehicle = Vehicle { ceiling_m: model.limits.ceiling_m, wind_limit_mps: 15.0, gust_limit_mps: 20.0, rcs_m2: model.nav.rcs_m2 };
        let spec = reach::disc_spec(250_000.0);
        let mut params = Params::from_settings(&e, &vehicle);
        params.lateral_spacing = spec.lateral;
        params.fine_spacing = spec.fine;
        params.terrain_sample = spec.fine / 2.0;
        let _ = Constraints::compile(Frame::new(at, at), spec.width, params, Window { from_ms: now, to_ms: now + 3 * 3_600_000 }, Inputs::default());
        println!("compile without weather: {:.0} ms", t0.elapsed().as_secs_f64() * 1000.0);
    }
    let began = Instant::now();
    let lap = |what: &str, t: &mut Instant| {
        let a = held.asked.lock().unwrap();
        println!("{what:>10}: {:>8.0} ms  (samples asked {}, worked out {})", t.elapsed().as_secs_f64() * 1000.0, a.0, a.1);
        *t = Instant::now();
    };
    let mut t = Instant::now();
    let full = model.left(&model.full(start.stores));
    let spare = (model.left(&start) - 0.05 * full).max(0.0);
    let speed = Flyer::new(&model, &Calm, Speed::BestRange, alt).still_air_mps(&start).max(1.0);
    let per_unit = perf::specific_range(&model, &start, &air::at(alt, None), speed, 0.0).unwrap_or(0.0);
    let radius = (spare * per_unit * 1.2).clamp(5_000.0, reach::MAX_DISC_M);
    let to_ms = now + ((spare * per_unit / speed).min(12.0 * 3600.0) * 1000.0) as i64 + 1_800_000;
    println!("radius {:.0} km, window {:.1} h", radius / 1000.0, (to_ms - now) as f64 / 3.6e6);
    let vehicle = Vehicle { ceiling_m: model.limits.ceiling_m, wind_limit_mps: 15.0, gust_limit_mps: 20.0, rcs_m2: model.nav.rcs_m2 };
    let spec = reach::disc_spec(radius);
    let mut params = Params::from_settings(&e, &vehicle);
    params.lateral_spacing = spec.lateral;
    params.fine_spacing = spec.fine;
    params.terrain_sample = spec.fine / 2.0;
    let frame = Frame::new(at, at);
    let inputs = Inputs { weather: Some(&held as &dyn Weather), ..Inputs::default() };
    let c = Constraints::compile(frame.clone(), spec.width, params, Window { from_ms: now, to_ms }, inputs);
    lap("compile", &mut t);
    let mesh = Mesh::build(frame, &spec, &c.outlines()).expect("the mesh");
    println!("mesh {} points", mesh.len());
    lap("mesh", &mut t);
    let flyer = Flyer::new(&model, &held, Speed::BestRange, alt);
    let f = reach::field(&mesh, &c, &flyer, &start, mesh.a, Way::Out, now, model.left(&start));
    println!("field reached {}", f.used.iter().filter(|u| u.is_finite()).count());
    lap("field", &mut t);
    let ring = reach::ring(&flyer, at, Some(at), &start, now, 0.15 * full, 72);
    println!("ring furthest {:.0} km", ring.far_m.iter().cloned().fold(0.0, f64::max) / 1000.0);
    lap("ring", &mut t);
    println!("all {:.0} ms", began.elapsed().as_secs_f64() * 1000.0);
}
