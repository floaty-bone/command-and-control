//! The Earth, and the planner's frame on it (GEODESY_PLAN step 4).
//!
//! **Distances and courses are on the WGS-84 ellipsoid**, as a flight management system measures them: `distance_m`,
//! `bearing_deg`, `leg` and `destination` solve the geodesic problems by Karney's algorithm (`geographiclib-rs`),
//! exact to nanometres anywhere, the poles and the antipodes included. `short_leg` measures the joins of a mesh, a few
//! kilometres each, by the local radii of curvature: as cheap as the haversine, within half a millimetre of Karney
//! up to 2.5 km and 4 mm up to its 5 km limit.
//!
//! **The frame is a spherical parameterisation**: distance along the great circle from A (`s`) and across it,
//! positive to the right of the track (`d`), on a sphere of the mean radius. (s, d) only name points; every metre
//! that matters (a join, a leg, fuel, wind) is measured between their true latitudes and longitudes on the ellipsoid.
//! A shape measured in the sheet is off by the sheet's scale, the cosine of the cross-track angle (under 0.1% at
//! 250 km off the line); `compile` corrects for it (step 6).

use std::sync::OnceLock;

use geographiclib_rs::{DirectGeodesic, Geodesic, InverseGeodesic};

/// The mean Earth radius (IUGG), metres: the frame's sphere, and the curve of a line of sight (`mask`).
pub const EARTH_R: f64 = 6_371_008.8;
/// WGS-84's semi-major axis, metres, and flattening.
pub const WGS84_A: f64 = 6_378_137.0;
pub const WGS84_F: f64 = 1.0 / 298.257_223_563;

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

fn wgs84() -> &'static Geodesic {
    static G: OnceLock<Geodesic> = OnceLock::new();
    G.get_or_init(Geodesic::wgs84)
}

/// A longitude in [−180, 180).
fn wrap_lon(lon: f64) -> f64 {
    (lon + 180.0).rem_euclid(360.0) - 180.0
}

/// Geodesic distance on WGS-84, metres.
pub fn distance_m(a: LatLon, b: LatLon) -> f64 {
    wgs84().inverse(a.lat, a.lon, b.lat, b.lon)
}

/// Initial course of the geodesic from `a` to `b`, degrees true, 0–360.
pub fn bearing_deg(a: LatLon, b: LatLon) -> f64 {
    let (azi1, _, _): (f64, f64, f64) = wgs84().inverse(a.lat, a.lon, b.lat, b.lon);
    azi1.rem_euclid(360.0)
}

/// The geodesic from `a` to `b`: its length, metres, and initial course, degrees true, in one solution.
pub fn leg(a: LatLon, b: LatLon) -> (f64, f64) {
    let (s12, azi1, _, _): (f64, f64, f64, f64) = wgs84().inverse(a.lat, a.lon, b.lat, b.lon);
    (s12, azi1.rem_euclid(360.0))
}

/// The point `dist_m` from `a` along the geodesic leaving it on course `bearing_deg`.
pub fn destination(a: LatLon, bearing_deg: f64, dist_m: f64) -> LatLon {
    let (lat, lon): (f64, f64) = wgs84().direct(a.lat, a.lon, bearing_deg, dist_m);
    LatLon { lat, lon: wrap_lon(lon) }
}

/// One geodesic leaving a point on a course, solved once, for many points along it: a viewshed's ray samples
/// thousands, each far cheaper than `destination` (the same points, tested).
pub struct GeodesicPath(geographiclib_rs::GeodesicLine);

impl GeodesicPath {
    pub fn new(from: LatLon, course_deg: f64) -> GeodesicPath {
        use geographiclib_rs::capability as caps;
        let c = caps::LATITUDE | caps::LONGITUDE | caps::DISTANCE_IN;
        GeodesicPath(geographiclib_rs::GeodesicLine::new(wgs84(), from.lat, from.lon, course_deg, Some(c), None, None))
    }

    /// The point `dist_m` along it.
    pub fn at(&self, dist_m: f64) -> LatLon {
        use geographiclib_rs::capability as caps;
        let (_, lat, lon, ..) = self.0._gen_position(false, dist_m, caps::LATITUDE | caps::LONGITUDE);
        LatLon { lat, lon: wrap_lon(lon) }
    }
}

/// Past this, or past `SHORT_MAX_LAT`, `short_leg` hands over to Karney: the local radii's error grows as the cube
/// of the distance and the square of the latitude's tangent.
const SHORT_MAX_M: f64 = 5_000.0;
const SHORT_MAX_LAT: f64 = 80.0;

/// A short leg's length, metres, and its course halfway along, degrees true: by the meridian's and the prime
/// vertical's radii of curvature at the middle latitude, within 0.5 mm of the geodesic up to 2.5 km and 4 mm up to
/// 5 km (tested), at the haversine's cost. The middle course is the leg's own for the wind; the meridians converge, so the
/// course leaving (`leg`) differs by half the convergence (1 mrad over 2.5 km at 79°). Longer legs, and legs near the
/// poles, are measured by `leg`, their course the one leaving.
pub fn short_leg(a: LatLon, b: LatLon) -> (f64, f64) {
    let e2 = WGS84_F * (2.0 - WGS84_F);
    let mid = ((a.lat + b.lat) / 2.0).to_radians();
    let s2 = mid.sin().powi(2);
    let w = (1.0 - e2 * s2).sqrt();
    let m = WGS84_A * (1.0 - e2) / (w * w * w);
    let n = WGS84_A / w;
    let north = (b.lat - a.lat).to_radians() * m;
    let east = wrap_lon(b.lon - a.lon).to_radians() * n * mid.cos();
    let d = north.hypot(east);
    if d > SHORT_MAX_M || a.lat.abs().max(b.lat.abs()) > SHORT_MAX_LAT {
        return leg(a, b);
    }
    (d, east.atan2(north).to_degrees().rem_euclid(360.0))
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

/// The frame's own measure: the great-circle arc on the mean sphere, metres. Only the frame uses it, so that B sits
/// exactly at (length, 0); everything that flies is measured on the ellipsoid.
fn sphere_arc_m(a: LatLon, b: LatLon) -> f64 {
    let (p1, p2) = (a.lat.to_radians(), b.lat.to_radians());
    let dp = p2 - p1;
    let dl = (b.lon - a.lon).to_radians();
    let h = (dp / 2.0).sin().powi(2) + p1.cos() * p2.cos() * (dl / 2.0).sin().powi(2);
    2.0 * EARTH_R * h.sqrt().min(1.0).asin()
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

    /// Distance in the frame, metres: the ground distance to within the sheet's scale and the sphere's.
    pub fn dist(self, o: Sd) -> f64 {
        (self.s - o.s).hypot(self.d - o.d)
    }
}

/// The frame of the direct line from A to B.
#[derive(Debug, Clone)]
pub struct Frame {
    pub a: LatLon,
    pub b: LatLon,
    /// A to B along the frame's great circle, metres on the mean sphere: B is at (length, 0). Not the leg's length on
    /// the ellipsoid, which `distance_m` gives.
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
        let length = sphere_arc_m(a, b);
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
        // Cross-track distance is the ground distance to the line, to within the ellipsoid's difference from the
        // frame's sphere (here, 0.2%).
        let off = f.to_latlon(Sd::new(100_000.0, 30_000.0));
        let foot = f.to_latlon(Sd::new(100_000.0, 0.0));
        assert!((distance_m(off, foot) - 30_000.0).abs() < 0.003 * 30_000.0, "{}", distance_m(off, foot));
    }

    #[test]
    fn a_point_frame_points_north() {
        let a = LatLon::new(45.0, 7.0);
        let f = Frame::new(a, a);
        let north = f.to_sd(destination(a, 0.0, 5000.0));
        assert!((north.s - 5000.0).abs() < 15.0 && north.d.abs() < 1.0, "{north:?}");
        let v = f.velocity_sd(a, 90.0, 10.0);
        assert!((v.d - 10.0).abs() < 0.05 && v.s.abs() < 0.01, "{v:?}");
    }

    /// GeographicLib's published solutions, from its documentation and its test set (`GeodTest`).
    #[test]
    fn karneys_published_solutions() {
        // JFK to Singapore Changi, the inverse problem in GeographicLib's documentation: "The distance is
        // 15347512.941 m", leaving on 3.3058°.
        let (s, azi) = leg(LatLon::new(40.64, -73.78), LatLon::new(1.36, 103.99));
        assert!((s - 15_347_512.941).abs() < 1e-3, "{s}");
        assert!((azi - 3.3058).abs() < 1e-4, "{azi}");
        // The direct problem, checked by going back: a destination's inverse is the distance and the course it was
        // made with.
        let a = LatLon::new(40.0, 10.0);
        let b = destination(a, 30.0, 10_000_000.0);
        let (s, azi) = leg(a, b);
        assert!((s - 10_000_000.0).abs() < 1e-3 && (azi - 30.0).abs() < 1e-9, "{s} {azi}");
        // The equator's quarter: a quarter of WGS-84's equatorial circumference.
        let q = distance_m(LatLon::new(0.0, 0.0), LatLon::new(0.0, 90.0));
        assert!((q - std::f64::consts::FRAC_PI_2 * WGS84_A).abs() < 1e-3, "{q}");
        // Pole to pole along a meridian: twice the meridian's quadrant, 10,001,965.729 m.
        let m = distance_m(LatLon::new(-90.0, 0.0), LatLon::new(90.0, 0.0));
        assert!((m - 2.0 * 10_001_965.729).abs() < 1e-2, "{m}");
        // Across the antimeridian is as short as it looks.
        let x = distance_m(LatLon::new(0.0, 179.9), LatLon::new(0.0, -179.9));
        assert!((x - 0.2f64.to_radians() * WGS84_A).abs() < 1e-3, "{x}");
        assert!((destination(LatLon::new(0.0, 179.9), 90.0, x).lon + 179.9).abs() < 1e-9);
    }

    #[test]
    fn a_short_leg_is_karneys_to_the_millimetre() {
        // Every course, latitudes from the equator to 80°, legs up to 2.5 km (the mesh's knight's move at 1 km is
        // 2.24 km): its length within 1 mm of the geodesic's, its course within 0.5 microradian of the geodesic's
        // course halfway along (measured: 0.48 mm and 0.43 µrad at worst, both at 79°). Up to its 5 km limit (the
        // knight's move at 2 km is 4.47 km): within 4 mm and 2 µrad.
        let mut worst = (0.0f64, 0.0f64);
        let mut longer = (0.0f64, 0.0f64);
        for lat in [0.0, 15.0, 31.5, 45.0, 60.0, 70.0, 79.0] {
            for course in (0..360).step_by(15) {
                for d in [50.0, 500.0, 1000.0, 2236.0, 2500.0, 4472.0, 4990.0] {
                    let a = LatLon::new(lat, -7.9);
                    let b = destination(a, course as f64, d);
                    let (s, c) = short_leg(a, b);
                    let ks = distance_m(a, b);
                    let half = destination(a, bearing_deg(a, b), ks / 2.0);
                    let kc = bearing_deg(half, b);
                    let dc = ((c - kc + 540.0).rem_euclid(360.0) - 180.0).abs();
                    let w = if d <= 2500.0 { &mut worst } else { &mut longer };
                    *w = (w.0.max((s - ks).abs()), w.1.max(dc.to_radians()));
                }
            }
        }
        assert!(worst.0 < 1e-3 && worst.1 < 0.5e-6, "to 2.5 km: distance {} m, course {} rad", worst.0, worst.1);
        assert!(longer.0 < 4e-3 && longer.1 < 2e-6, "to 5 km: distance {} m, course {} rad", longer.0, longer.1);
        // Past 5 km, or near a pole, it is Karney's.
        let a = LatLon::new(31.0, -8.0);
        let far = destination(a, 40.0, 50_000.0);
        assert_eq!(short_leg(a, far), leg(a, far));
        let polar = LatLon::new(85.0, 0.0);
        let near = destination(polar, 90.0, 1000.0);
        assert_eq!(short_leg(polar, near), leg(polar, near));
    }

    #[test]
    fn a_path_is_destinations_points() {
        for (lat, course) in [(31.5, 0.0), (31.5, 137.0), (-60.0, 271.0), (89.0, 45.0), (0.0, 90.0)] {
            let a = LatLon::new(lat, 179.5);
            let p = GeodesicPath::new(a, course);
            for d in [0.0, 90.0, 12_345.0, 200_000.0, 3_000_000.0] {
                let (x, y) = (p.at(d), destination(a, course, d));
                assert!((x.lat - y.lat).abs() < 1e-11 && (x.lon - y.lon).abs() < 1e-11, "{lat} {course} {d}: {x:?} {y:?}");
            }
        }
    }

    #[test]
    fn the_ellipsoid_differs_from_the_sphere_as_it_should() {
        // A degree of latitude is longer at the pole than at the equator (110,574 m against 111,694 m).
        let eq = distance_m(LatLon::new(0.0, 0.0), LatLon::new(1.0, 0.0));
        let po = distance_m(LatLon::new(89.0, 0.0), LatLon::new(90.0, 0.0));
        assert!((eq - 110_574.0).abs() < 2.0 && (po - 111_694.0).abs() < 2.0, "{eq} {po}");
        // The Atlantic order: 5,719 km on the sphere, a little more on the ellipsoid; the frame keeps the sphere's.
        let (a, b) = (LatLon::new(31.5638, -7.8661), LatLon::new(49.6688, -73.8529));
        let f = Frame::new(a, b);
        let e = distance_m(a, b);
        assert!((f.length - 5_719_000.0).abs() < 1_000.0, "{}", f.length);
        assert!((e - f.length).abs() / f.length < 0.005, "{e} {}", f.length);
        assert!(f.to_latlon(Sd::new(f.length, 0.0)).lat - b.lat < 1e-9);
    }
}
