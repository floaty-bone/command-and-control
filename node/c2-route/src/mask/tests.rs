use super::*;

const KM: f64 = 1000.0;

fn origin() -> LatLon {
    LatLon::new(31.0, -7.0)
}

/// Flat ground at 0, with a ring of ridge `width` m wide and `height` high, `r` from the origin; nothing held past
/// `held` (if set).
struct Ring {
    r: f64,
    width: f64,
    height: f64,
    held: Option<f64>,
}

impl Ground for Ring {
    fn ground_msl(&self, p: LatLon) -> Option<f64> {
        let x = distance_m(origin(), p);
        if self.held.is_some_and(|h| x > h) {
            return None;
        }
        Some(if (x - self.r).abs() <= self.width / 2.0 { self.height } else { 0.0 })
    }
}

fn ridge() -> SharedGround {
    Arc::new(Ring { r: 20.0 * KM, width: 200.0, height: 500.0, held: None })
}

fn sea() -> SharedGround {
    Arc::new(Ring { r: 0.0, width: 0.0, height: 0.0, held: None })
}

/// The mask behind the ridge by the geometry: the line from the antenna over its nearest edge, on the 4/3 sphere.
fn behind(x: f64, crest: f64) -> f64 {
    let slope = (500.0 - drop_m(crest) - 10.0) / crest;
    10.0 + slope * x + drop_m(x)
}

#[test]
fn the_shadow_behind_a_ridge_matches_the_geometry() {
    let v = Viewshed::new(origin(), 10.0, 40.0 * KM, ridge(), None, 0);
    let at = |x: f64, az: f64| destination(origin(), az, x);
    for az in [0.0, 47.0, 200.0] {
        let m = v.mask_msl(at(30.0 * KM, az)).unwrap();
        // The steepest sample is the ridge's nearest, between 19.90 and 19.99 km.
        let (lo, hi) = (behind(30.0 * KM, 19.99 * KM), behind(30.0 * KM, 19.90 * KM));
        assert!(m >= lo - 1.0 && m <= hi + 1.0, "{az}: {m} not in {lo}–{hi}");
        assert!(v.hidden(at(30.0 * KM, az), 600.0));
        assert!(!v.hidden(at(30.0 * KM, az), 800.0));
        // In front of it, seen down to the ground.
        assert!(!v.hidden(at(10.0 * KM, az), 1.0));
        // On the ridge, seen.
        assert!(!v.hidden(at(20.0 * KM, az), 501.0));
    }
    assert!(v.mask_msl(at(41.0 * KM, 0.0)).is_none(), "past its reach");
}

#[test]
fn the_radar_horizon_at_50_km_matches_the_formula() {
    let v = Viewshed::new(origin(), 10.0, 60.0 * KM, sea(), None, 0);
    let expected = horizon_height(10.0, 50.0 * KM);
    // (50 km − √(2 · 4/3 · R · 10 m))² / (2 · 4/3 · R): about 80 m.
    assert!((expected - 80.4).abs() < 0.5, "{expected}");
    let m = v.mask_msl(destination(origin(), 90.0, 50.0 * KM)).unwrap();
    assert!((m - expected).abs() < 1.0, "{m} against {expected}");
    // Inside the horizon, seen to the sea.
    assert!(!v.hidden(destination(origin(), 90.0, 12.0 * KM), 0.5));
    assert_eq!(horizon_height(10.0, 5.0 * KM), 0.0);
}

#[test]
fn rays_are_worked_out_only_when_asked() {
    let v = Viewshed::new(origin(), 10.0, 40.0 * KM, ridge(), None, 0);
    assert!(v.rays >= 1000, "{}", v.rays);
    assert_eq!(v.built(), 0);
    v.hidden(destination(origin(), 123.0, 30.0 * KM), 100.0);
    assert!(v.built() <= 2, "{}", v.built());
}

#[test]
fn a_kept_viewshed_is_used_until_the_threat_moves_500_m() {
    let masks = Masks::default();
    let g = ridge();
    let first = masks.get("t-1", origin(), 10.0, 30.0 * KM, &g, 0);
    let near = destination(origin(), 45.0, 400.0);
    assert!(Arc::ptr_eq(&first, &masks.get("t-1", near, 10.0, 30.0 * KM, &g, 0)), "400 m: kept");
    assert!(Arc::ptr_eq(&first, &masks.get("t-1", origin(), 10.0, 20.0 * KM, &g, 0)), "a shorter reach: kept");
    let far = destination(origin(), 45.0, 600.0);
    let moved = masks.get("t-1", far, 10.0, 30.0 * KM, &g, 0);
    assert!(!Arc::ptr_eq(&first, &moved), "600 m: new");
    assert_eq!(moved.at, far);
    assert!(!Arc::ptr_eq(&moved, &masks.get("t-1", far, 25.0, 30.0 * KM, &g, 0)), "another antenna: new");
    let a = masks.get("t-1", far, 25.0, 30.0 * KM, &g, 0);
    assert!(!Arc::ptr_eq(&a, &masks.get("t-1", far, 25.0, 50.0 * KM, &g, 0)), "a longer reach: new");
    let b = masks.get("t-1", far, 25.0, 50.0 * KM, &g, 0);
    assert!(!Arc::ptr_eq(&b, &masks.get("t-1", far, 25.0, 50.0 * KM, &g, 1)), "new ground: new");
    masks.keep(&[]);
    assert!(!Arc::ptr_eq(&b, &masks.get("t-1", far, 25.0, 50.0 * KM, &g, 1)), "forgotten");
}

#[test]
fn ground_not_held_never_hides() {
    // Nothing held at the antenna: nothing is hidden.
    let none: SharedGround = Arc::new(Ring { r: 20.0 * KM, width: 200.0, height: 500.0, held: Some(-1.0) });
    let v = Viewshed::new(origin(), 10.0, 40.0 * KM, none, None, 0);
    assert!(v.mask_msl(destination(origin(), 0.0, 30.0 * KM)).is_none());
    assert!(v.cover(None).is_none() && v.outline(100.0, 50, None).is_empty());
    // Held only to 15 km: the ridge isn't known, so behind it is seen.
    let short: SharedGround = Arc::new(Ring { r: 20.0 * KM, width: 200.0, height: 500.0, held: Some(15.0 * KM) });
    let v = Viewshed::new(origin(), 10.0, 40.0 * KM, short, None, 0);
    assert!(!v.hidden(destination(origin(), 0.0, 30.0 * KM), 100.0));
}

#[test]
fn the_cover_names_the_crest_and_how_low_to_fly() {
    let v = Viewshed::new(origin(), 10.0, 40.0 * KM, ridge(), Some(72), 0);
    let toward = destination(origin(), 45.0, 35.0 * KM);
    let c = v.cover(Some(toward)).unwrap();
    assert!((c.crest_m - 20.0 * KM).abs() < 150.0, "{c:?}");
    assert!((c.bearing_deg - 45.0).abs() < 0.01);
    assert!(c.from_m > 20.0 * KM && c.from_m < 20.3 * KM, "{c:?}");
    assert!((c.to_m - 40.0 * KM).abs() < 100.0, "{c:?}");
    // The median depth over 20–40 km is the shade at about 30 km.
    let mid = behind(30.0 * KM, 19.95 * KM);
    assert!((c.below_agl - mid).abs() < 15.0, "{} against {mid}", c.below_agl);
    // On flat ground within the horizon there's no cover.
    let flat = Viewshed::new(origin(), 10.0, 10.0 * KM, sea(), Some(36), 0);
    assert!(flat.cover(None).is_none());
    // Anywhere round it, the ridge again.
    let any = v.cover(None).unwrap();
    assert!((any.crest_m - 20.0 * KM).abs() < 150.0);
}

#[test]
fn the_outline_at_a_height_lies_where_the_shade_reaches_it() {
    let v = Viewshed::new(origin(), 10.0, 40.0 * KM, ridge(), Some(72), 0);
    // At 700 m the shade begins where the line over the ridge passes 700 m.
    let mut x = 20.0 * KM;
    while behind(x, 19.95 * KM) < 700.0 {
        x += 10.0;
    }
    let lines = v.outline(700.0, 200, None);
    assert_eq!(lines.len(), 1, "one ring round it");
    let ring = &lines[0];
    assert_eq!(ring.first(), ring.last(), "closed");
    for p in ring {
        let d = distance_m(origin(), *p);
        assert!((d - x).abs() < 450.0, "{d} against {x}");
    }
    // Below the ridge's top, the ridge itself is ground it can't be seen in, so the line runs at its near edge.
    for p in &v.outline(300.0, 200, None)[0] {
        assert!((distance_m(origin(), *p) - 19.9 * KM).abs() < 450.0);
    }
    // High over everything, nothing to draw.
    assert!(v.outline(5000.0, 200, None).is_empty());
    // A ceiling 400 m above the ground: on flat ground at 0, 450 m is over it everywhere.
    assert!(v.outline(450.0, 200, Some(400.0)).is_empty(), "over its ceiling everywhere: nothing to draw");
    // At 350 m under a 400 m ceiling the ridge still bounds what it sees.
    for p in &v.outline(350.0, 200, Some(400.0))[0] {
        assert!((distance_m(origin(), *p) - 19.9 * KM).abs() < 450.0);
    }
}
