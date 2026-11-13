//! The demo's orders over the High Atlas planned on Copernicus GLO-30 (TERRAIN_PLAN.md step 2), twice on the same
//! squares: reading the posts themselves (each 30 m cell its highest post, as the node now plans), and sampling every
//! 90 m as before. Prints each order's plan time and route both ways, and how high the direct line must fly.
//!
//! `cargo run --release -p c2-node --example glo30_plan -- <store dir> <egm2008-1.pgm> [setting=value…]`
//!
//! Squares are made from the store (fetching the tiles it lacks) over 30.75–32°N, 8.5–6.75°W.

use std::sync::Arc;
use std::time::Instant;

use c2_node::onboard::HeldGround;
use c2_node::pb::WeatherTile;
use c2_node::weather::{store, terrain};
use c2_route::compile::{Ground, Inputs};
use c2_route::dem::Square;
use c2_route::geo::{distance_m, LatLon};
use c2_route::perf::tables::Tables;
use c2_route::perf::Model;
use c2_route::reach::Calm;
use c2_route::search::{options, Request};
use c2_route::settings::{resolve, Changes};

/// The same squares, read only by sampling: what the planner did before the posts were read.
struct Sampled<'a>(&'a HeldGround);

impl Ground for Sampled<'_> {
    fn ground_msl(&self, at: LatLon) -> Option<f64> {
        self.0.ground_msl(at)
    }
    fn may_hold(&self, at: LatLon, r: f64) -> bool {
        self.0.may_hold(at, r)
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [dir, grid, rest @ ..] = &args[..] else {
        return Err("usage: glo30_plan <store dir> <egm2008-1.pgm> [setting=value…]".into());
    };
    c2_route::geoid2008::load(std::path::Path::new(grid))?;
    let st = store::Store::open(std::path::Path::new(dir), store::AWS, 50.0)?;
    let t0 = Instant::now();
    let mut squares = Vec::new();
    let mut lat = 30.75;
    while lat < 32.0 - 1e-9 {
        let mut lon = -8.5;
        while lon < -6.75 - 1e-9 {
            let t = terrain::glo30_square(&st, lat, lon).await?;
            let elev = t.field("elev").ok_or("no elev")?.values.clone();
            let sq = Square::new(t.lat0, t.lon0, t.dlat, t.dlon, t.nlat, t.nlon, elev);
            let wt = WeatherTile { lat0: lat, lon0: lon, size_deg: 0.25, object_id: format!("{lat},{lon}"), ..Default::default() };
            squares.push((wt, Arc::new(sq)));
            lon += 0.25;
        }
        lat += 0.25;
    }
    eprintln!("{} squares made in {:.1} s", squares.len(), t0.elapsed().as_secs_f64());
    let ground = HeldGround::new(squares);

    let mut ch = Changes::default();
    for s in rest {
        let (k, v) = s.split_once('=').ok_or("key=value")?;
        ch.settings.insert(k.to_string(), v.parse().map_err(|_| "a number")?);
    }
    let e = resolve(0, &[&ch]);
    let m = Model::builtin("delta-vtol").ok_or("the delta wing")?;
    let t = Tables::build(&m);
    // ALPHA-1 at home (vehicles/fleet.ts), at 1,000 m, to places in and over the High Atlas (as plan_terrain).
    let a = LatLon::new(31.72, -7.85);
    let to = [
        ("foothills", LatLon::new(31.45, -7.85)),
        ("Atlas 31.04 -7.92", LatLon::new(31.045, -7.925)),
        ("Toubkal side", LatLon::new(31.10, -7.70)),
        ("east", LatLon::new(31.50, -7.40)),
        ("over to Ouarzazate", LatLon::new(30.92, -6.91)),
    ];
    // The terrain floor alone over the longest order's corridor, 40 km wide, both ways.
    {
        let (a, b) = (LatLon::new(31.72, -7.85), LatLon::new(30.92, -6.91));
        let frame = c2_route::geo::Frame::new(a, b);
        let area = c2_route::shape::Bbox { s0: -20_000.0, d0: -20_000.0, s1: frame.length + 20_000.0, d1: 20_000.0 };
        struct Corners<'a>(&'a HeldGround);
        impl Ground for Corners<'_> {
            fn ground_msl(&self, at: LatLon) -> Option<f64> {
                self.0.ground_msl(at)
            }
            fn post_spacing_m(&self) -> Option<f64> {
                self.0.post_spacing_m()
            }
            fn highest_in(&self, _: f64, _: f64, _: f64, _: f64) -> Option<f64> {
                Some(0.0)
            }
        }
        let corners_only = Corners(&ground);
        for (how, g, sample) in [
            ("posts", &ground as &dyn Ground, 0.0),
            ("sampled", &Sampled(&ground) as &dyn Ground, 0.0),
            ("posts at 90 m cells", &ground as &dyn Ground, 90.0),
            ("30 m cells, no reading (geometry only)", &corners_only as &dyn Ground, 0.0),
        ] {
            let t0 = Instant::now();
            let r = c2_route::compile::terrain::Raster::build(&frame, area, g, 300.0, 150.0, 1000.0, sample);
            eprintln!("floor over 166 × 40 km, {how}: {} × {} cells of {:.1} m in {} ms", r.nx, r.ny, r.cell, t0.elapsed().as_millis());
        }
    }
    println!("| To | km | Read | Plan | Route | Lowest over ground | Direct line's floor |");
    println!("| -- | -- | ---- | ---- | ----- | ------------------ | ------------------- |");
    for (name, b) in to {
        for (how, g) in [("posts, 30 m", &ground as &dyn Ground), ("sampled, 90 m", &Sampled(&ground) as &dyn Ground)] {
            let r = Request {
                a,
                b,
                alt_m: 1000.0,
                depart_ms: 1_800_000_000_000,
                start: m.at_share(0.76, 0),
                model: &m,
                tables: &t,
                winds: &Calm,
                inputs: Inputs { ground: Some(g), ..Default::default() },
                settings: &e,
            };
            let t0 = Instant::now();
            let o = options(&r);
            let ms = t0.elapsed().as_millis();
            // The least height over GLO-30's ground along the route, every 30 m: what the plan leaves between the
            // aircraft and the posts.
            let (route, low) = match &o.route {
                Some(d) => {
                    let mut low = f64::INFINITY;
                    for w in d.points.windows(2) {
                        let (p, q) = (w[0].at, w[1].at);
                        let n = (distance_m(p, q) / 30.0).ceil().max(1.0) as usize;
                        for k in 0..=n {
                            let f = k as f64 / n as f64;
                            let at = LatLon::new(p.lat + (q.lat - p.lat) * f, p.lon + (q.lon - p.lon) * f);
                            if let Some(gm) = ground.ground_msl(at) {
                                low = low.min(w[0].alt_m + (w[1].alt_m - w[0].alt_m) * f - gm);
                            }
                        }
                    }
                    (format!("{:.2} kg, {:.1} min", d.cost.fuel_used, d.cost.time_s / 60.0), format!("{low:.0} m"))
                }
                None => (format!("none: {}", o.why_none.clone().unwrap_or_default()), "—".into()),
            };
            let floor = c2_route::compile::terrain::line_floor(a, b, g, 300.0, 150.0, 1000.0);
            println!(
                "| {name} | {:.0} | {how} | {ms} ms{} | {route} | {low} | {} |",
                distance_m(a, b) / 1000.0,
                if o.out_of_time { " (out of time)" } else { "" },
                floor.map_or("—".into(), |f| format!("{f:.1} m"))
            );
        }
    }
    Ok(())
}
