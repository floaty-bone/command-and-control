//! How long a viewshed's every ray takes to work out: `cargo run -p c2-route --release --example time_viewshed`.
use std::sync::Arc;
use c2_route::compile::Ground;
use c2_route::geo::LatLon;
use c2_route::mask::Viewshed;

struct Sea;
impl Ground for Sea {
    fn ground_msl(&self, _: LatLon) -> Option<f64> {
        Some(0.0)
    }
}

fn main() {
    for range in [40_000.0, 200_000.0] {
        let v = Viewshed::new(LatLon::new(31.5, -7.9), 10.0, range, Arc::new(Sea), None, 0);
        let t = std::time::Instant::now();
        let mut sum = 0.0f64;
        for i in 0..v.rays {
            sum += v.ray(i).ground.iter().filter(|g| g.is_finite()).count() as f64;
        }
        println!("{:.0} km: {} rays × {} samples in {:.0} ms ({sum})", range / 1000.0, v.rays, v.ray(0).ground.len(), t.elapsed().as_secs_f64() * 1000.0);
    }
}
