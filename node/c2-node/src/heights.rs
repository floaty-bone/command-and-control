//! Heights where they cross (GEODESY_PLAN step 2). A `Position` on the wire is above the WGS-84 ellipsoid (HAE);
//! everything that flies (the planner, the route check, the performance model, terrain, weather and hazards) works
//! above mean sea level, as `Point4` and the terrain are. Every read of a position for flight goes through `msl`.

use crate::pb::Position;

/// A position's height above mean sea level, metres (EGM96, `c2_route::geoid`).
pub fn msl(p: &Position) -> f64 {
    c2_route::geoid::msl(p.lat_deg, p.lon_deg, p.alt_hae_m)
}

/// A height above mean sea level at a place, as a position's HAE.
pub fn hae(lat_deg: f64, lon_deg: f64, msl: f64) -> f64 {
    c2_route::geoid::hae(lat_deg, lon_deg, msl)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_position_is_read_at_sea_level_where_the_geoid_is() {
        // ALPHA-1's start in the Atlas: the sea is 51.2 m over the ellipsoid there.
        let p = Position { lat_deg: 31.5638, lon_deg: -7.8661, alt_hae_m: 1051.16 };
        assert!((msl(&p) - 1000.0).abs() < 0.01, "{}", msl(&p));
        assert!((hae(p.lat_deg, p.lon_deg, msl(&p)) - p.alt_hae_m).abs() < 1e-9);
        // Over Québec it is under it: HAE is the lower figure.
        let q = Position { lat_deg: 49.6688, lon_deg: -73.8529, alt_hae_m: 265.28 };
        assert!((msl(&q) - 300.0).abs() < 0.01, "{}", msl(&q));
    }
}
