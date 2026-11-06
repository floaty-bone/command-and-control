//! The divert table (ROUTE_PLANNING_PLAN step 3.3), in the style of Garmin's Smart Glide and nearest-airport
//! pages: every landing site in reach, a hard filter first, then the ones that pass ranked by merit.
//!
//! **The filter**, in order, the first a site fails is its reason:
//! 1. **Landing.** A vehicle that needs a runway (`nav.landing = "runway"`) can't use a heliport or a marked site.
//! 2. **Reach.** Through the field (`reach::field`, outward from the asset at its planned altitude), round anything
//!    hard in the way. A site it can't get to says what closes the straight way there (`Behind R-12`), or
//!    `Out of reach`.
//! 3. **Reserve.** What is left there is at least `reserve_at_divert` of its full fuel or charge.
//! 4. **Weather.** The wind there, 10 m over the site, within the vehicle's wind limit, and its gust within the gust
//!    limit, at the time it would arrive.
//! 5. **Hover.** A vehicle that lands by hovering (all but a runway one) can hover there, at the site's height and
//!    the day's temperature, at the mass it arrives with: said as the density altitude it can't hover at.
//!
//! **The merit**, lowest first: minutes to get there, plus half a point for every point of reserve under 30%, plus
//! ten times the wind's (or gust's) share of its limit past a half, less the site's facilities: home 15, a large
//! airport 6, a medium one 4, a small one or a heliport 2, a marked site nothing; a seaplane base adds 5.

use crate::compile::Constraints;
use crate::geo::{bearing_deg, distance_m, LatLon};
use crate::mesh::Mesh;
use crate::perf::{self, air, State};
use crate::reach::{Field, Flyer};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Home,
    /// OurAirports' large (3), medium (2) and small (1) airports.
    Airport(u8),
    Heliport,
    Seaplane,
    /// Marked by an operator.
    Marked,
}

impl Kind {
    pub fn id(self) -> &'static str {
        match self {
            Kind::Home => "home",
            Kind::Airport(3) => "large_airport",
            Kind::Airport(2) => "medium_airport",
            Kind::Airport(_) => "small_airport",
            Kind::Heliport => "heliport",
            Kind::Seaplane => "seaplane_base",
            Kind::Marked => "marked",
        }
    }

    /// From OurAirports' `type`.
    pub fn of_airfield(t: &str) -> Option<Kind> {
        Some(match t {
            "large_airport" => Kind::Airport(3),
            "medium_airport" => Kind::Airport(2),
            "small_airport" => Kind::Airport(1),
            "heliport" => Kind::Heliport,
            "seaplane_base" => Kind::Seaplane,
            _ => return None,
        })
    }

    fn runway(self) -> bool {
        matches!(self, Kind::Home | Kind::Airport(_))
    }

    fn facilities(self) -> f64 {
        match self {
            Kind::Home => 15.0,
            Kind::Airport(3) => 6.0,
            Kind::Airport(2) => 4.0,
            Kind::Airport(_) | Kind::Heliport => 2.0,
            Kind::Seaplane => -5.0,
            Kind::Marked => 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Site {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub at: LatLon,
    /// m MSL, where known.
    pub elevation_m: Option<f64>,
}

/// What the vehicle lands with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Landing {
    pub wind_mps: f64,
    pub gust_mps: f64,
    pub runway_only: bool,
}

impl Landing {
    /// From the model, with the asset's own (or the day's tighter) wind and gust limits.
    pub fn of(m: &perf::Model, wind_mps: f64, gust_mps: f64) -> Landing {
        Landing { wind_mps, gust_mps, runway_only: m.nav.landing == "runway" }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Divert {
    pub site: Site,
    pub distance_m: f64,
    pub bearing_deg: f64,
    /// Through the field; 0 where it can't get there.
    pub time_s: f64,
    pub used: f64,
    /// What is left there, kg or Wh, and as a share of full.
    pub left: f64,
    pub left_share: f64,
    /// The wind and gust there when it arrives, m/s; gust 0 where the forecast gives none.
    pub wind_mps: f64,
    pub gust_mps: f64,
    /// Why it fails the filter; empty when it passes.
    pub why: String,
    pub merit: f64,
}

impl Divert {
    pub fn passes(&self) -> bool {
        self.why.is_empty()
    }
}

/// Everything the table is worked out with.
pub struct Scene<'a> {
    pub mesh: &'a Mesh,
    pub constraints: &'a Constraints,
    pub flyer: &'a Flyer<'a>,
    /// The outward field from the asset (`reach::field` with `Way::Out` from `mesh.a`).
    pub field: &'a Field,
    pub start: State,
    pub t_ms: i64,
    /// Full fuel or charge, kg or Wh: what the reserve is a share of.
    pub full: f64,
    /// `reserve_at_divert`, 0–1.
    pub reserve: f64,
    pub landing: Landing,
}

/// Metres of density altitude: the standard height with this density.
pub fn density_altitude_m(a: &air::Air) -> f64 {
    44_330.8 * (1.0 - a.sigma.max(1e-6).powf(0.234_969))
}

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

/// Every site judged and ranked: those that pass by merit, then the rest nearest first.
pub fn table(sc: &Scene, sites: &[Site]) -> Vec<Divert> {
    let from = sc.mesh.frame.a;
    // Anything that doesn't need a runway lands by hovering.
    let hovers = !sc.landing.runway_only;
    let mut out: Vec<Divert> = sites.iter().map(|s| judge(sc, s, from, hovers)).collect();
    out.sort_by(|a, b| match (a.passes(), b.passes()) {
        (true, true) => a.merit.total_cmp(&b.merit),
        (false, false) => a.distance_m.total_cmp(&b.distance_m),
        (p, _) => if p { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater },
    });
    out
}

fn judge(sc: &Scene, site: &Site, from: LatLon, hovers: bool) -> Divert {
    let mut d = Divert {
        site: site.clone(),
        distance_m: distance_m(from, site.at),
        bearing_deg: bearing_deg(from, site.at),
        time_s: 0.0,
        used: 0.0,
        left: 0.0,
        left_share: 0.0,
        wind_mps: 0.0,
        gust_mps: 0.0,
        why: String::new(),
        merit: f64::INFINITY,
    };
    if sc.landing.runway_only && !site.kind.runway() {
        d.why = "Needs a runway".into();
        return d;
    }
    let (c, f, fl) = (sc.constraints, sc.flyer, sc.field);
    let to = c.frame.to_sd(site.at);
    let near = sc.mesh.nearest(to);
    let ni = near as usize;
    // The last hop, from the mesh's nearest node to the site itself.
    let last = fl.reached(near).then(|| {
        let p = &sc.mesh.nodes[ni];
        let alt = fl.alt[ni];
        let hop = f.hop_at(p.ll, site.at, &fl.state[ni], fl.time_ms[ni], alt).ok()?;
        let t1 = fl.time_ms[ni] + (hop.time_s * 1000.0) as i64;
        c.leg(p.at, alt, fl.time_ms[ni], to, alt, t1).blocked.is_none().then_some((hop, t1))
    });
    let Some(Some((hop, arrive))) = last else {
        let alt = c.floor(to).map_or(f.alt_m, |fl| fl.max(f.alt_m));
        let inside = c.at(to, alt, sc.t_ms).blocked;
        let straight = c.leg(c.frame.to_sd(from), alt, sc.t_ms, to, alt, sc.t_ms).blocked.map(|(b, _)| b);
        // A volume is inside or behind; the ceiling and the terrain floor are said as they are.
        d.why = match (inside, straight) {
            (Some(b), _) if b.vol.is_some() => format!("Inside {}", c.describe(&b)),
            (Some(b), _) => c.describe(&b),
            (None, Some(b)) if b.vol.is_some() => format!("Behind {}", c.describe(&b)),
            _ => "Out of reach".into(),
        };
        return d;
    };
    d.used = fl.used[ni] + hop.used;
    d.time_s = (arrive - sc.t_ms) as f64 / 1000.0;
    d.left = f.model.left(&hop.end);
    d.left_share = if sc.full > 0.0 { d.left / sc.full } else { 0.0 };
    if d.left < 0.0 || !fl.used[ni].is_finite() {
        d.why = "Out of reach".into();
        return d;
    }
    if d.left_share < sc.reserve - 1e-9 {
        d.why = format!("Reserve {:.0}% · minimum {:.0}%", d.left_share * 100.0, sc.reserve * 100.0);
        return d;
    }
    let elev = site.elevation_m.or_else(|| c.at(to, 0.0, arrive).ground).unwrap_or(0.0);
    let there = f.winds.aloft(site.at, elev + 10.0, arrive).unwrap_or_default();
    d.wind_mps = there.wind.speed();
    d.gust_mps = there.gust_mps.unwrap_or(0.0);
    let l = &sc.landing;
    if d.wind_mps > l.wind_mps {
        d.why = format!("Wind {:.0} m/s · limit {:.0}", d.wind_mps, l.wind_mps);
        return d;
    }
    if d.gust_mps > l.gust_mps {
        d.why = format!("Gust {:.0} m/s · limit {:.0}", d.gust_mps, l.gust_mps);
        return d;
    }
    if hovers {
        let a = air::at(elev, there.temp_c);
        if perf::can_hover(f.model, &hop.end, &a).is_err() {
            d.why = format!("Can't hover at {} m density altitude", grouped((density_altitude_m(&a) / 10.0).round() * 10.0));
            return d;
        }
    }
    let short = (30.0 - d.left_share * 100.0).max(0.0);
    let windy = [(d.wind_mps, l.wind_mps), (d.gust_mps, l.gust_mps)]
        .iter()
        .filter(|(_, lim)| *lim > 0.0)
        .map(|(x, lim)| (x / lim - 0.5).max(0.0))
        .fold(0.0, f64::max);
    d.merit = d.time_s / 60.0 + 0.5 * short + 10.0 * windy - site.kind.facilities();
    d
}

#[cfg(test)]
mod tests;
