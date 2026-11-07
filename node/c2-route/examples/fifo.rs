//! The first-in-first-out test (ROUTE_PLANNING_PLAN step 4.1): every plan run twice on real forecasts, once with
//! time as a label only (`time_in_state = off`) and once with time in the state (`on`). Where they differ by more
//! than 0.5%, first in, first out fails there, and `time_in_state = auto` must put time in the state in those bands
//! (`search::FIFO_BANDS`).
//!
//! The forecasts are weather tiles archived from a node's database (GFS and ECMWF runs over the operating area):
//!
//! ```text
//! cargo run -p c2-route --release --example fifo -- archive/wx
//! ```

use std::sync::Mutex;
use std::collections::HashMap;
use std::path::Path;

use c2_route::compile::Inputs;
use c2_route::geo::{distance_m, LatLon};
use c2_route::perf::tables::Tables;
use c2_route::perf::{Model, Wind};
use c2_route::reach::{Aloft, Winds};
use c2_route::search::{plan, Request, Visit};
use c2_route::settings::{resolve, Changes};
use c2_wx::{Tile, Tiles};

/// One model's run, read point by point, every answer kept.
struct Held<'a> {
    tiles: &'a Tiles,
    model: String,
    kept: Mutex<HashMap<Key, Option<Aloft>>>,
}

impl Winds for Held<'_> {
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

const HOUR: i64 = 3_600_000;

/// A model's latest run held: when, its forecast hours, and the box it covers (south, west, north, east).
type Run = (i64, Vec<u16>, (f64, f64, f64, f64));
/// What is kept of one answer: the point (1e-5°), height and time asked.
type Key = (i64, i64, i64, i64);

fn main() {
    let dir = std::env::args().nth(1).unwrap_or_else(|| "archive/wx".into());
    let mut tiles = Tiles::new();
    let mut runs: HashMap<String, Run> = HashMap::new();
    for entry in std::fs::read_dir(Path::new(&dir)).expect("the archive") {
        let path = entry.expect("an entry").path();
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let Ok(t) = Tile::decode(&bytes) else { continue };
        let r = runs.entry(t.model.clone()).or_insert((0, Vec::new(), (90.0, 180.0, -90.0, -180.0)));
        if t.run_ms > r.0 {
            *r = (t.run_ms, Vec::new(), (90.0, 180.0, -90.0, -180.0));
        }
        if t.run_ms == r.0 {
            r.1.extend(t.steps.iter().copied());
            let top = t.lat0 + t.dlat * (t.nlat - 1) as f64;
            let east = t.lon0 + t.dlon * (t.nlon - 1) as f64;
            r.2 = (r.2.0.min(t.lat0), r.2.1.min(t.lon0), r.2.2.max(top), r.2.3.max(east));
        }
        tiles.add(t);
    }
    let mut models: Vec<_> = runs.into_iter().collect();
    models.sort_by(|a, b| a.0.cmp(&b.0));
    for (m, (run, steps, bounds)) in &mut models {
        steps.sort_unstable();
        steps.dedup();
        println!("{m}: run {} h after the epoch, steps {:?}, lat {:.1}..{:.1}, lon {:.1}..{:.1}", *run / HOUR, steps, bounds.0, bounds.2, bounds.1, bounds.3);
    }
    let model = Model::builtin("delta-vtol").expect("the delta wing");
    let tables = Tables::build(&model);
    let places = [
        ("Marrakesh", LatLon::new(31.63, -8.01)),
        ("Agadir", LatLon::new(30.42, -9.60)),
        ("Ouarzazate", LatLon::new(30.92, -6.91)),
        ("Casablanca", LatLon::new(33.57, -7.59)),
        ("Fes", LatLon::new(34.03, -5.00)),
        ("Errachidia", LatLon::new(31.93, -4.43)),
    ];
    let routes = [(0, 2), (0, 1), (0, 3), (0, 4), (3, 4), (1, 5), (2, 0), (4, 0)];
    println!();
    println!("| Model | Route | km | Departs | Preset | Off | On | Differs | Levels flown |");
    println!("| ----- | ----- | -- | ------- | ------ | --- | -- | ------- | ------------ |");
    let mut worst: f64 = 0.0;
    let mut failing: Vec<f64> = Vec::new();
    let mut count = 0;
    for (name, (run, steps, _)) in &models {
        let held = Held { tiles: &tiles, model: name.clone(), kept: Mutex::new(HashMap::new()) };
        let last = *steps.last().unwrap_or(&0) as i64;
        // Departures through the run, leaving three hours of it to fly in.
        let departs: Vec<i64> = [0, 6, 12].iter().map(|h| run + h * HOUR).filter(|&t| t + 3 * HOUR <= run + last * HOUR).collect();
        for &(i, j) in &routes {
            let (a, b) = (places[i].1, places[j].1);
            for &depart in &departs {
                for (preset, pi) in [("Range", 0usize), ("Fastest", 1usize)] {
                    let mut costs = Vec::new();
                    let mut levels = String::new();
                    for mode in ["off", "on"] {
                        let ch = Changes {
                            settings: [("budget".to_string(), 60_000.0), ("max_flight_time".to_string(), 180.0)].into(),
                            choices: [("time_in_state".to_string(), mode.to_string())].into(),
                        };
                        let e = resolve(pi, &[&ch]);
                        let r = Request {
                            a,
                            b,
                            alt_m: 1500.0,
                            depart_ms: depart,
                            start: model.at_share(1.0, 0),
                            model: &model,
                            tables: &tables,
                            winds: &held,
                            inputs: Inputs::default(),
                            settings: &e,
                        };
                        let p = plan(&r);
                        let found = p.outcome().and_then(|o| o.found.clone());
                        costs.push(found.as_ref().map(|f| (f.cost.total, f.proven)));
                        if mode == "on"
                            && let Some(f) = &found
                        {
                            levels = flown(&f.visits);
                        }
                    }
                    count += 1;
                    let (off, on) = (costs[0], costs[1]);
                    let differs = match (off, on) {
                        (Some((x, _)), Some((y, _))) => (x - y).abs() / x.max(y) * 100.0,
                        _ => f64::NAN,
                    };
                    if differs > 0.5 {
                        failing.push(differs);
                    }
                    if differs.is_finite() {
                        worst = worst.max(differs);
                    }
                    let shown = |c: Option<(f64, bool)>| match c {
                        Some((x, true)) => format!("{x:.2}"),
                        Some((x, false)) => format!("{x:.2}*"),
                        None => "none".into(),
                    };
                    println!(
                        "| {name} | {}–{} | {:.0} | +{} h | {preset} | {} | {} | {:.3}% | {levels} |",
                        places[i].0,
                        places[j].0,
                        distance_m(a, b) / 1000.0,
                        (depart - run) / HOUR,
                        shown(off),
                        shown(on),
                        differs,
                    );
                }
            }
        }
    }
    println!();
    println!("{count} plans; the largest difference {worst:.3}%; {} past 0.5% (* not proven within the budget)", failing.len());
}

/// The cruise levels a route spends its time at, by share of distance: "6000 m 92%, 5700 m 8%".
fn flown(v: &[Visit]) -> String {
    let mut by: HashMap<i64, f64> = HashMap::new();
    let mut total = 0.0;
    for w in v.windows(2) {
        let d = distance_m(w[0].at, w[1].at);
        *by.entry(w[1].alt_m.round() as i64).or_default() += d;
        total += d;
    }
    let mut v: Vec<_> = by.into_iter().collect();
    v.sort_by(|a, b| b.1.total_cmp(&a.1));
    v.iter().take(3).map(|(a, d)| format!("{a} m {:.0}%", d / total * 100.0)).collect::<Vec<_>>().join(", ")
}
