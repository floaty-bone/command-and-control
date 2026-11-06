//! The sphere, and the planner's frame on it: distance along the direct line from A (`s`) and across it, positive
//! to the right of the track (`d`). Every mesh point and every volume's outline is held in this frame, so a route
//! of any length plans on one flat-looking sheet whose error is the cosine of the cross-track angle (under 0.1% at
//! 250 km off the line).

pub const EARTH_R: f64 = 6_371_008.8;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LatLon {
    pub lat: f64,
    pub lon: f64,
}

impl LatLon {
    pub fn new(lat: f64, lon: f64) -> LatLon {
        LatLon { lat, lon }
    }
}

type V3 = [f64; 3];

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn scale(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn unit(a: V3) -> V3 {
    let n = dot(a, a).sqrt();
    if n == 0.0 { a } else { scale(a, 1.0 / n) }
}

fn vec_of(p: LatLon) -> V3 {
    let (la, lo) = (p.lat.to_radians(), p.lon.to_radians());
    [la.cos() * lo.cos(), la.cos() * lo.sin(), la.sin()]
}

fn of_vec(v: V3) -> LatLon {
    LatLon {
        lat: v[2].clamp(-1.0, 1.0).asin().to_degrees(),
        lon: v[1].atan2(v[0]).to_degrees(),
    }
}

/// Great-circle distance, metres.
pub fn distance_m(a: LatLon, b: LatLon) -> f64 {
    let (p1, p2) = (a.lat.to_radians(), b.lat.to_radians());
    let dp = p2 - p1;
    let dl = (b.lon - a.lon).to_radians();
    let h = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    2.0 * EARTH_R * h.sqrt().min(1.0).asin()
}

/// Initial course from `a` to `b`, degrees true.
pub fn bearing_deg(a: LatLon, b: LatLon) -> f64 {
    let (p1, p2) = (a.lat.to_radians(), b.lat.to_radians());
    let dl = (b.lon - a.lon).to_radians();
    let y = dl.sin() * p2.cos();
    let x = p1.cos() * p2.sin() - p1.sin() * p2.cos() * dl.cos();
    y.atan2(x).to_degrees().rem_euclid(360.0)
}

/// The point `dist_m` from `a` on course `bearing_deg`.
pub fn destination(a: LatLon, bearing_deg: f64, dist_m: f64) -> LatLon {
    let (p1, l1) = (a.lat.to_radians(), a.lon.to_radians());
    let th = bearing_deg.to_radians();
    let dr = dist_m / EARTH_R;
    let p2 = (p1.sin() * dr.cos() + p1.cos() * dr.sin() * th.cos()).clamp(-1.0, 1.0).asin();
    let l2 = l1 + (th.sin() * dr.sin() * p1.cos()).atan2(dr.cos() - p1.sin() * p2.sin());
    LatLon {
        lat: p2.to_degrees(),
        lon: ((l2.to_degrees() + 540.0) % 360.0) - 180.0,
    }
}

/// A point in the frame, metres: along the track from A, and across it to the right.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Sd {
    pub s: f64,
    pub d: f64,
}

impl Sd {
    pub fn new(s: f64, d: f64) -> Sd {
        Sd { s, d }
    }

    /// Distance in the frame, metres: the ground distance to within the cross-track cosine.
    pub fn dist(self, o: Sd) -> f64 {
        (self.s - o.s).hypot(self.d - o.d)
    }
}

/// The frame of the direct line from A to B.
#[derive(Debug, Clone)]
pub struct Frame {
    pub a: LatLon,
    pub b: LatLon,
    /// A to B along the great circle, metres.
    pub length: f64,
    av: V3,
    /// The track's direction at A.
    tv: V3,
    /// The great circle's pole, to the left of the track.
    nv: V3,
}

impl Frame {
    /// A frame along A to B. When they are the same point (a hold, a hover), the track points north.
    pub fn new(a: LatLon, b: LatLon) -> Frame {
        let av = vec_of(a);
        let bv = vec_of(b);
        let length = distance_m(a, b);
        let nv = if length > 1.0 {
            unit(cross(av, bv))
        } else {
            let (la, lo) = (a.lat.to_radians(), a.lon.to_radians());
            let north = [-la.sin() * lo.cos(), -la.sin() * lo.sin(), la.cos()];
            unit(cross(av, north))
        };
        let tv = unit(cross(nv, av));
        Frame { a, b, length, av, tv, nv }
    }

    pub fn to_sd(&self, p: LatLon) -> Sd {
        let pv = vec_of(p);
        let across = dot(pv, self.nv).clamp(-1.0, 1.0);
        let q = add(pv, scale(self.nv, -across));
        Sd {
            s: EARTH_R * dot(q, self.tv).atan2(dot(q, self.av)),
            d: -EARTH_R * across.asin(),
        }
    }

    pub fn to_latlon(&self, p: Sd) -> LatLon {
        let sigma = p.s / EARTH_R;
        let delta = p.d / EARTH_R;
        let on = add(scale(self.av, sigma.cos()), scale(self.tv, sigma.sin()));
        of_vec(add(scale(on, delta.cos()), scale(self.nv, -delta.sin())))
    }

    /// The frame's axes at a point, as east and north metres per metre of `s` and of `d`: how a velocity over the
    /// ground (a moving storm cell) reads in the frame.
    pub fn velocity_sd(&self, at: LatLon, course_deg: f64, speed_mps: f64) -> Sd {
        let here = self.to_sd(at);
        let step = 1000.0;
        let ahead = self.to_sd(destination(at, course_deg, step));
        Sd {
            s: (ahead.s - here.s) / step * speed_mps,
            d: (ahead.d - here.d) / step * speed_mps,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_round_trips_and_measures() {
        let a = LatLon::new(31.6, -8.0);
        let b = LatLon::new(33.6, -5.5);
        let f = Frame::new(a, b);
        let sb = f.to_sd(b);
        assert!((sb.s - f.length).abs() < 0.5 && sb.d.abs() < 0.5, "{sb:?}");
        assert!(f.to_sd(a).s.abs() < 1e-6);
        // Right of track is positive: east of a northbound line.
        let n = Frame::new(LatLon::new(0.0, 0.0), LatLon::new(1.0, 0.0));
        assert!(n.to_sd(LatLon::new(0.5, 0.1)).d > 0.0);
        for (s, d) in [(0.0, 0.0), (12_345.0, -40_000.0), (300_000.0, 150_000.0), (-20_000.0, 5_000.0)] {
            let p = f.to_latlon(Sd::new(s, d));
            let back = f.to_sd(p);
            assert!((back.s - s).abs() < 1e-3 && (back.d - d).abs() < 1e-3, "{s} {d} -> {back:?}");
        }
        // Cross-track distance is the ground distance to the line.
        let off = f.to_latlon(Sd::new(100_000.0, 30_000.0));
        let foot = f.to_latlon(Sd::new(100_000.0, 0.0));
        assert!((distance_m(off, foot) - 30_000.0).abs() < 1.0);
    }

    #[test]
    fn a_point_frame_points_north() {
        let a = LatLon::new(45.0, 7.0);
        let f = Frame::new(a, a);
        let north = f.to_sd(destination(a, 0.0, 5000.0));
        assert!((north.s - 5000.0).abs() < 1.0 && north.d.abs() < 1.0);
        let v = f.velocity_sd(a, 90.0, 10.0);
        assert!((v.d - 10.0).abs() < 0.01 && v.s.abs() < 0.01, "{v:?}");
    }
}
