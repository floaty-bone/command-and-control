//! Outlines in the planner's frame (`geo::Sd`): a zone's polygon or circle, a hazard's area, a threat's ring, a
//! report at a point. What the mesh refines round and what the compiled volumes test against.
//!
//! The frame's sheet is not the ground: along-track metres shrink by the cosine of the cross-track angle, and its
//! metres are the mean sphere's, not WGS-84's (−0.56% north–south at the equator). A volume is measured through its
//! own `Metric` (GEODESY_PLAN step 6): the sheet near its centre mapped to true east and north metres there, so a
//! zone's distance is right to second order across it, however far off the line it lies.

use crate::geo::{Frame, LatLon, Sd, WGS84_A, WGS84_F};

/// The sheet near a point, mapped to true metres on WGS-84: east and north of it, by the derivative of the frame
/// there (central differences over a kilometre, so right to (1 km / R)²).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metric {
    c: Sd,
    /// Row-major: (east, north) = m · (Δs, Δd).
    m: [f64; 4],
}

impl Metric {
    /// The sheet as it is: for tests and shapes with no frame.
    pub const FLAT: Metric = Metric { c: Sd { s: 0.0, d: 0.0 }, m: [1.0, 0.0, 0.0, 1.0] };

    pub fn at(frame: &Frame, c: Sd) -> Metric {
        const H: f64 = 1000.0;
        let o = frame.to_latlon(c);
        let e2 = WGS84_F * (2.0 - WGS84_F);
        let phi = o.lat.to_radians();
        let w = (1.0 - e2 * phi.sin().powi(2)).sqrt();
        let (mr, nr) = (WGS84_A * (1.0 - e2) / (w * w * w), WGS84_A / w);
        let en = |p: LatLon| {
            let dl = (p.lon - o.lon + 540.0).rem_euclid(360.0) - 180.0;
            (dl.to_radians() * nr * phi.cos(), (p.lat - o.lat).to_radians() * mr)
        };
        let diff = |ds: f64, dd: f64| {
            let (a, b) = (en(frame.to_latlon(Sd::new(c.s + ds, c.d + dd))), en(frame.to_latlon(Sd::new(c.s - ds, c.d - dd))));
            ((a.0 - b.0) / (2.0 * H), (a.1 - b.1) / (2.0 * H))
        };
        let (es, ns) = diff(H, 0.0);
        let (ed, nd) = diff(0.0, H);
        Metric { c, m: [es, ed, ns, nd] }
    }

    /// A point of the sheet in true metres east and north of the centre (as an `Sd`, east in `s`).
    pub fn apply(&self, p: Sd) -> Sd {
        let (x, y) = (p.s - self.c.s, p.d - self.c.d);
        Sd::new(self.m[0] * x + self.m[1] * y, self.m[2] * x + self.m[3] * y)
    }

    /// The least a sheet metre is on the ground here: a distance in the sheet is at least the true one divided by it.
    pub fn min_scale(&self) -> f64 {
        let [a, b, c, d] = self.m;
        let t = a * a + b * b + c * c + d * d;
        let det = (a * d - b * c).abs();
        ((t - (t * t - 4.0 * det * det).max(0.0).sqrt()) / 2.0).sqrt()
    }

    /// The shape in true metres round the centre: a circle stays a circle of its radius, a polygon's corners move.
    pub fn shape(&self, s: &Shape) -> Shape {
        match s {
            Shape::Polygon(ring) => Shape::Polygon(ring.iter().map(|&p| self.apply(p)).collect()),
            Shape::Circle { c, r } => Shape::Circle { c: self.apply(*c), r: *r },
            Shape::Point(c) => Shape::Point(self.apply(*c)),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Shape {
    /// A ring, listed open (the last point joins the first).
    Polygon(Vec<Sd>),
    Circle { c: Sd, r: f64 },
    /// No area: a report at a point. Its distance is never negative.
    Point(Sd),
}

/// A box in the frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bbox {
    pub s0: f64,
    pub d0: f64,
    pub s1: f64,
    pub d1: f64,
}

impl Bbox {
    pub fn grow(self, m: f64) -> Bbox {
        Bbox {
            s0: self.s0 - m,
            d0: self.d0 - m,
            s1: self.s1 + m,
            d1: self.d1 + m,
        }
    }

    /// The box swept by moving it `v` metres.
    pub fn swept(self, v: Sd) -> Bbox {
        Bbox {
            s0: self.s0.min(self.s0 + v.s),
            d0: self.d0.min(self.d0 + v.d),
            s1: self.s1.max(self.s1 + v.s),
            d1: self.d1.max(self.d1 + v.d),
        }
    }

    pub fn overlaps(&self, o: &Bbox) -> bool {
        self.s0 <= o.s1 && o.s0 <= self.s1 && self.d0 <= o.d1 && o.d0 <= self.d1
    }

    /// Whether the segment `a`–`b` meets the box (Liang–Barsky).
    pub fn meets_segment(&self, a: Sd, b: Sd) -> bool {
        let (ds, dd) = (b.s - a.s, b.d - a.d);
        let (mut t0, mut t1) = (0.0f64, 1.0f64);
        for (p, q) in [(-ds, a.s - self.s0), (ds, self.s1 - a.s), (-dd, a.d - self.d0), (dd, self.d1 - a.d)] {
            if p == 0.0 {
                if q < 0.0 {
                    return false;
                }
                continue;
            }
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return false;
                }
                t0 = t0.max(r);
            } else {
                if r < t0 {
                    return false;
                }
                t1 = t1.min(r);
            }
        }
        true
    }

    /// Distance from a point to the box; 0 inside.
    pub fn dist(&self, p: Sd) -> f64 {
        let ds = (self.s0 - p.s).max(p.s - self.s1).max(0.0);
        let dd = (self.d0 - p.d).max(p.d - self.d1).max(0.0);
        ds.hypot(dd)
    }
}

/// Distance from `p` to the segment `a`–`b`.
pub fn segment_dist(p: Sd, a: Sd, b: Sd) -> f64 {
    let (vs, vd) = (b.s - a.s, b.d - a.d);
    let len2 = vs * vs + vd * vd;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((p.s - a.s) * vs + (p.d - a.d) * vd) / len2).clamp(0.0, 1.0)
    };
    p.dist(Sd::new(a.s + t * vs, a.d + t * vd))
}

/// Distance between the segments `a`–`b` and `c`–`d`: 0 where they cross or touch.
pub fn segments_dist(a: Sd, b: Sd, c: Sd, d: Sd) -> f64 {
    let cross = |o: Sd, p: Sd, q: Sd| (p.s - o.s) * (q.d - o.d) - (p.d - o.d) * (q.s - o.s);
    let (d1, d2, d3, d4) = (cross(c, d, a), cross(c, d, b), cross(a, b, c), cross(a, b, d));
    if ((d1 > 0.0 && d2 < 0.0) || (d1 < 0.0 && d2 > 0.0)) && ((d3 > 0.0 && d4 < 0.0) || (d3 < 0.0 && d4 > 0.0)) {
        return 0.0;
    }
    segment_dist(a, c, d).min(segment_dist(b, c, d)).min(segment_dist(c, a, b)).min(segment_dist(d, a, b))
}

impl Shape {
    /// Signed distance: negative inside, the distance to the outline outside.
    pub fn signed_dist(&self, p: Sd) -> f64 {
        match self {
            Shape::Circle { c, r } => p.dist(*c) - r,
            Shape::Point(c) => p.dist(*c),
            Shape::Polygon(ring) => {
                let n = ring.len();
                if n == 0 {
                    return f64::INFINITY;
                }
                if n == 1 {
                    return p.dist(ring[0]);
                }
                let mut best = f64::INFINITY;
                let mut inside = false;
                for i in 0..n {
                    let a = ring[i];
                    let b = ring[(i + 1) % n];
                    best = best.min(segment_dist(p, a, b));
                    if (a.d > p.d) != (b.d > p.d) {
                        let s_at = a.s + (p.d - a.d) / (b.d - a.d) * (b.s - a.s);
                        if p.s < s_at {
                            inside = !inside;
                        }
                    }
                }
                if inside && n >= 3 { -best } else { best }
            }
        }
    }

    /// At most the least `signed_dist` of any point of the segment `a`–`b`: what it comes nearest at, or minus
    /// infinity where it starts inside.
    pub fn segment_dist_below(&self, a: Sd, b: Sd) -> f64 {
        match self {
            Shape::Circle { c, r } => segment_dist(*c, a, b) - r,
            Shape::Point(c) => segment_dist(*c, a, b),
            Shape::Polygon(ring) => {
                let n = ring.len();
                if n == 0 {
                    return f64::INFINITY;
                }
                if n == 1 {
                    return segment_dist(ring[0], a, b);
                }
                if self.signed_dist(a) <= 0.0 {
                    return f64::NEG_INFINITY;
                }
                (0..n).map(|i| segments_dist(a, b, ring[i], ring[(i + 1) % n])).fold(f64::INFINITY, f64::min)
            }
        }
    }

    /// Distance to the outline itself, inside or out: where the mesh refines.
    pub fn edge_dist(&self, p: Sd) -> f64 {
        self.signed_dist(p).abs()
    }

    pub fn bbox(&self) -> Bbox {
        match self {
            Shape::Circle { c, r } => Bbox {
                s0: c.s - r,
                d0: c.d - r,
                s1: c.s + r,
                d1: c.d + r,
            },
            Shape::Point(c) => Bbox {
                s0: c.s,
                d0: c.d,
                s1: c.s,
                d1: c.d,
            },
            Shape::Polygon(ring) => ring.iter().fold(
                Bbox {
                    s0: f64::INFINITY,
                    d0: f64::INFINITY,
                    s1: f64::NEG_INFINITY,
                    d1: f64::NEG_INFINITY,
                },
                |b, p| Bbox {
                    s0: b.s0.min(p.s),
                    d0: b.d0.min(p.d),
                    s1: b.s1.max(p.s),
                    d1: b.d1.max(p.d),
                },
            ),
        }
    }

    /// A circle's or a point's centre, a polygon's mean vertex: where a moving outline's velocity is read.
    pub fn centre(&self) -> Sd {
        match self {
            Shape::Circle { c, .. } | Shape::Point(c) => *c,
            Shape::Polygon(ring) => {
                let n = ring.len().max(1) as f64;
                Sd::new(
                    ring.iter().map(|p| p.s).sum::<f64>() / n,
                    ring.iter().map(|p| p.d).sum::<f64>() / n,
                )
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_distances() {
        let sq = Shape::Polygon(vec![Sd::new(0.0, 0.0), Sd::new(10.0, 0.0), Sd::new(10.0, 10.0), Sd::new(0.0, 10.0)]);
        assert_eq!(sq.signed_dist(Sd::new(5.0, 5.0)), -5.0);
        assert_eq!(sq.signed_dist(Sd::new(13.0, 5.0)), 3.0);
        assert_eq!(sq.signed_dist(Sd::new(13.0, 14.0)), 5.0);
        assert_eq!(sq.edge_dist(Sd::new(9.0, 5.0)), 1.0);
        let c = Shape::Circle { c: Sd::new(0.0, 0.0), r: 5.0 };
        assert_eq!(c.signed_dist(Sd::new(3.0, 4.0)), 0.0);
        assert_eq!(c.signed_dist(Sd::new(0.0, 1.0)), -4.0);
        assert_eq!(Shape::Point(Sd::new(1.0, 1.0)).signed_dist(Sd::new(4.0, 5.0)), 5.0);
        let b = sq.bbox();
        assert_eq!((b.s0, b.d0, b.s1, b.d1), (0.0, 0.0, 10.0, 10.0));
        assert_eq!(b.dist(Sd::new(13.0, 14.0)), 5.0);
    }
}
