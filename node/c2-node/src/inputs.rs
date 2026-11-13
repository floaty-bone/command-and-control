//! What the planner is given (ROUTE_PLANNING_PLAN steps 3.3 and 3.4): the zones, the briefing and the threats this
//! node holds, mapped onto `c2_route::compile`'s plain inputs. The ground and the forecast come from `onboard`
//! (`HeldGround`, `HeldWeather`).

use c2_route::compile::{Alt, Hazard, Outline, Threat, Zone, ZoneKind};
use c2_route::geo::LatLon as Ll;

use crate::pb::{geo_shape, AltRef, Entity, GeoShape, ZoneKind as PbZoneKind};
use crate::sources::ms;

fn ll(p: &crate::pb::LatLon) -> Ll {
    Ll::new(p.lat_deg, p.lon_deg)
}

fn outline(g: &GeoShape) -> Option<Outline> {
    match g.shape.as_ref()? {
        geo_shape::Shape::Polygon(p) if p.points.len() >= 3 => Some(Outline::Polygon(p.points.iter().map(ll).collect())),
        geo_shape::Shape::Circle(c) if c.radius_m > 0.0 => Some(Outline::Circle { c: ll(c.center.as_ref()?), r: c.radius_m }),
        _ => None,
    }
}

fn alt(m: f64, r: i32) -> Option<Alt> {
    match AltRef::try_from(r).unwrap_or_default() {
        AltRef::Msl => Some(Alt::msl(m)),
        AltRef::Agl => Some(Alt::agl(m)),
        AltRef::Unspecified => None,
    }
}

/// A zone entity as the planner reads it; None for a loiter area or one without an outline.
pub fn zone(e: &Entity) -> Option<Zone> {
    let g = e.geo_details.as_ref()?;
    let kind = match PbZoneKind::try_from(g.zone_kind).unwrap_or_default() {
        PbZoneKind::KeepIn => ZoneKind::KeepIn,
        PbZoneKind::KeepOut => ZoneKind::KeepOut,
        PbZoneKind::Watch => ZoneKind::Watch,
        _ => return None,
    };
    let v = g.vertical.unwrap_or_default();
    Some(Zone {
        id: e.entity_id.clone(),
        name: e.aliases.as_ref().map(|a| a.name.clone()).unwrap_or_default(),
        kind,
        outline: outline(e.geo_shape.as_ref()?)?,
        floor: alt(v.floor_m, v.floor_ref),
        ceiling: alt(v.ceiling_m, v.ceiling_ref),
        windows: g
            .active
            .iter()
            .map(|w| (w.start.as_ref().map_or(0, ms), w.end.as_ref().map_or(0, ms)))
            .collect(),
        hostile: g.hostile,
    })
}

/// A briefing feature's hazard (a SIGMET, a G-AIRMET, a report, a storm cell).
pub fn hazard(e: &Entity) -> Option<Hazard> {
    let h = e.feature.as_ref()?.hazard.as_ref()?;
    let at = crate::capable::position(e).map_or_else(Ll::default, |(lat, lon)| Ll::new(lat, lon));
    Some(Hazard {
        id: e.entity_id.clone(),
        kind: h.kind.clone(),
        severity: h.severity.clone(),
        product: h.product.clone(),
        base_m: h.base_m,
        top_m: h.top_m,
        valid_from_ms: h.valid_from.as_ref().map_or(0, ms),
        valid_to_ms: h.valid_to.as_ref().map_or(0, ms),
        moving_to_deg: h.moving_to_deg,
        speed_mps: h.speed_mps,
        area: h.area.iter().map(ll).collect(),
        at,
    })
}

/// Slower than this a track is taken as standing still, m/s: a parked vehicle's report jitters.
pub const MOVING_MPS: f64 = 1.0;

/// A track an operator calls a threat and has given a range. Unticking Threat switches it off and keeps the range,
/// so ticking it again brings it back. One that moves (step 3.4) can be anywhere its speed takes it since it was
/// last heard of, so its ring grows from then at that speed; one that stands is where it was, now.
pub fn threat(e: &Entity, now_ms: i64) -> Option<Threat> {
    let tp = e.target_priority.as_ref().filter(|t| t.threat && t.threat_range_m > 0.0)?;
    let (lat, lon) = crate::capable::position(e)?;
    let speed = e.location.as_ref().map_or(0.0, |l| l.speed_mps);
    let moving = speed >= MOVING_MPS;
    let heard = e.provenance.as_ref().and_then(|p| p.source_update_time.as_ref()).map(|t| t.physical_ms as i64);
    Some(Threat {
        id: e.entity_id.clone(),
        name: e.aliases.as_ref().map(|a| a.name.clone()).unwrap_or_default(),
        at: Ll::new(lat, lon),
        range_m: tp.threat_range_m,
        ceiling_m: tp.threat_ceiling_m,
        ceiling_agl: tp.threat_ceiling_ref() == AltRef::Agl,
        line_of_sight: tp.line_of_sight,
        antenna_m: tp.threat_antenna_m,
        speed_mps: if moving { speed } else { 0.0 },
        seen_ms: if moving { heard.filter(|&h| h > 0 && h <= now_ms).unwrap_or(now_ms) } else { now_ms },
        uncertainty_m: crate::uncertainty::at(e, now_ms).map_or(0.0, |x| semi_major_95(&x)),
    })
}

/// An error ellipse's long semi-axis at 95%: a two-dimensional normal's radius goes as √(−2 ln(1 − p)), so one
/// published at another probability is scaled to 95% (unset is taken as 95%).
fn semi_major_95(e: &crate::pb::ErrorEllipse) -> f64 {
    let k = |p: f64| (-2.0 * (1.0 - p).ln()).sqrt();
    let p = if e.probability > 0.0 && e.probability < 1.0 { e.probability } else { 0.95 };
    e.semi_major_m * k(0.95) / k(p)
}

/// Everything of these three kinds among `entities`.
pub fn all(entities: &[Entity], now_ms: i64) -> (Vec<Zone>, Vec<Hazard>, Vec<Threat>) {
    let zones = entities.iter().filter_map(zone).collect();
    let hazards = entities.iter().filter_map(hazard).collect();
    let threats = entities.iter().filter_map(|e| threat(e, now_ms)).collect();
    (zones, hazards, threats)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ellipse_is_read_at_95_percent() {
        use crate::pb::ErrorEllipse;
        let e = |probability: f64| ErrorEllipse { probability, semi_major_m: 100.0, semi_minor_m: 50.0, orientation_deg: 0.0 };
        assert!((semi_major_95(&e(0.95)) - 100.0).abs() < 1e-9);
        assert!((semi_major_95(&e(0.0)) - 100.0).abs() < 1e-9, "unset is 95%");
        // At 50% the radius is √(2 ln 2) σ, at 95% √(2 ln 20) σ.
        assert!((semi_major_95(&e(0.5)) - 207.9).abs() < 0.1, "{}", semi_major_95(&e(0.5)));
    }
    use crate::pb::{Aliases, Circle, GeoDetails, LatLon, Location, Position, TargetPriority, TimeWindow, ZoneVertical};

    #[test]
    fn zones_hazards_and_threats_map_onto_the_planners_inputs() {
        let z = Entity {
            entity_id: "z-1".into(),
            aliases: Some(Aliases { name: "R-12".into(), ..Default::default() }),
            geo_shape: Some(GeoShape {
                shape: Some(geo_shape::Shape::Circle(Circle { center: Some(LatLon { lat_deg: 31.0, lon_deg: -7.0 }), radius_m: 3000.0 })),
            }),
            geo_details: Some(GeoDetails {
                zone_kind: PbZoneKind::KeepOut as i32,
                vertical: Some(ZoneVertical { ceiling_m: 1500.0, ceiling_ref: AltRef::Agl as i32, ..Default::default() }),
                active: vec![TimeWindow { start: Some(crate::sources::timestamp(1_000)), end: None }],
                hostile: true,
            }),
            ..Default::default()
        };
        let zone = zone(&z).unwrap();
        assert_eq!((zone.name.as_str(), zone.kind, zone.hostile), ("R-12", ZoneKind::KeepOut, true));
        assert_eq!((zone.floor, zone.ceiling, zone.windows.clone()), (None, Some(Alt::agl(1500.0)), vec![(1_000, 0)]));
        let mut loiter = z.clone();
        loiter.geo_details.as_mut().unwrap().zone_kind = PbZoneKind::Loiter as i32;
        assert!(super::zone(&loiter).is_none());
        let t = Entity {
            entity_id: "t-1".into(),
            location: Some(Location { position: Some(Position { lat_deg: 31.2, lon_deg: -7.1, alt_hae_m: 0.0 }), ..Default::default() }),
            target_priority: Some(TargetPriority { threat: true, threat_range_m: 8000.0, line_of_sight: true, ..Default::default() }),
            ..Default::default()
        };
        // Threat unticked: switched off, its range kept.
        let mut off = t.clone();
        off.target_priority.as_mut().unwrap().threat = false;
        assert!(threat(&off, 5).is_none(), "unticked is no threat");
        let th = threat(&t, 5).unwrap();
        assert_eq!((th.range_m, th.line_of_sight, th.seen_ms), (8000.0, true, 5));
        assert_eq!(th.speed_mps, 0.0, "standing");
        // Moving at 12 m/s, last heard of at 2: grows from then.
        let mut moving = t.clone();
        moving.location.as_mut().unwrap().speed_mps = 12.0;
        moving.provenance = Some(crate::pb::Provenance {
            source_update_time: Some(crate::pb::Hlc { physical_ms: 2, ..Default::default() }),
            ..Default::default()
        });
        let th = threat(&moving, 5).unwrap();
        assert_eq!((th.speed_mps, th.seen_ms), (12.0, 2));
        assert!(threat(&Entity { target_priority: None, ..t }, 5).is_none());
    }
}
