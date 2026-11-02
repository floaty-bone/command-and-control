//! How sure a position is (SENSOR_PICTURE_PLAN step 1). The publisher measures the ellipse; every reader grows
//! it the same way for the time since it was published: by how far the thing could have gone at its speed.

use crate::pb::{Entity, ErrorEllipse};

/// Past this the position is as good as unknown, and the ellipse stops growing (`data/uncertainty.ts`).
pub const MAX_M: f64 = 2000.0;

/// The entity's error ellipse at `now_ms`: as published, widened by its speed for the time since. None when its
/// publisher sent none.
pub fn at(e: &Entity, now_ms: i64) -> Option<ErrorEllipse> {
    let mut ellipse = e
        .location_uncertainty
        .as_ref()?
        .position_error_ellipse
        .filter(|x| x.semi_major_m > 0.0)?;
    let published = e
        .provenance
        .as_ref()
        .and_then(|p| p.source_update_time.as_ref())
        .map_or(now_ms, |t| t.physical_ms as i64);
    let speed = e.location.as_ref().map_or(0.0, |l| l.speed_mps.max(0.0));
    let grown = speed * ((now_ms - published).max(0) as f64 / 1000.0);
    ellipse.semi_major_m = (ellipse.semi_major_m + grown).min(MAX_M);
    ellipse.semi_minor_m = (ellipse.semi_minor_m + grown).min(MAX_M);
    Some(ellipse)
}

/// "±40 m", "±1.2 km": the long semi-axis, as an operator reads it.
pub fn plus_minus(e: &ErrorEllipse) -> String {
    let m = e.semi_major_m;
    if m >= 1000.0 {
        format!("±{:.1} km", m / 1000.0)
    } else if m < 100.0 {
        format!("±{} m", ((m / 5.0).round() * 5.0).max(5.0))
    } else {
        format!("±{} m", (m / 10.0).round() * 10.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::{Hlc, Location, LocationUncertainty, Provenance};

    fn track(speed_mps: f64, published_ms: u64) -> Entity {
        Entity {
            location: Some(Location {
                speed_mps,
                ..Default::default()
            }),
            location_uncertainty: Some(LocationUncertainty {
                position_error_ellipse: Some(ErrorEllipse {
                    probability: 0.95,
                    semi_major_m: 40.0,
                    semi_minor_m: 12.0,
                    orientation_deg: 65.0,
                }),
            }),
            provenance: Some(Provenance {
                source_update_time: Some(Hlc {
                    physical_ms: published_ms,
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn it_grows_by_how_far_the_thing_could_have_gone_since_it_was_published() {
        let e = track(10.0, 1_000);
        let now = at(&e, 1_000).unwrap();
        assert_eq!((now.semi_major_m, now.semi_minor_m), (40.0, 12.0));
        let later = at(&e, 6_000).unwrap();
        assert_eq!((later.semi_major_m, later.semi_minor_m), (90.0, 62.0));
        assert_eq!(later.orientation_deg, 65.0);
        assert_eq!(at(&e, 1_000_000).unwrap().semi_major_m, MAX_M);
    }

    #[test]
    fn none_without_one_and_read_as_an_operator_would() {
        assert!(at(&Entity::default(), 0).is_none());
        let e = |m| ErrorEllipse {
            semi_major_m: m,
            ..Default::default()
        };
        assert_eq!(plus_minus(&e(38.0)), "±40 m");
        assert_eq!(plus_minus(&e(2.0)), "±5 m");
        assert_eq!(plus_minus(&e(234.0)), "±230 m");
        assert_eq!(plus_minus(&e(1234.0)), "±1.2 km");
    }
}
