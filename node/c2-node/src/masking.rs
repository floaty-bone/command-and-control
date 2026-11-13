//! Terrain masking for the operator (ROUTE_PLANNING_PLAN step 3.2): a line-of-sight threat's viewshed on the
//! terrain this node holds, in the threat inspector's Masked line and as the outline of what it sees at the asset's
//! height on the map. The planner masks with `c2_route::mask` itself; this is the same viewshed, with a display's
//! fixed fan of rays, kept until the threat moves more than 500 m or the ground held changes.

use std::sync::{Arc, OnceLock};

use c2_route::geo::LatLon as Ll;
use c2_route::mask::{Cover, Masks, SharedGround, DEFAULT_ANTENNA_M};

use crate::node::Node;
use crate::onboard::{held_ground, Disc};
use crate::pb::{LatLon, Line, Viewshed, ViewshedQuery};

/// The display's fan: a ray every half degree.
pub const RAYS: usize = 720;
/// Cuts along each ray for the outline.
pub const BINS: usize = 250;
/// Threats kept at once; past it the cache starts again.
const KEPT: usize = 32;

fn masks() -> &'static Masks {
    static M: OnceLock<Masks> = OnceLock::new();
    M.get_or_init(|| Masks::with_rays(RAYS))
}

const POINTS: [&str; 8] = ["N", "NE", "E", "SE", "S", "SW", "W", "NW"];

/// The compass point a bearing is nearest, of eight.
pub fn compass(deg: f64) -> &'static str {
    POINTS[((deg.rem_euclid(360.0) + 22.5) / 45.0) as usize % 8]
}

/// Whole metres with a thousands comma: "1,200".
fn grouped(m: f64) -> String {
    let n = m.round() as i64;
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 { format!("-{out}") } else { out }
}

fn km(m: f64) -> String {
    if m < 10_000.0 { format!("{:.1} km", m / 1000.0) } else { format!("{:.0} km", m / 1000.0) }
}

/// The inspector's line for a cover: "Hidden below 400 m AGL behind the ridge, 12 km NE".
pub fn masked_text(c: &Cover) -> String {
    let below = if c.below_agl < 1000.0 { (c.below_agl / 10.0).floor() * 10.0 } else { (c.below_agl / 50.0).floor() * 50.0 };
    format!("Hidden below {} m AGL behind the ridge, {} {}", grouped(below), km(c.crest_m), compass(c.bearing_deg))
}

pub async fn viewshed(node: &Node, q: &ViewshedQuery) -> Result<Viewshed, String> {
    let (at, range, antenna, ceiling) = {
        let st = node.state.lock().await;
        let e = st.store.get(&q.track_id).ok_or("No such track")?;
        let (lat, lon) = crate::capable::position(&e).ok_or("No position")?;
        let tp = e.target_priority.unwrap_or_default();
        if !tp.threat || tp.threat_range_m <= 0.0 {
            return Err("Not a threat with a range".into());
        }
        let antenna = if tp.threat_antenna_m > 0.0 { tp.threat_antenna_m } else { DEFAULT_ANTENNA_M };
        let agl = tp.threat_ceiling_ref() == crate::pb::AltRef::Agl;
        (Ll::new(lat, lon), tp.threat_range_m, antenna, (tp.threat_ceiling_m, agl))
    };
    let (ground, generation) = held_ground(node, Disc { lat: at.lat, lon: at.lon, r_m: range }).await;
    let ground: SharedGround = Arc::new(ground);
    let m = masks();
    let v = m.get(&q.track_id, at, antenna, range, &ground, generation);
    let toward = q.toward.map(|p| Ll::new(p.lat_deg, p.lon_deg));
    let alt = q.alt_m;
    let reply = tokio::task::spawn_blocking(move || {
        let held = v.antenna_msl.is_some();
        let cover = v.cover(toward);
        let masked = match (&cover, held) {
            (_, false) => "Terrain not held".to_string(),
            (Some(c), _) => masked_text(c),
            (None, _) => "No terrain cover".to_string(),
        };
        // Over its ceiling it reaches nothing, seen or not: above the sea at once, above the ground point by point.
        let (top, agl) = ceiling;
        let outlines = if alt > 0.0 && (top <= 0.0 || agl || alt <= top) {
            v.outline(alt, BINS, (top > 0.0 && agl).then_some(top))
                .into_iter()
                .map(|l| Line { points: l.into_iter().map(|p| LatLon { lat_deg: p.lat, lon_deg: p.lon }).collect() })
                .collect()
        } else {
            Vec::new()
        };
        Viewshed {
            masked,
            below_agl_m: cover.map_or(0.0, |c| c.below_agl),
            crest_m: cover.map_or(0.0, |c| c.crest_m),
            bearing_deg: cover.map_or(0.0, |c| c.bearing_deg),
            outlines,
            alt_m: alt,
            terrain_held: held,
            antenna_m: v.antenna_m,
        }
    })
    .await
    .map_err(|e| e.to_string())?;
    if m.len() > KEPT {
        m.keep(&[q.track_id.as_str()]);
    }
    Ok(reply)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_reads_as_the_plan_says() {
        let c = Cover { below_agl: 404.0, crest_m: 12_300.0, bearing_deg: 40.0, from_m: 0.0, to_m: 0.0 };
        assert_eq!(masked_text(&c), "Hidden below 400 m AGL behind the ridge, 12 km NE");
        let c = Cover { below_agl: 1_234.0, crest_m: 8_460.0, bearing_deg: 350.0, from_m: 0.0, to_m: 0.0 };
        assert_eq!(masked_text(&c), "Hidden below 1,200 m AGL behind the ridge, 8.5 km N");
        assert_eq!((compass(0.0), compass(22.4), compass(22.6), compass(181.0), compass(-45.0)), ("N", "N", "NE", "S", "NW"));
    }
}
