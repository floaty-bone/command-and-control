//! What a geodesic costs here: `cargo run -p c2-route --release --example time_geo`.
use std::sync::Arc;
use c2_route::compile::Ground;
use c2_route::geo::{destination, leg, short_leg, LatLon};
use c2_route::mask::Viewshed;

struct Sea;
impl Ground for Sea {
    fn ground_msl(&self, _: LatLon) -> Option<f64> {
        Some(0.0)
    }
}

fn haversine(a: LatLon, b: LatLon) -> (f64, f64) {
    let (p1, p2) = (a.lat.to_radians(), b.lat.to_radians());
    let dl = (b.lon - a.lon).to_radians();
    let h = ((p2 - p1) / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    let y = dl.sin() * p2.cos();
    let x = p1.cos() * p2.sin() - p1.sin() * p2.cos() * dl.cos();
    (2.0 * 6_371_008.8 * h.sqrt().asin(), y.atan2(x).to_degrees())
}

fn main() {
    let a = LatLon::new(31.5, -7.9);
    let pts: Vec<LatLon> = (0..1_000_000).map(|i| destination(a, (i % 360) as f64, 1000.0 + (i % 150_000) as f64)).collect();
    let time = |what: &str, f: &dyn Fn(LatLon) -> f64| {
        let t = std::time::Instant::now();
        let s: f64 = pts.iter().map(|&p| f(p)).sum();
        println!("{what}: {:.3} µs each ({s:.0})", t.elapsed().as_secs_f64());
    };
    time("haversine + bearing", &|p| { let (d, c) = haversine(a, p); d + c });
    time("Karney inverse (leg)", &|p| { let (d, c) = leg(a, p); d + c });
    let near: Vec<LatLon> = pts.iter().map(|&p| destination(p, 45.0, 2000.0)).collect();
    let t = std::time::Instant::now();
    let s: f64 = pts.iter().zip(&near).map(|(&p, &q)| { let (d, c) = short_leg(p, q); d + c }).sum();
    println!("short_leg (a 2 km join): {:.3} µs each ({s:.0})", t.elapsed().as_secs_f64());
    let v = Viewshed::new(a, 10.0, 160_000.0, Arc::new(Sea), None, 0);
    for i in 0..v.rays { v.ray(i); }
    time("mask_msl", &|p| v.mask_msl(p).unwrap_or(0.0).max(-1e9));
}
