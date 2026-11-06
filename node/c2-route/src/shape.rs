//! Outlines in the planner's frame (`geo::Sd`): a zone's polygon or circle, a hazard's area, a threat's ring, a
//! report at a point. What the mesh refines round and what the compiled volumes test against.

use crate::geo::Sd;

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
