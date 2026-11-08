//! The planner's mesh for the development viewer (`frontend/dev/mesh.html`): one corridor built and searched for a
//! scene, written as JSON in the corridor's own frame (s along A→B, d across it, metres; altitudes m MSL).
//!
//! ```text
//! cargo run -p c2-route --release --example mesh_view -- [km] [keep-out radius km] [hills|flat] [westerly|calm] [out]
//! cargo run -p c2-route --release --example mesh_view -- 50 8 hills westerly ../frontend/dev/mesh.json
//! ```
//!
//! Settings can be changed as `KEY=VALUE` arguments anywhere in the list: `fine_spacing=250 band_step=150`.

use c2_route::compile::{Ground, Inputs, Outline, Zone, ZoneKind};
use c2_route::geo::{destination, Frame, LatLon, Sd};
use c2_route::perf::tables::Tables;
use c2_route::perf::{Model, Wind};
use c2_route::reach::{Aloft, Calm, Winds};
use c2_route::search::{options_kept, Request};
use c2_route::view;
use c2_route::settings::{resolve, Changes};

const T0: i64 = 1_800_000_000_000;
const KM: f64 = 1000.0;

struct Hills;
impl Ground for Hills {
    fn ground_msl(&self, p: LatLon) -> Option<f64> {
        Some(500.0 + 400.0 * (p.lat * 40.0).sin() * (p.lon * 37.0).cos())
    }
}

/// A westerly that strengthens with height and time and turns a little across the ground.
struct Westerly;
impl Winds for Westerly {
    fn aloft(&self, at: LatLon, alt: f64, t: i64) -> Option<Aloft> {
        let hours = (t - T0) as f64 / 3_600_000.0;
        let speed = 5.0 + alt / 400.0 + 2.0 * hours + 3.0 * (at.lat * 3.0).sin();
        let from = (250.0 + 10.0 * hours + 20.0 * (at.lon * 2.0).cos()).to_radians();
        Some(Aloft { wind: Wind { east_mps: -speed * from.sin(), north_mps: -speed * from.cos() }, temp_c: None, gust_mps: None })
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (sets, pos): (Vec<&String>, Vec<&String>) = args.iter().partition(|a| a.contains('='));
    let km: f64 = pos.first().and_then(|v| v.parse().ok()).unwrap_or(50.0);
    let ko_km: f64 = pos.get(1).and_then(|v| v.parse().ok()).unwrap_or(8.0);
    let hills = pos.get(2).is_none_or(|v| v.as_str() != "flat");
    let windy = pos.get(3).is_none_or(|v| v.as_str() != "calm");
    let out = pos.get(4).map_or("../frontend/dev/mesh.json".to_string(), |s| s.to_string());

    let m = Model::builtin("delta-vtol").expect("the delta wing");
    let t = Tables::build(&m);
    let a = LatLon::new(31.0, -7.0);
    let b = destination(a, 60.0, km * KM);
    let frame = Frame::new(a, b);
    let zones: Vec<Zone> = if ko_km > 0.0 {
        vec![Zone {
            id: "z".into(),
            name: "R-1".into(),
            kind: ZoneKind::KeepOut,
            outline: Outline::Circle { c: frame.to_latlon(Sd::new(km * KM / 2.0, 3.0 * KM)), r: ko_km * KM },
            floor: None,
            ceiling: None,
            windows: Vec::new(),
            hostile: false,
        }]
    } else {
        Vec::new()
    };
    let mut ch = Changes::default();
    for s in &sets {
        let (k, v) = s.split_once('=').unwrap();
        match v.parse::<f64>() {
            Ok(n) => ch.settings.insert(k.to_string(), n),
            Err(_) => ch.choices.insert(k.to_string(), v.to_string()).map(|_| 0.0),
        };
    }
    let e = resolve(0, &[&ch]);
    let r = Request {
        a,
        b,
        alt_m: 1500.0,
        depart_ms: T0,
        start: m.at_share(1.0, 0),
        model: &m,
        tables: &t,
        winds: if windy { &Westerly } else { &Calm },
        inputs: Inputs { zones: &zones, ground: if hills { Some(&Hills) } else { None }, ..Default::default() },
        settings: &e,
    };
    let (o, corridor) = options_kept(&r);
    let Some(k) = corridor else {
        eprintln!("no corridor: {:?}", o.why_none);
        std::process::exit(1);
    };
    let meta = format!(
        "{{\"title\":\"{km} km{}{}{}\",\"scene\":true}}",
        if ko_km > 0.0 { format!(" · keep-out {ko_km} km") } else { String::new() },
        if hills { " · hills" } else { "" },
        if windy { " · wind" } else { "" }
    );
    std::fs::write(&out, view::mesh_json(&k, &o, T0, &meta)).expect("written");
    eprintln!(
        "{out}: {} points × {} levels, {} joins; {}",
        k.mesh.len(),
        k.c.levels.len(),
        k.mesh.edges(),
        o.route.as_ref().map_or(o.why_none.clone().unwrap_or_default(), |d| format!("{:.2} kg, {:.0} min", d.cost.fuel_used, d.cost.time_s / 60.0))
    );
}
