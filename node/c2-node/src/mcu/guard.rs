//! The route and its guard data, uploaded to the flight controller (ROUTE_PLANNING_PLAN step 7.1): compact legs (end
//! point, altitude, airspeed, minimum safe altitude), the lost-link route's, the fences in force along them (floor,
//! ceiling, window) and the three best landing sites with the fuel to each at the current mass and a fuel-per-km
//! slope. A few hundred bytes to a couple of kilobytes; no terrain grid goes down, each leg carries its minimum safe
//! altitude instead. Step 7.2's monitors guard what is held, and fly the lost-link route when the companion is silent.
//!
//! The node builds the upload from what it holds once a second, and sends it whenever it differs from the last one
//! sent, or the flight controller says it holds another (a restart, a refused upload).

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::wire::{
    self, guard, FenceKind, GuardBegin, GuardFence, GuardLeg, GuardSite, GuardVertices, LegRoute, LostKind,
    Message, SiteKind, Vec3,
};
use super::{Command, Home};
use crate::node::Node;
use crate::pb::{
    geo_shape, AltRef, Divert, Entity, LatLon, ReachQuery, Route, RoutePoint, ZoneKind,
};

/// A leg of the route or the lost-link route, in the flight controller's frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Leg {
    /// Metres from home; up is the altitude to fly.
    pub end: Vec3,
    pub airspeed: f32,
    /// The lowest it may be on the way there, metres above home.
    pub min_safe: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fence {
    pub kind: FenceKind,
    /// `wire::fence` bits.
    pub flags: u8,
    pub floor: f32,
    pub ceiling: f32,
    pub start: u32,
    pub end: u32,
    pub center: [f32; 2],
    pub radius: f32,
    /// East, north; none for a circle.
    pub vertices: Vec<[f32; 2]>,
    /// Its zone's name, for saying what tripped (not on the wire).
    pub name: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Site {
    pub kind: SiteKind,
    pub position: Vec3,
    pub fuel_pct: f32,
    pub distance_m: f32,
    pub pct_per_km: f32,
    /// What the divert table calls it, for saying where it diverts (not on the wire).
    pub name: String,
}

/// One upload, before it is cut into frames: everything but its id and the clock, which the link adds as it sends.
#[derive(Clone, Debug, PartialEq)]
pub struct Upload {
    pub legs: Vec<Leg>,
    pub lost: Vec<Leg>,
    pub lost_kind: LostKind,
    pub fences: Vec<Fence>,
    pub sites: Vec<Site>,
    pub reserve_pct: f32,
}

impl Default for Upload {
    fn default() -> Self {
        Upload {
            legs: Vec::new(),
            lost: Vec::new(),
            lost_kind: LostKind::None,
            fences: Vec::new(),
            sites: Vec::new(),
            reserve_pct: DEFAULT_RESERVE_PCT,
        }
    }
}

/// The reserve at a divert when the order doesn't say (the Range preset's).
const DEFAULT_RESERVE_PCT: f32 = 5.0;
/// A fence this near a leg (beyond its own radius) goes down with the route.
pub const NEAR_M: f64 = 5_000.0;
/// How often the landing sites are worked out again, as the fuel burns and the vehicle moves.
const SITES_EVERY: Duration = Duration::from_secs(60);
/// How long to wait for the flight controller to say it holds an upload before sending it again.
const RESEND: Duration = Duration::from_secs(3);

impl Upload {
    /// The frames of this upload, in the order they go: begin, legs, lost-link legs, fences, vertices, sites, end.
    pub fn frames(&self, id: u32, unix_s: u32, node_ms: u32) -> Vec<Message> {
        let vertices: usize = self.fences.iter().map(|f| f.vertices.len()).sum();
        let mut out = vec![Message::GuardBegin(GuardBegin {
            id,
            unix_s,
            node_ms,
            legs: self.legs.len() as u8,
            lost_legs: self.lost.len() as u8,
            fences: self.fences.len() as u8,
            vertices: vertices as u8,
            sites: self.sites.len() as u8,
            lost_kind: self.lost_kind,
            reserve_pct: self.reserve_pct,
        })];
        for (route, legs) in [(LegRoute::Main, &self.legs), (LegRoute::Lost, &self.lost)] {
            for (i, l) in legs.iter().enumerate() {
                out.push(Message::GuardLeg(GuardLeg {
                    id,
                    route,
                    index: i as u8,
                    end: l.end,
                    airspeed: l.airspeed,
                    min_safe: l.min_safe,
                }));
            }
        }
        let mut first = 0usize;
        let mut points = Vec::new();
        for (i, f) in self.fences.iter().enumerate() {
            out.push(Message::GuardFence(GuardFence {
                id,
                index: i as u8,
                kind: f.kind,
                flags: f.flags,
                first: first as u8,
                vertices: f.vertices.len() as u8,
                floor: f.floor,
                ceiling: f.ceiling,
                start: f.start,
                end: f.end,
                center_e: f.center[0],
                center_n: f.center[1],
                radius: f.radius,
            }));
            first += f.vertices.len();
            points.extend_from_slice(&f.vertices);
        }
        for (k, chunk) in points.chunks(guard::VERTICES_PER_FRAME).enumerate() {
            let mut p = [[0.0; 2]; guard::VERTICES_PER_FRAME];
            p[..chunk.len()].copy_from_slice(chunk);
            out.push(Message::GuardVertices(GuardVertices {
                id,
                first: (k * guard::VERTICES_PER_FRAME) as u8,
                count: chunk.len() as u8,
                points: p,
            }));
        }
        for (i, s) in self.sites.iter().enumerate() {
            out.push(Message::GuardSite(GuardSite {
                id,
                index: i as u8,
                kind: s.kind,
                position: s.position,
                fuel_pct: s.fuel_pct,
                distance_m: s.distance_m,
                pct_per_km: s.pct_per_km,
            }));
        }
        out.push(Message::GuardEnd { id });
        out
    }

    /// What it costs on the wire, every frame's bytes.
    pub fn bytes(&self) -> usize {
        self.frames(1, 0, 0)
            .into_iter()
            .map(|message| wire::encode(&wire::Frame { session: 1, seq: 1, message }).len())
            .sum()
    }
}

/// A landing site from the divert table, with the ground there (metres above sea level) when it is known.
pub struct SiteIn<'a> {
    pub divert: &'a Divert,
    pub ground_msl: Option<f64>,
}

/// The upload for the flown asset: its order's route (none: no legs and no fences), the zones the node holds
/// (`geo_details` entities) and the divert table's passing sites, best first, with `fuel_pct` the share it has now.
pub fn build(
    home: &Home,
    route: Option<&Route>,
    zones: &[Entity],
    sites: &[SiteIn],
    fuel_pct: f64,
    now_ms: i64,
) -> Upload {
    let mut up = Upload::default();
    if let Some(r) = route {
        up.legs = fit(&legs(home, &r.points), guard::MAX_LEGS);
        let stored = |kind: &str| r.stored.iter().find(|s| s.kind == kind && s.points.len() >= 2);
        let (lost_kind, lost) = match (stored("lost_link"), stored("back")) {
            (Some(s), _) => (LostKind::LostLink, Some(s)),
            (None, Some(s)) => (LostKind::Back, Some(s)),
            _ => (LostKind::None, None),
        };
        if let Some(s) = lost {
            up.lost_kind = lost_kind;
            up.lost = fit(&legs(home, &s.points), guard::MAX_LOST_LEGS);
        }
        if let Some(&r) = r.settings_used.get("reserve_at_divert") {
            up.reserve_pct = r as f32;
        }
        if !up.legs.is_empty() {
            up.fences = fences(home, zones, &up.legs, &up.lost, now_ms);
        }
    }
    up.sites = sites
        .iter()
        .filter(|s| s.divert.why.is_empty())
        .take(guard::MAX_SITES)
        .filter_map(|s| site(home, s, fuel_pct))
        .collect();
    up
}

/// Height above home of a height above sea level at a place.
fn above_home(home: &Home, lat: f64, lon: f64, msl: f64) -> f32 {
    (crate::heights::hae(lat, lon, msl) - home.alt) as f32
}

fn legs(home: &Home, points: &[RoutePoint]) -> Vec<Leg> {
    points
        .iter()
        .filter_map(|p| {
            let at = p.at.as_ref()?;
            let mut end = home.to_enu(at.lat_deg, at.lon_deg, 0.0);
            end.u = above_home(home, at.lat_deg, at.lon_deg, at.alt_m);
            Some(Leg {
                end,
                airspeed: p.airspeed_mps as f32,
                min_safe: above_home(home, at.lat_deg, at.lon_deg, p.min_safe_alt_m),
            })
        })
        .collect()
}

/// At most `max` legs: the route thinned (Douglas-Peucker in 3D, the tolerance doubled from 10 m until it fits),
/// each kept leg taking the highest minimum safe altitude of the points it now stands for, so thinning never
/// lowers the floor.
pub fn fit(legs: &[Leg], max: usize) -> Vec<Leg> {
    if legs.len() <= max {
        return legs.to_vec();
    }
    let mut tol = 10.0f32;
    loop {
        let mut keep = vec![false; legs.len()];
        keep[0] = true;
        keep[legs.len() - 1] = true;
        thin(legs, 0, legs.len() - 1, tol, &mut keep);
        if keep.iter().filter(|&&k| k).count() <= max {
            let mut out: Vec<Leg> = Vec::new();
            let mut floor = f32::MIN;
            for (l, k) in legs.iter().zip(&keep) {
                floor = floor.max(l.min_safe);
                if *k {
                    out.push(Leg { min_safe: floor, ..*l });
                    floor = f32::MIN;
                }
            }
            return out;
        }
        tol *= 2.0;
    }
}

fn thin(legs: &[Leg], a: usize, b: usize, tol: f32, keep: &mut [bool]) {
    if b <= a + 1 {
        return;
    }
    let (p, q) = (legs[a].end, legs[b].end);
    let (far, d) = (a + 1..b)
        .map(|i| (i, off_line(legs[i].end, p, q)))
        .fold((a, -1.0), |m, x| if x.1 > m.1 { x } else { m });
    if d > tol {
        keep[far] = true;
        thin(legs, a, far, tol, keep);
        thin(legs, far, b, tol, keep);
    }
}

/// How far `x` is from the segment `p`–`q`, in 3D.
fn off_line(x: Vec3, p: Vec3, q: Vec3) -> f32 {
    let (dx, dy, dz) = (q.e - p.e, q.n - p.n, q.u - p.u);
    let len2 = dx * dx + dy * dy + dz * dz;
    let t = if len2 > 0.0 {
        (((x.e - p.e) * dx + (x.n - p.n) * dy + (x.u - p.u) * dz) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (ex, ey, ez) = (p.e + t * dx - x.e, p.n + t * dy - x.n, p.u + t * dz - x.u);
    (ex * ex + ey * ey + ez * ez).sqrt()
}

/// How far a point (east, north) is from the nearest leg, horizontally.
fn from_route(c: [f64; 2], legs: &[Leg]) -> f64 {
    let pt = |l: &Leg| [f64::from(l.end.e), f64::from(l.end.n)];
    if legs.len() == 1 {
        let p = pt(&legs[0]);
        return (c[0] - p[0]).hypot(c[1] - p[1]);
    }
    legs.windows(2)
        .map(|w| {
            let (p, q) = (pt(&w[0]), pt(&w[1]));
            let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
            let len2 = dx * dx + dy * dy;
            let t = if len2 > 0.0 { (((c[0] - p[0]) * dx + (c[1] - p[1]) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
            (p[0] + t * dx - c[0]).hypot(p[1] + t * dy - c[1])
        })
        .fold(f64::INFINITY, f64::min)
}

/// The keep-ins and keep-outs along the route and the lost-link route, nearest first, one fence per window in force
/// now or later. A limit above ground goes down as no limit (the flight controller holds no terrain): for a keep-out
/// the safe side. A keep-out too big for what is left of the vertices goes down as its convex hull, then as its
/// bounding circle; a keep-in that doesn't fit is left to the node.
fn fences(home: &Home, zones: &[Entity], legs: &[Leg], lost: &[Leg], now_ms: i64) -> Vec<Fence> {
    struct Near {
        d: f64,
        kind: FenceKind,
        flags: u8,
        floor: f32,
        ceiling: f32,
        windows: Vec<(u32, u32)>,
        center: [f32; 2],
        radius: f32,
        vertices: Vec<[f32; 2]>,
        name: String,
    }
    let mut near: Vec<Near> = Vec::new();
    for z in zones {
        let Some(geo) = &z.geo_details else { continue };
        let kind = match geo.zone_kind() {
            ZoneKind::KeepIn => FenceKind::KeepIn,
            ZoneKind::KeepOut => FenceKind::KeepOut,
            _ => continue,
        };
        if crate::zones::expired(geo, now_ms) {
            continue;
        }
        let enu = |p: &LatLon| {
            let v = home.to_enu(p.lat_deg, p.lon_deg, 0.0);
            [v.e, v.n]
        };
        let (vertices, center, radius) = match z.geo_shape.as_ref().and_then(|s| s.shape.as_ref()) {
            Some(geo_shape::Shape::Polygon(p)) if p.points.len() >= 3 => {
                let v: Vec<[f32; 2]> = p.points.iter().map(enu).collect();
                let (c, r) = bounding(&v);
                (v, c, r)
            }
            Some(geo_shape::Shape::Circle(c)) => {
                let Some(at) = &c.center else { continue };
                (Vec::new(), enu(at), c.radius_m as f32)
            }
            _ => continue,
        };
        let c = [f64::from(center[0]), f64::from(center[1])];
        let d = from_route(c, legs).min(if lost.is_empty() { f64::INFINITY } else { from_route(c, lost) })
            - f64::from(radius);
        if d > NEAR_M {
            continue;
        }
        let (lat, lon, _) = home.to_geo(Vec3 { e: center[0], n: center[1], u: 0.0 });
        let (mut flags, mut floor, mut ceiling) = (0u8, 0.0f32, 0.0f32);
        if let Some(v) = &geo.vertical {
            if v.floor_ref() == AltRef::Msl {
                flags |= wire::fence::FLOOR;
                floor = above_home(home, lat, lon, v.floor_m);
            }
            if v.ceiling_ref() == AltRef::Msl {
                flags |= wire::fence::CEILING;
                ceiling = above_home(home, lat, lon, v.ceiling_m);
            }
        }
        let secs = |t: &Option<prost_types::Timestamp>| t.as_ref().map_or(0, |t| t.seconds.clamp(0, i64::from(u32::MAX)) as u32);
        let windows = geo
            .active
            .iter()
            .filter(|w| w.end.as_ref().is_some_and(|e| crate::tasks::ms(e) > now_ms))
            .map(|w| (secs(&w.start), secs(&w.end)))
            .collect();
        let name = z.aliases.as_ref().map(|a| a.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| z.entity_id.clone());
        near.push(Near { d, kind, flags, floor, ceiling, windows, center, radius, vertices, name });
    }
    near.sort_by(|a, b| a.d.total_cmp(&b.d));

    let mut out = Vec::new();
    let mut left = guard::MAX_VERTICES;
    for n in near {
        let windows: Vec<Option<(u32, u32)>> =
            if n.windows.is_empty() { vec![None] } else { n.windows.iter().copied().map(Some).collect() };
        for w in windows {
            if out.len() == guard::MAX_FENCES {
                return out;
            }
            let mut vertices = n.vertices.clone();
            if vertices.len() > left {
                if n.kind == FenceKind::KeepIn {
                    tracing::warn!(vertices = vertices.len(), "a keep-in too big for the flight controller; left to the node");
                    break;
                }
                vertices = hull(&vertices);
                if vertices.len() > left {
                    vertices.clear();
                }
            }
            left -= vertices.len();
            let (start, end) = w.unwrap_or((0, 0));
            out.push(Fence {
                kind: n.kind,
                flags: n.flags | if w.is_some() { wire::fence::WINDOW } else { 0 },
                floor: n.floor,
                ceiling: n.ceiling,
                start,
                end,
                center: n.center,
                radius: n.radius,
                vertices,
                name: n.name.clone(),
            });
        }
    }
    out
}

/// A circle round every vertex: centred on their middle.
fn bounding(v: &[[f32; 2]]) -> ([f32; 2], f32) {
    let n = v.len() as f32;
    let c = [v.iter().map(|p| p[0]).sum::<f32>() / n, v.iter().map(|p| p[1]).sum::<f32>() / n];
    let r = v.iter().map(|p| (p[0] - c[0]).hypot(p[1] - c[1])).fold(0.0, f32::max);
    (c, r)
}

/// The convex hull (Andrew's monotone chain), anticlockwise.
fn hull(v: &[[f32; 2]]) -> Vec<[f32; 2]> {
    let mut p = v.to_vec();
    p.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    p.dedup();
    if p.len() < 3 {
        return p;
    }
    let cross = |o: [f32; 2], a: [f32; 2], b: [f32; 2]| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut h: Vec<[f32; 2]> = Vec::new();
    for pass in 0..2 {
        let start = h.len();
        let it: Box<dyn Iterator<Item = &[f32; 2]>> = if pass == 0 { Box::new(p.iter()) } else { Box::new(p.iter().rev()) };
        for &x in it {
            while h.len() >= start + 2 && cross(h[h.len() - 2], h[h.len() - 1], x) <= 0.0 {
                h.pop();
            }
            h.push(x);
        }
        h.pop();
    }
    h
}

fn site(home: &Home, s: &SiteIn, fuel_pct: f64) -> Option<Site> {
    let at = s.divert.at.as_ref()?;
    let mut position = home.to_enu(at.lat_deg, at.lon_deg, 0.0);
    // On its ground, or at home's height when the node holds no terrain there.
    position.u = s.ground_msl.map_or(0.0, |g| above_home(home, at.lat_deg, at.lon_deg, g));
    let need = (fuel_pct - s.divert.left_percent).max(0.0);
    let km = s.divert.distance_m / 1000.0;
    Some(Site {
        kind: match s.divert.kind.as_str() {
            "home" => SiteKind::Home,
            "marked" => SiteKind::Marked,
            _ => SiteKind::Airfield,
        },
        position,
        fuel_pct: need as f32,
        distance_m: s.divert.distance_m as f32,
        pct_per_km: if km > 0.1 { (need / km) as f32 } else { 0.0 },
        name: if s.divert.name.is_empty() { "a landing site".into() } else { s.divert.name.clone() },
    })
}

/// Keeps the flight controller's guard data up to date for as long as the node runs.
pub fn spawn(node: Arc<Node>) {
    tokio::spawn(async move {
        let mut next_id = {
            let mut nonce = [0u8; 4];
            let _ = getrandom::fill(&mut nonce);
            u32::from_le_bytes(nonce).max(1)
        };
        let mut sent: Option<(u32, Upload, Instant)> = None;
        let mut sites: (Vec<(Divert, Option<f64>)>, Option<Instant>, String) = (Vec::new(), None, String::new());
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            tick.tick().await;
            let now_ms = Node::now_ms();
            // What the asset has: its order's route, the zones, its fuel; and what the flight controller holds.
            let held = {
                let st = node.state.lock().await;
                let Some(mcu) = &st.mcu else { return };
                if !mcu.connected {
                    continue;
                }
                let asset = mcu.asset_id.clone();
                let route = st.tasks.live_for(&asset).and_then(|t| t.route.clone()).filter(|r| !r.points.is_empty());
                let fuel = st.store.get(&asset).and_then(|e| e.power_state.as_ref().map(|p| p.percent_remaining));
                let zones = st.store.matching(|e| e.geo_details.is_some());
                (asset, route, fuel.unwrap_or(100.0), zones, mcu.home, mcu.guard.map(|g| g.held))
            };
            let (asset, route, fuel, zones, home, holds) = held;
            // The landing sites again once a minute, or at once for a new route.
            let key = route.as_ref().map(|r| format!("{:?}", r.planned_at)).unwrap_or_default();
            if sites.1.is_none_or(|t| t.elapsed() >= SITES_EVERY) || sites.2 != key {
                sites = (landing_sites(&node, &asset).await, Some(Instant::now()), key);
            }
            let given: Vec<SiteIn> = sites.0.iter().map(|(d, g)| SiteIn { divert: d, ground_msl: *g }).collect();
            let up = build(&home, route.as_ref(), &zones, &given, fuel, now_ms);
            let stale = match &sent {
                None => true,
                Some((id, last, at)) => *last != up || (holds != Some(*id) && at.elapsed() >= RESEND),
            };
            if !stale {
                continue;
            }
            let id = next_id;
            next_id = next_id.wrapping_add(1).max(1);
            let bytes = up.bytes();
            let said = {
                let mut st = node.state.lock().await;
                let Some(mcu) = st.mcu.as_mut() else { return };
                let said = mcu.send(Command::Guard { id, upload: Box::new(up.clone()) });
                if said.is_ok() {
                    // What its fences and sites are called, for saying what a trip on this upload was about.
                    mcu.remember(id, &up);
                }
                said
            };
            match said {
                Ok(()) => {
                    tracing::info!(
                        asset, id, bytes, legs = up.legs.len(), lost = up.lost.len(), fences = up.fences.len(),
                        sites = up.sites.len(), "guard data to the flight controller"
                    );
                    sent = Some((id, up, Instant::now()));
                }
                Err(why) => tracing::debug!(why, "guard data not sent"),
            }
        }
    });
}

/// The asset's divert table from where it is, with the ground at each of the best three; empty when it can't be
/// worked out (no performance model, no position).
async fn landing_sites(node: &Node, asset: &str) -> Vec<(Divert, Option<f64>)> {
    let q = ReachQuery { asset_id: asset.to_string(), ..Default::default() };
    let Ok(reach) = crate::diverts::reach(node, &q).await else {
        return Vec::new();
    };
    let best: Vec<Divert> = reach.diverts.into_iter().filter(|d| d.why.is_empty()).take(guard::MAX_SITES).collect();
    let at: Vec<LatLon> = best.iter().filter_map(|d| d.at.clone()).collect();
    let ground = crate::onboard::terrain_at(node, &at).await;
    best.into_iter()
        .enumerate()
        .map(|(i, d)| {
            let g = ground.get(i).filter(|g| g.held).map(|g| g.elevation_m);
            (d, g)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::{
        Circle, GeoDetails, GeoShape, Point4, Polygon, StoredRoute, TimeWindow, ZoneVertical,
    };

    const HOME: Home = Home { lat: 31.0536, lon: -7.9018, alt: 1000.0 };

    fn point(lat: f64, lon: f64, alt: f64, msa: f64) -> RoutePoint {
        RoutePoint {
            at: Some(Point4 { lat_deg: lat, lon_deg: lon, alt_m: alt, time_ms: 0 }),
            airspeed_mps: 30.0,
            min_safe_alt_m: msa,
            ..Default::default()
        }
    }

    fn ll(lat: f64, lon: f64) -> LatLon {
        LatLon { lat_deg: lat, lon_deg: lon }
    }

    fn zone(kind: ZoneKind, shape: geo_shape::Shape, vertical: Option<ZoneVertical>, active: Vec<TimeWindow>) -> Entity {
        Entity {
            geo_shape: Some(GeoShape { shape: Some(shape) }),
            geo_details: Some(GeoDetails { zone_kind: kind as i32, vertical, active, ..Default::default() }),
            ..Default::default()
        }
    }

    fn square(lat: f64, lon: f64, d: f64) -> geo_shape::Shape {
        geo_shape::Shape::Polygon(Polygon {
            points: vec![ll(lat - d, lon - d), ll(lat - d, lon + d), ll(lat + d, lon + d), ll(lat + d, lon - d)],
        })
    }

    fn route() -> Route {
        Route {
            points: vec![
                point(31.0536, -7.9018, 1000.0, 950.0),
                point(31.10, -7.9018, 1500.0, 1300.0),
                point(31.15, -7.85, 1500.0, 1400.0),
            ],
            stored: vec![
                StoredRoute { kind: "back".into(), points: vec![point(31.15, -7.85, 1500.0, 1400.0), point(31.0536, -7.9018, 1200.0, 1000.0)], ..Default::default() },
                StoredRoute { kind: "lost_link".into(), points: vec![point(31.15, -7.85, 1500.0, 1400.0), point(31.2, -7.8, 1100.0, 900.0)], ..Default::default() },
            ],
            settings_used: [("reserve_at_divert".to_string(), 8.0)].into_iter().collect(),
            ..Default::default()
        }
    }

    #[test]
    fn the_route_goes_down_as_legs_in_the_home_frame() {
        let up = build(&HOME, Some(&route()), &[], &[], 80.0, 0);
        assert_eq!(up.legs.len(), 3);
        let geoid = crate::heights::hae(31.10, -7.9018, 0.0) as f32;
        let l = up.legs[1];
        assert!((l.end.n - 5156.6).abs() < 2.0, "{l:?}");
        assert!(l.end.e.abs() < 0.5);
        // Heights above home (HAE), from heights above sea level.
        assert!((l.end.u - (500.0 + geoid)).abs() < 0.5, "{l:?}");
        assert!((l.min_safe - (300.0 + geoid)).abs() < 0.5, "{l:?}");
        assert_eq!(l.airspeed, 30.0);
        assert_eq!((up.lost_kind, up.lost.len()), (LostKind::LostLink, 2));
        assert_eq!(up.reserve_pct, 8.0);

        // Without a Lost link (home is the best divert), Back is flown.
        let mut r = route();
        r.stored.retain(|s| s.kind == "back");
        let up = build(&HOME, Some(&r), &[], &[], 80.0, 0);
        assert_eq!((up.lost_kind, up.lost.len()), (LostKind::Back, 2));

        // No order: nothing to guard but the landing sites.
        let up = build(&HOME, None, &[], &[], 80.0, 0);
        assert!(up.legs.is_empty() && up.fences.is_empty() && up.lost_kind == LostKind::None);
    }

    #[test]
    fn a_long_route_is_thinned_without_lowering_its_floor() {
        // 200 points along a gentle curve, one of them with a high floor.
        let legs: Vec<Leg> = (0..200)
            .map(|i| {
                let x = i as f32 * 100.0;
                Leg {
                    end: Vec3 { e: x, n: (x / 3000.0).sin() * 2000.0, u: 300.0 },
                    airspeed: 30.0,
                    min_safe: if i == 77 { 900.0 } else { 100.0 },
                }
            })
            .collect();
        let fitted = fit(&legs, guard::MAX_LEGS);
        assert!(fitted.len() <= guard::MAX_LEGS && fitted.len() >= 3, "{}", fitted.len());
        assert_eq!(fitted[0].end, legs[0].end);
        assert_eq!(fitted.last().unwrap().end, legs[199].end);
        assert_eq!(fitted.iter().filter(|l| l.min_safe == 900.0).count(), 1);
        // Every point dropped stays near the thinned line.
        for l in &legs {
            let d = fitted.windows(2).map(|w| off_line(l.end, w[0].end, w[1].end)).fold(f32::MAX, f32::min);
            assert!(d < 200.0, "{d}");
        }
        assert_eq!(fit(&legs[..10], guard::MAX_LEGS), legs[..10].to_vec());
    }

    #[test]
    fn the_fences_along_it_go_down_with_their_levels_and_windows() {
        let hour = 3_600_000i64;
        let now = 1_794_268_800_000i64;
        let ts = |ms: i64| Some(prost_types::Timestamp { seconds: ms / 1000, nanos: 0 });
        let zones = vec![
            // A keep-out beside the route, 600 to 2,000 m above sea level, in force from an hour from now.
            zone(
                ZoneKind::KeepOut,
                square(31.12, -7.88, 0.01),
                Some(ZoneVertical { floor_m: 600.0, floor_ref: AltRef::Msl as i32, ceiling_m: 2000.0, ceiling_ref: AltRef::Msl as i32 }),
                vec![TimeWindow { start: ts(now + hour), end: ts(now + 2 * hour) }],
            ),
            // Its floor above the ground: down as no floor.
            zone(
                ZoneKind::KeepOut,
                geo_shape::Shape::Circle(Circle { center: Some(ll(31.06, -7.91)), radius_m: 500.0 }),
                Some(ZoneVertical { floor_m: 150.0, floor_ref: AltRef::Agl as i32, ..Default::default() }),
                vec![],
            ),
            // Far away, ended, or not a fence: left out.
            zone(ZoneKind::KeepOut, square(32.5, -7.9, 0.01), None, vec![]),
            zone(ZoneKind::KeepOut, square(31.1, -7.9, 0.01), None, vec![TimeWindow { start: ts(now - 2 * hour), end: ts(now - hour) }]),
            zone(ZoneKind::Watch, square(31.1, -7.9, 0.01), None, vec![]),
        ];
        let up = build(&HOME, Some(&route()), &zones, &[], 80.0, now);
        assert_eq!(up.fences.len(), 2, "{:?}", up.fences);
        // Nearest first: the square straddles a leg.
        let (square, circle) = (&up.fences[0], &up.fences[1]);
        assert!(circle.vertices.is_empty() && circle.radius == 500.0 && circle.flags == 0);
        assert_eq!(square.vertices.len(), 4);
        assert_eq!(square.flags, wire::fence::FLOOR | wire::fence::CEILING | wire::fence::WINDOW);
        let geoid = crate::heights::hae(31.12, -7.9018, 0.0) as f32;
        assert!((square.floor - (-400.0 + geoid)).abs() < 1.0, "{}", square.floor);
        assert!((square.ceiling - (1000.0 + geoid)).abs() < 1.0);
        assert_eq!((square.start, square.end), (1_794_272_400, 1_794_276_000));
        assert!(square.radius > 1000.0 && square.radius < 1700.0);

        // Its frames: a polygon's vertices follow its fence; the MCU's counts add up.
        let frames = up.frames(9, 1, 2);
        let Message::GuardBegin(b) = frames[0] else { panic!() };
        assert_eq!((b.legs, b.lost_legs, b.fences, b.vertices, b.sites), (3, 2, 2, 4, 0));
        assert!(matches!(frames.last(), Some(Message::GuardEnd { id: 9 })));
        assert!(up.bytes() < 600, "{}", up.bytes());
    }

    #[test]
    fn a_keep_out_too_big_for_the_vertices_left_goes_down_as_its_hull_then_its_circle() {
        // A star of 300 points: its hull is the 150 outer ones, still too many; then its bounding circle.
        let star: Vec<LatLon> = (0..300)
            .map(|i| {
                let a = i as f64 * std::f64::consts::TAU / 300.0;
                let r = if i % 2 == 0 { 0.01 } else { 0.005 };
                ll(31.10 + r * a.sin(), -7.90 + r * a.cos())
            })
            .collect();
        let big = zone(ZoneKind::KeepOut, geo_shape::Shape::Polygon(Polygon { points: star.clone() }), None, vec![]);
        let up = build(&HOME, Some(&route()), &[big], &[], 80.0, 0);
        assert_eq!(up.fences.len(), 1);
        assert!(up.fences[0].vertices.is_empty() && up.fences[0].radius > 900.0);
        let half = zone(ZoneKind::KeepOut, geo_shape::Shape::Polygon(Polygon { points: star.into_iter().step_by(2).take(100).chain((0..60).map(|i| ll(31.10, -7.90 + i as f64 * 1e-5))).collect() }), None, vec![]);
        let up = build(&HOME, Some(&route()), &[half], &[], 80.0, 0);
        assert_eq!(up.fences[0].vertices.len(), 100, "the hull drops the points inside");
        assert_eq!(hull(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [0.5, 0.5]]).len(), 4);
        // A keep-in that doesn't fit is left out, never shrunk.
        let keep_in: Vec<LatLon> = (0..200).map(|i| { let a = i as f64 * std::f64::consts::TAU / 200.0; ll(31.10 + 0.2 * a.sin(), -7.90 + 0.2 * a.cos()) }).collect();
        let up = build(&HOME, Some(&route()), &[zone(ZoneKind::KeepIn, geo_shape::Shape::Polygon(Polygon { points: keep_in }), None, vec![])], &[], 80.0, 0);
        assert!(up.fences.is_empty());
    }

    #[test]
    fn the_three_best_passing_sites_go_down_with_their_fuel() {
        let d = |name: &str, kind: &str, km: f64, left: f64, why: &str| Divert {
            name: name.into(),
            kind: kind.into(),
            at: Some(ll(31.0536 + km / 111.0, -7.9018)),
            distance_m: km * 1000.0,
            left_percent: left,
            why: why.into(),
            ..Default::default()
        };
        let table = [
            d("Home", "home", 2.0, 76.0, ""),
            d("GMMX", "medium_airport", 20.0, 60.0, ""),
            d("Strip", "small_airport", 30.0, 0.0, "Reserve 3% · minimum 5%"),
            d("LS-001", "marked", 25.0, 55.0, ""),
            d("GMMZ", "large_airport", 40.0, 40.0, ""),
        ];
        let given: Vec<SiteIn> = table.iter().map(|d| SiteIn { divert: d, ground_msl: Some(1100.0) }).collect();
        let up = build(&HOME, None, &[], &given, 80.0, 0);
        assert_eq!(up.sites.len(), 3);
        assert_eq!(up.sites.iter().map(|s| s.kind).collect::<Vec<_>>(), [SiteKind::Home, SiteKind::Airfield, SiteKind::Marked]);
        let gmmx = up.sites[1].clone();
        assert_eq!((gmmx.fuel_pct, gmmx.distance_m, gmmx.pct_per_km), (20.0, 20_000.0, 1.0));
        let geoid = crate::heights::hae(31.0536, -7.9018, 0.0) as f32;
        assert!((gmmx.position.u - (100.0 + geoid)).abs() < 0.5);
        assert!((gmmx.position.n - 20_021.0).abs() < 25.0, "{:?}", gmmx.position);
    }

    #[test]
    fn every_frame_of_an_upload_round_trips() {
        let up = build(&HOME, Some(&route()), &[zone(ZoneKind::KeepOut, square(31.12, -7.88, 0.01), None, vec![])], &[], 80.0, 0);
        for (seq, message) in up.frames(42, 1_794_268_800, 1234).into_iter().enumerate() {
            let bytes = wire::encode(&wire::Frame { session: 3, seq: seq as u32 + 1, message });
            assert!(bytes.len() <= wire::MAX_FRAME);
            assert_eq!(wire::decode(&bytes[..bytes.len() - 1]).map(|f| f.message), Ok(message));
        }
    }
}
