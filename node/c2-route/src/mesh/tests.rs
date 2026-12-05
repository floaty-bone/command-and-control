use std::collections::VecDeque;

use super::*;
use crate::geo::{destination, LatLon};
use crate::settings::resolve;
use crate::shape::segment_dist;
use crate::tube::Tube;

fn spec(width: f64) -> Spec {
    Spec {
        lateral: 2000.0,
        fine: 250.0,
        fine_radius: 10_000.0,
        open: 2000.0,
        width,
        tube: None,
        max_nodes: MAX_NODES,
    }
}

fn line(km: f64) -> Frame {
    let a = LatLon::new(31.0, -7.0);
    Frame::new(a, destination(a, 60.0, km * 1000.0))
}

/// The spacing a point at `d` from the nearest outline may have at most.
fn allowed(s: &Spec, coarse: f64, d: f64) -> f64 {
    if d <= s.fine_radius {
        s.fine
    } else {
        ((d - s.fine_radius) / 2.0).max(s.fine).min(coarse)
    }
}

fn connected(m: &Mesh) -> bool {
    let mut seen = vec![false; m.len()];
    let mut q = VecDeque::from([m.a]);
    seen[m.a as usize] = true;
    while let Some(n) = q.pop_front() {
        for &o in m.neighbours(n) {
            if !seen[o as usize] {
                seen[o as usize] = true;
                q.push_back(o);
            }
        }
    }
    seen.iter().all(|&s| s)
}

#[test]
fn fine_at_the_ends_coarse_between() {
    let f = line(200.0);
    let s = spec(40_000.0);
    let m = Mesh::build(f.clone(), &s, &[]).unwrap();
    assert_eq!(m.coarse, 2000.0);
    let a = &m.nodes[m.a as usize];
    assert_eq!((a.at, a.spacing), (Sd::new(0.0, 0.0), 250.0));
    let b = &m.nodes[m.b as usize];
    assert!(b.at.dist(Sd::new(f.length, 0.0)) < 1.0 && b.spacing == 250.0);
    let mid = m.nearest(Sd::new(100_000.0, 0.0));
    assert_eq!(m.nodes[mid as usize].spacing, 2000.0);
    for n in &m.nodes {
        // In the corridor, and no coarser than the distance to A or B allows.
        assert!(segment_dist(n.at, Sd::new(0.0, 0.0), Sd::new(f.length, 0.0)) <= 20_000.0 + 1e-6);
        let d = n.at.dist(Sd::new(0.0, 0.0)).min(n.at.dist(Sd::new(f.length, 0.0)));
        assert!(n.spacing <= allowed(&s, m.coarse, d) + 1e-9, "{n:?} at {d}");
        // Its place on the sphere is its place in the frame.
        assert!(f.to_sd(n.ll).dist(n.at) < 0.01);
    }
    assert!(connected(&m));
    // Joined both ways, never to itself.
    for k in 0..m.len() as u32 {
        assert!(m.neighbours(k).len() >= 3, "node {k} has {:?}", m.neighbours(k));
        for &o in m.neighbours(k) {
            assert_ne!(o, k);
            assert!(m.neighbours(o).contains(&k));
        }
    }
    // Two fine discs of radius 10 km and a coarse strip: about 2 × 5,000 + 4,000 points plus the grading.
    assert!((12_000..40_000).contains(&m.len()), "{} nodes", m.len());
}

#[test]
fn refined_round_an_outline_not_inside_it() {
    let f = line(200.0);
    let s = spec(80_000.0);
    // A 25 km circle on the line, halfway.
    let ring = Shape::Circle { c: Sd::new(100_000.0, 0.0), r: 25_000.0 };
    let m = Mesh::build(f, &s, std::slice::from_ref(&ring)).unwrap();
    let on_edge = m.nearest(Sd::new(75_000.0, 0.0));
    assert_eq!(m.nodes[on_edge as usize].spacing, 250.0);
    let centre = m.nearest(Sd::new(100_000.0, 0.0));
    assert_eq!(m.nodes[centre as usize].spacing, 2000.0);
    for n in &m.nodes {
        let d = ring
            .edge_dist(n.at)
            .min(n.at.dist(Sd::new(0.0, 0.0)))
            .min(n.at.dist(Sd::new(m.frame.length, 0.0)));
        assert!(n.spacing <= allowed(&s, m.coarse, d) + 1e-9);
    }
    assert!(connected(&m));
}

#[test]
fn neighbours_turn_every_27_degrees_at_most() {
    let m = Mesh::build(line(100.0), &spec(40_000.0), &[]).unwrap();
    let mid = m.nearest(Sd::new(50_000.0, 0.0));
    let here = m.nodes[mid as usize].at;
    let mut headings: Vec<f64> = m
        .neighbours(mid)
        .iter()
        .map(|&o| {
            let p = m.nodes[o as usize].at;
            (p.d - here.d).atan2(p.s - here.s).to_degrees().rem_euclid(360.0)
        })
        .collect();
    headings.sort_by(f64::total_cmp);
    headings.dedup_by(|a, b| (*a - *b).abs() < 0.01);
    assert_eq!(headings.len(), 16, "{headings:?}");
    let widest = headings
        .windows(2)
        .map(|w| w[1] - w[0])
        .chain([360.0 - headings[15] + headings[0]])
        .fold(0.0, f64::max);
    assert!(widest < 27.0, "{widest}");
}

#[test]
fn off_lattice_b_and_a_hover() {
    // 100.1 km: B falls between lattice points.
    let m = Mesh::build(line(100.1), &spec(20_000.0), &[]).unwrap();
    let b = m.b as usize;
    assert_eq!(b, m.len() - 1);
    assert!(m.neighbours(m.b).len() >= 8);
    assert!(connected(&m));
    // A and B the same: a disc round it.
    let a = LatLon::new(10.0, 10.0);
    let hover = Mesh::build(Frame::new(a, a), &spec(20_000.0), &[]).unwrap();
    assert_eq!(hover.a, hover.b);
    assert!(connected(&hover));
}

#[test]
fn too_fine_is_refused_with_its_settings() {
    let mut s = spec(500_000.0);
    s.fine = 90.0;
    s.fine_radius = 50_000.0;
    s.max_nodes = 100_000;
    let e = Mesh::build(line(500.0), &s, &[]).unwrap_err();
    assert!(e.contains("fine_spacing"), "{e}");
}

#[test]
fn from_the_settings() {
    let e = resolve(0, &[]);
    let s = Spec::from_settings(&e, 30_000.0, 0.0);
    assert_eq!((s.lateral, s.fine, s.fine_radius, s.width), (2000.0, 500.0, 2_000.0, 30_000.0));
    assert_eq!(corridor_width(&e), None);
    assert_eq!(auto_widths(40_000.0), vec![20_000.0, 40_000.0, 80_000.0, 160_000.0, 320_000.0, 500_000.0]);
    assert_eq!(auto_widths(1_000_000.0)[0], 250_000.0);
}

/// Open everywhere but a band across the corridor (sheet s from 300 to 340 km), as rough ground would be.
struct OpenBut;

impl Open for OpenBut {
    fn open(&self, b: Bbox) -> bool {
        b.s1 < 300_000.0 || b.s0 > 340_000.0
    }
}

struct Never;

impl Open for Never {
    fn open(&self, _: Bbox) -> bool {
        false
    }
}

#[test]
fn coarse_in_the_open_fine_where_it_is_not() {
    let f = line(600.0);
    let s = Spec { open: 16_000.0, ..spec(200_000.0) };
    // With nothing open, the same mesh as `build`.
    let plain = Mesh::build(f.clone(), &s, &[]).unwrap();
    let never = Mesh::build_open(f.clone(), &s, &[], Some(&Never)).unwrap();
    assert_eq!(plain.nodes, never.nodes);
    let joins = |m: &Mesh| (0..m.len() as u32).map(|n| m.neighbours(n).to_vec()).collect::<Vec<_>>();
    assert_eq!(joins(&plain), joins(&never));
    let m = Mesh::build_open(f.clone(), &s, &[], Some(&OpenBut)).unwrap();
    assert_eq!(m.coarse, 16_000.0);
    assert!(m.len() * 2 < plain.len(), "{} against {}", m.len(), plain.len());
    // 16 km in the open middle, no coarser than lateral_spacing in the band, fine at the ends, every point joined.
    assert_eq!(m.nodes[m.nearest(Sd::new(150_000.0, 0.0)) as usize].spacing, 16_000.0);
    for n in &m.nodes {
        if (300_000.0..=340_000.0).contains(&n.at.s) {
            assert!(n.spacing <= 2000.0, "{n:?}");
        }
        let d = n.at.dist(Sd::new(0.0, 0.0)).min(n.at.dist(Sd::new(m.frame.length, 0.0)));
        assert!(n.spacing <= allowed(&s, m.coarse, d) + 1e-9, "{n:?}");
    }
    assert!(connected(&m));
}

#[test]
fn auto_spacing_grows_with_the_distance() {
    let at = |km: f64| auto_lateral(km * 1000.0);
    assert_eq!([at(50.0), at(399.0), at(400.0), at(800.0), at(1600.0), at(5700.0)], [2000.0, 2000.0, 4000.0, 8000.0, 16_000.0, 16_000.0]);
    let e = resolve(0, &[]);
    let short = Spec::from_settings(&e, 30_000.0, 90_000.0);
    assert_eq!((short.lateral, short.fine), (2000.0, 500.0));
    let long = Spec::from_settings(&e, 225_000.0, 900_000.0);
    assert_eq!((long.lateral, long.fine), (8000.0, 1000.0));
    // Set, a spacing is as set whatever the distance.
    let mut set = e.clone();
    set.insert("lateral_spacing", crate::settings::Value::Num(2000.0));
    let s = Spec::from_settings(&set, 225_000.0, 900_000.0);
    assert_eq!((s.lateral, s.fine), (2000.0, 500.0));
}

#[test]
fn a_straight_tube_is_the_corridor_and_a_bent_one_follows_its_spine() {
    let f = line(200.0);
    let s = spec(40_000.0);
    let plain = Mesh::build(f.clone(), &s, &[]).unwrap();
    let straight = Spec { tube: Some(Tube::straight(f.length, 40_000.0)), ..s.clone() };
    let same = Mesh::build(f.clone(), &straight, &[]).unwrap();
    assert_eq!(plain.nodes, same.nodes);
    // Bent 60 km to the left at the middle: every point within 20 km of the spine, the middle of the line not held,
    // the spine's corner held, and A and B joined.
    let spine = vec![Sd::new(0.0, 0.0), Sd::new(f.length / 2.0, -60_000.0), Sd::new(f.length, 0.0)];
    let bent = Spec { tube: Some(Tube::along(spine, f.length, 40_000.0, 4_000.0)), ..s };
    let m = Mesh::build(f.clone(), &bent, &[]).unwrap();
    let t = bent.tube.as_ref().unwrap();
    assert!(m.nodes.iter().all(|n| t.holds(n.at, 1e-6)));
    assert!(m.nodes.iter().all(|n| n.at.dist(Sd::new(f.length / 2.0, 0.0)) > 20_000.0));
    assert!(m.nodes.iter().any(|n| n.at.dist(Sd::new(f.length / 2.0, -60_000.0)) < 2_000.0));
    assert!(connected(&m));
    // About as many points as the straight one: a band has the same area whichever way it bends.
    let ratio = m.len() as f64 / plain.len() as f64;
    assert!((0.9..1.25).contains(&ratio), "{} against {}", m.len(), plain.len());
}
