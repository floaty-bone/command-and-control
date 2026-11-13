//! The corridor as a band round a polyline, the **spine**, in the frame of A–B (TRACK_PLAN step 2). The spine of A
//! and B alone is the straight corridor every plan had before; a bent one follows the track pass's route
//! (`search::track`), so the fine mesh can follow a detour of any size at the straight corridor's cost: what is
//! built over a corridor scales with its area, and a band has the same area whichever way it bends.

use crate::geo::Sd;
use crate::shape::{segment_dist, Bbox};

#[derive(Debug, Clone, PartialEq)]
pub struct Tube {
    /// From A, (0, 0), to B, (length, 0), in the frame.
    pub spine: Vec<Sd>,
    /// Half its width, metres.
    pub half: f64,
    /// How far past its edge what the joins can read is built (terrain, weather, air), metres: a join between two
    /// points inside a bent tube may cut its inner corner. Unused for a straight one, which is built over its box.
    pub margin: f64,
}

impl Tube {
    /// The straight corridor round A–B, `width` metres wide.
    pub fn straight(length: f64, width: f64) -> Tube {
        Tube { spine: vec![Sd::new(0.0, 0.0), Sd::new(length, 0.0)], half: width / 2.0, margin: 0.0 }
    }

    /// Round a spine from A to B (its ends are set to them).
    pub fn along(mut spine: Vec<Sd>, length: f64, width: f64, margin: f64) -> Tube {
        if spine.len() < 2 {
            return Tube { margin, ..Tube::straight(length, width) };
        }
        let n = spine.len();
        spine[0] = Sd::new(0.0, 0.0);
        spine[n - 1] = Sd::new(length, 0.0);
        Tube { spine, half: width / 2.0, margin }
    }

    /// Whether it is the straight corridor round A–B.
    pub fn is_straight(&self) -> bool {
        self.spine.len() == 2 && self.spine[0].d == 0.0 && self.spine[1].d == 0.0
    }

    /// The distance from a point to the spine, metres.
    pub fn dist(&self, p: Sd) -> f64 {
        self.spine.windows(2).map(|w| segment_dist(p, w[0], w[1])).fold(f64::INFINITY, f64::min)
    }

    /// Whether a point is within half the width of the spine, `grow` metres more.
    pub fn holds(&self, p: Sd, grow: f64) -> bool {
        self.dist(p) <= self.half + grow
    }

    /// Whether what a point reads must be built: in the tube, its margin and `grow` more. Always for a straight one.
    pub fn reads(&self, p: Sd, grow: f64) -> bool {
        self.is_straight() || self.holds(p, self.margin + grow)
    }

    /// Its box in the frame: the spine's, grown by half the width.
    pub fn bbox(&self) -> Bbox {
        let mut b = Bbox { s0: f64::INFINITY, d0: f64::INFINITY, s1: f64::NEG_INFINITY, d1: f64::NEG_INFINITY };
        for p in &self.spine {
            b = Bbox { s0: b.s0.min(p.s), d0: b.d0.min(p.d), s1: b.s1.max(p.s), d1: b.d1.max(p.d) };
        }
        b.grow(self.half)
    }

    /// How far the spine strays from the line A–B at most, metres.
    pub fn off_line(&self) -> f64 {
        self.spine.iter().map(|p| p.d.abs()).fold(0.0, f64::max)
    }
}

/// Routes straying further than this from the line A–B are held by a tube along them (`Tube::holding`), metres:
/// nearer, by the straight corridor, as before.
pub const HOLD_STRAIGHT_M: f64 = 250_000.0;

impl Tube {
    /// The corridor a route's check is compiled over: every point of it (in the frame, from A to B) and `half`
    /// metres either side. The straight corridor where it stays within `HOLD_STRAIGHT_M` of the line; else a tube
    /// along the route itself, thinned to within a kilometre, so a detour of a thousand kilometres isn't compiled
    /// over the whole box round it.
    pub fn holding(points: &[Sd], length: f64, half: f64) -> Tube {
        let off = points.iter().map(|p| p.d.abs()).fold(0.0, f64::max);
        if off <= HOLD_STRAIGHT_M {
            return Tube::straight(length, 2.0 * (off + half));
        }
        Tube::along(simplify(points, 1_000.0), length, 2.0 * (half + 1_000.0), half)
    }
}

/// A polyline thinned to within `tolerance` metres of itself (Douglas–Peucker), its ends kept.
pub fn simplify(points: &[Sd], tolerance: f64) -> Vec<Sd> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let mut keep = vec![false; points.len()];
    keep[0] = true;
    keep[points.len() - 1] = true;
    let mut stack = vec![(0usize, points.len() - 1)];
    while let Some((i, j)) = stack.pop() {
        let (mut far, mut at) = (0.0, 0);
        for k in i + 1..j {
            let d = segment_dist(points[k], points[i], points[j]);
            if d > far {
                (far, at) = (d, k);
            }
        }
        if far > tolerance {
            keep[at] = true;
            stack.push((i, at));
            stack.push((at, j));
        }
    }
    points.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_straight_tube_is_the_corridor_round_a_to_b() {
        let t = Tube::straight(100_000.0, 20_000.0);
        assert!(t.is_straight());
        assert_eq!(t.bbox(), Bbox { s0: -10_000.0, d0: -10_000.0, s1: 110_000.0, d1: 10_000.0 });
        assert!(t.holds(Sd::new(50_000.0, 10_000.0), 1e-6) && !t.holds(Sd::new(50_000.0, 10_001.0), 0.0));
        assert!(t.holds(Sd::new(-7_000.0, 7_000.0), 0.0) && !t.holds(Sd::new(-8_000.0, 8_000.0), 0.0));
        assert!(t.reads(Sd::new(-1e9, 1e9), 0.0), "a straight tube reads its whole box");
    }

    #[test]
    fn a_bent_tube_holds_what_is_near_its_spine() {
        let t = Tube::along(vec![Sd::new(5.0, 3.0), Sd::new(50_000.0, 40_000.0), Sd::new(0.0, 0.0)], 100_000.0, 20_000.0, 5_000.0);
        assert_eq!(t.spine[0], Sd::new(0.0, 0.0));
        assert_eq!(t.spine[2], Sd::new(100_000.0, 0.0));
        assert!(!t.is_straight());
        assert!(t.holds(Sd::new(50_000.0, 45_000.0), 0.0) && !t.holds(Sd::new(50_000.0, 0.0), 0.0));
        assert!(t.reads(Sd::new(50_000.0, 54_000.0), 0.0) && !t.reads(Sd::new(50_000.0, 56_000.0), 0.0));
        assert!((t.off_line() - 40_000.0).abs() < 1e-9);
        assert_eq!(t.bbox(), Bbox { s0: -10_000.0, d0: -10_000.0, s1: 110_000.0, d1: 50_000.0 });
    }

    #[test]
    fn a_route_is_held_by_the_straight_corridor_near_the_line_and_a_tube_far_off_it() {
        let near = [Sd::new(0.0, 0.0), Sd::new(500_000.0, 100_000.0), Sd::new(1_000_000.0, 0.0)];
        assert_eq!(Tube::holding(&near, 1_000_000.0, 3_000.0), Tube::straight(1_000_000.0, 206_000.0));
        let far = [Sd::new(0.0, 0.0), Sd::new(500_000.0, -600_000.0), Sd::new(1_000_000.0, 0.0)];
        let t = Tube::holding(&far, 1_000_000.0, 3_000.0);
        assert!(!t.is_straight() && far.iter().all(|p| t.holds(*p, 0.0)));
        assert!(!t.holds(Sd::new(500_000.0, 0.0), 0.0));
    }

    #[test]
    fn simplify_keeps_the_ends_and_the_corners() {
        let pts: Vec<Sd> = (0..=10).map(|i| Sd::new(i as f64 * 10.0, if i == 5 { 30.0 } else { (i % 2) as f64 })).collect();
        let s = simplify(&pts, 2.0);
        assert_eq!(s.first(), pts.first());
        assert_eq!(s.last(), pts.last());
        assert!(s.contains(&Sd::new(50.0, 30.0)));
        assert!(s.len() < pts.len());
    }
}
