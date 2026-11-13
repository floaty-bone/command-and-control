//! Terrain masking (ROUTE_PLANNING_PLAN step 3.2): where a line-of-sight threat (a radar, a located emitter, an
//! optical sensor) can't see, because the ground is in the way.
//!
//! A viewshed is a fan of rays from the threat's antenna, one every `360 / rays` degrees, each sampled every 90 m
//! (the terrain's 3″) out to its reach. Along a ray, heights are taken over a sphere of 4/3 the Earth's radius (the
//! standard refraction a radar's beam bends by), and each sample keeps the steepest slope from the antenna to the
//! ground before it: the line a target must be above to be seen. So one ray answers every height at once, rather
//! than a viewshed per altitude band: `mask` is the lowest height (m MSL) a target there is seen at.
//!
//! - Rays are worked out lazily, the first time a point under them is asked (the Collins patent's lazy check): the
//!   search asks only the states it expands, so most of the fan is never built.
//! - Ground that isn't held never masks: unknown ground could only hide more, so what known crests hide still
//!   holds, and nothing is called hidden for ground we don't have.
//! - A point between rays and samples takes the lowest mask of the four round it, so a point is only hidden when
//!   all of them say so.
//! - `Masks` keeps each threat's viewshed until it moves more than `MOVE_M`, its antenna or reach changes, or the
//!   ground held changes (its `generation`).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use crate::compile::Ground;
use crate::geo::{bearing_deg, destination, distance_m, leg, GeodesicPath, LatLon, EARTH_R};

/// Standard refraction: a radar's horizon is that of an Earth 4/3 as big.
pub const K_FACTOR: f64 = 4.0 / 3.0;
/// A threat's antenna above its ground when nobody has said.
pub const DEFAULT_ANTENNA_M: f64 = 10.0;
/// A threat that has moved this far (or could have, at its speed) is masked from afresh.
pub const MOVE_M: f64 = 500.0;
/// Along a ray, the spacing where the ground isn't held as posts; where it is (GLO-30), the posts' own spacing.
pub const STEP_M: f64 = 90.0;
/// At most this many samples a ray: past it the step grows (at GLO-30's 30 m, past 300 km).
pub const MAX_SAMPLES: usize = 10_000;
/// The fan's rays: as many as keep two steps between neighbours at the reach, within these.
pub const MIN_RAYS: usize = 360;
pub const MAX_RAYS: usize = 4096;
/// Shade shallower than this is no cover, for the inspector's line.
pub const SHADOW_MIN_M: f64 = 50.0;

pub type SharedGround = Arc<dyn Ground + Send + Sync>;

/// How far the Earth curves away below a straight line over `x` metres, with refraction.
pub fn drop_m(x: f64) -> f64 {
    x * x / (2.0 * K_FACTOR * EARTH_R)
}

/// The radar horizon over a smooth sea: the lowest a target `x` metres away is seen at, from `h0` above the sea.
pub fn horizon_height(h0: f64, x: f64) -> f64 {
    let d0 = (2.0 * K_FACTOR * EARTH_R * h0.max(0.0)).sqrt();
    if x <= d0 { 0.0 } else { (x - d0).powi(2) / (2.0 * K_FACTOR * EARTH_R) }
}

/// One ray, sample `k` at `(k + 1) * step` from the antenna.
#[derive(Debug, Clone)]
pub struct Ray {
    /// The lowest height a target is seen at, m MSL; minus infinity where nothing before it masks.
    pub mask: Vec<f32>,
    /// The ground there, m MSL; NaN where not held.
    pub ground: Vec<f32>,
    /// The sample whose ground sets the mask (the crest it is behind); `u32::MAX` where none does.
    pub crest: Vec<u32>,
}

impl Ray {
    /// How deep the shade is above the ground, m; zero where it is seen down to the ground or the ground isn't held.
    pub fn shade(&self, k: usize) -> f64 {
        let (m, g) = (self.mask[k], self.ground[k]);
        if g.is_nan() || !m.is_finite() { 0.0 } else { (m - g).max(0.0) as f64 }
    }
}

/// What the inspector says: the deepest cover in a direction, behind which crest.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cover {
    /// Hidden below this, m above the ground: the shade's median depth.
    pub below_agl: f64,
    /// The crest it is behind: how far from the threat, and which way.
    pub crest_m: f64,
    pub bearing_deg: f64,
    /// Where the shade starts and ends along the ray, m from the threat.
    pub from_m: f64,
    pub to_m: f64,
}

/// A threat's viewshed.
pub struct Viewshed {
    pub at: LatLon,
    /// The antenna, m MSL: its ground plus its height. None where its ground isn't held: then nothing is hidden.
    pub antenna_msl: Option<f64>,
    pub antenna_m: f64,
    pub range_m: f64,
    pub step: f64,
    /// Samples a ray.
    pub n: usize,
    pub rays: usize,
    pub generation: u64,
    ground: SharedGround,
    cells: Vec<OnceLock<Ray>>,
}

impl std::fmt::Debug for Viewshed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Viewshed")
            .field("at", &self.at)
            .field("antenna_msl", &self.antenna_msl)
            .field("range_m", &self.range_m)
            .field("rays", &self.rays)
            .field("built", &self.built())
            .finish()
    }
}

impl Viewshed {
    /// A viewshed from an antenna `antenna_m` over the ground at `at`, out to `range_m`; `rays` to fix the fan's
    /// count (a display's), or None for the planner's, which keeps neighbours no more than two steps apart.
    pub fn new(at: LatLon, antenna_m: f64, range_m: f64, ground: SharedGround, rays: Option<usize>, generation: u64) -> Viewshed {
        let base = ground.post_spacing_m().unwrap_or(STEP_M);
        let range_m = range_m.max(base);
        let step = base.max(range_m / MAX_SAMPLES as f64);
        let n = (range_m / step).ceil() as usize;
        let rays = rays
            .unwrap_or_else(|| (std::f64::consts::TAU * range_m / (2.0 * step)).ceil() as usize)
            .clamp(MIN_RAYS.min(rays.unwrap_or(MIN_RAYS)), MAX_RAYS);
        let antenna_msl = ground.ground_msl(at).map(|g| g + antenna_m);
        Viewshed {
            at,
            antenna_msl,
            antenna_m,
            range_m,
            step,
            n,
            rays,
            generation,
            ground,
            cells: (0..rays).map(|_| OnceLock::new()).collect(),
        }
    }

    /// How many of its rays have been worked out.
    pub fn built(&self) -> usize {
        self.cells.iter().filter(|c| c.get().is_some()).count()
    }

    pub fn az_of(&self, i: usize) -> f64 {
        i as f64 * 360.0 / self.rays as f64
    }

    /// Ray `i`, worked out the first time it is asked.
    pub fn ray(&self, i: usize) -> &Ray {
        self.cells[i % self.rays].get_or_init(|| self.profile(self.az_of(i % self.rays)))
    }

    /// A ray on any bearing, not kept.
    pub fn profile(&self, az: f64) -> Ray {
        let mut r = Ray {
            mask: vec![f32::NEG_INFINITY; self.n],
            ground: vec![f32::NAN; self.n],
            crest: vec![u32::MAX; self.n],
        };
        let Some(h0) = self.antenna_msl else { return r };
        // The steepest slope yet from the antenna to the ground, on the 4/3 sphere.
        let mut best = f64::NEG_INFINITY;
        let mut crest = u32::MAX;
        // The ray is a geodesic, solved once and sampled along (GEODESY_PLAN step 4).
        let path = GeodesicPath::new(self.at, az);
        for k in 0..self.n {
            let x = (k + 1) as f64 * self.step;
            if best.is_finite() {
                r.mask[k] = (h0 + best * x + drop_m(x)) as f32;
                r.crest[k] = crest;
            }
            if let Some(g) = self.ground.ground_msl(path.at(x)) {
                r.ground[k] = g as f32;
                let slope = (g - drop_m(x) - h0) / x;
                if slope > best {
                    best = slope;
                    crest = k as u32;
                }
            }
        }
        r
    }

    /// The lowest height a target at `p` is seen at, m MSL (minus infinity where nothing masks it); None past its
    /// reach, or where its antenna's ground isn't held.
    pub fn mask_msl(&self, p: LatLon) -> Option<f64> {
        self.antenna_msl?;
        // Distance and azimuth from the antenna in one geodesic solution.
        let (x, az) = leg(self.at, p);
        if x > self.range_m {
            return None;
        }
        let fk = x / self.step - 1.0;
        if fk < 0.0 {
            return Some(f64::NEG_INFINITY);
        }
        let fi = az / 360.0 * self.rays as f64;
        let (i0, k0) = (fi.floor() as usize, fk.floor() as usize);
        let mut low = f64::INFINITY;
        for i in [i0, i0 + 1] {
            let ray = self.ray(i);
            for k in [k0, k0 + 1] {
                let m = ray.mask[k.min(self.n - 1)] as f64;
                low = low.min(m);
            }
        }
        Some(low)
    }

    /// Whether a target at `p`, `alt` m MSL, is hidden from it by the ground.
    pub fn hidden(&self, p: LatLon, alt: f64) -> bool {
        self.mask_msl(p).is_some_and(|m| alt < m)
    }

    /// The deepest cover along a ray: its longest run of shade at least `SHADOW_MIN_M` deep, weighed by depth.
    pub fn cover_along(&self, ray: &Ray, az: f64) -> Option<Cover> {
        let mut best: Option<(f64, usize, usize)> = None;
        let mut k = 0;
        while k < self.n {
            if ray.shade(k) < SHADOW_MIN_M {
                k += 1;
                continue;
            }
            let start = k;
            let mut area = 0.0;
            while k < self.n && ray.shade(k) >= SHADOW_MIN_M {
                area += ray.shade(k);
                k += 1;
            }
            if best.is_none_or(|(a, _, _)| area > a) {
                best = Some((area, start, k));
            }
        }
        let (_, a, b) = best?;
        let mut depths: Vec<f64> = (a..b).map(|k| ray.shade(k)).collect();
        depths.sort_by(f64::total_cmp);
        let crest = ray.crest[a];
        Some(Cover {
            below_agl: depths[depths.len() / 2],
            crest_m: if crest == u32::MAX { 0.0 } else { (crest + 1) as f64 * self.step },
            bearing_deg: az,
            from_m: (a + 1) as f64 * self.step,
            to_m: b as f64 * self.step,
        })
    }

    /// The deepest cover toward a point, or anywhere round it.
    pub fn cover(&self, toward: Option<LatLon>) -> Option<Cover> {
        self.antenna_msl?;
        if let Some(p) = toward {
            let az = bearing_deg(self.at, p);
            return self.cover_along(&self.profile(az), az);
        }
        (0..self.rays)
            .filter_map(|i| self.cover_along(self.ray(i), self.az_of(i)))
            .max_by(|a, b| (a.below_agl * (a.to_m - a.from_m)).total_cmp(&(b.below_agl * (b.to_m - b.from_m))))
    }

    /// Where it sees at `alt` m MSL and where it doesn't, as lines between the two; inside the ground, and above
    /// `ceiling_agl` over the ground where it is given, count as not seen. Each ray is cut into `bins` along its reach, read at each bin's middle; the lines are open where
    /// they meet the reach. Marching squares over (ray, bin), the fan's first ray following its last.
    pub fn outline(&self, alt: f64, bins: usize, ceiling_agl: Option<f64>) -> Vec<Vec<LatLon>> {
        if self.antenna_msl.is_none() {
            return Vec::new();
        }
        let bins = bins.clamp(2, self.n);
        let per = self.n as f64 / bins as f64;
        let rows = bins + 1;
        // seen[i * rows + j]: row 0 is the antenna, seen unless over its ceiling; row j the middle of bin j − 1.
        // Over its ceiling above its own ground, the antenna's place isn't reached either.
        let home = self.antenna_msl.map(|h| h - self.antenna_m);
        let at_home = !ceiling_agl.zip(home).is_some_and(|(c, g)| alt > g + c);
        let mut seen = vec![at_home; self.rays * rows];
        let radius = |j: usize| if j == 0 { 0.0 } else { ((j as f64 - 0.5) * per).floor() * self.step + self.step };
        for i in 0..self.rays {
            let ray = self.ray(i);
            for j in 1..rows {
                let k = (((j as f64 - 0.5) * per).floor() as usize).min(self.n - 1);
                let (m, g) = (ray.mask[k], ray.ground[k]);
                let over = ceiling_agl.is_some_and(|c| !g.is_nan() && alt > g as f64 + c);
                seen[i * rows + j] = !(alt < m as f64 || (!g.is_nan() && alt < g as f64) || over);
            }
        }
        let v = |i: usize, j: usize| seen[(i % self.rays) * rows + j];
        // An edge's crossing: (along a row between rays i and i + 1) or (along ray i between rows j and j + 1).
        #[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
        enum E {
            Row(usize, usize),
            Ray(usize, usize),
        }
        let mut segs: Vec<(E, E)> = Vec::new();
        for i in 0..self.rays {
            for j in 0..rows - 1 {
                let (a, b, c, d) = (v(i, j), v(i + 1, j), v(i + 1, j + 1), v(i, j + 1));
                let code = (a as u8) | (b as u8) << 1 | (c as u8) << 2 | (d as u8) << 3;
                let (bottom, right, top, left) = (E::Row(i, j), E::Ray((i + 1) % self.rays, j), E::Row(i, j + 1), E::Ray(i, j));
                let mut push = |x: E, y: E| segs.push((x, y));
                match code {
                    0 | 15 => {}
                    1 | 14 => push(left, bottom),
                    2 | 13 => push(bottom, right),
                    3 | 12 => push(left, right),
                    4 | 11 => push(right, top),
                    6 | 9 => push(bottom, top),
                    7 | 8 => push(left, top),
                    // Saddles: the seen corners kept apart.
                    5 => {
                        push(left, bottom);
                        push(right, top);
                    }
                    _ => {
                        push(bottom, right);
                        push(left, top);
                    }
                }
            }
        }
        // Chain the segments into lines.
        let mut by_edge: HashMap<E, Vec<usize>> = HashMap::new();
        for (n, (x, y)) in segs.iter().enumerate() {
            by_edge.entry(*x).or_default().push(n);
            by_edge.entry(*y).or_default().push(n);
        }
        let point = |e: E| -> LatLon {
            let daz = 360.0 / self.rays as f64;
            match e {
                E::Row(i, j) => destination(self.at, (i as f64 + 0.5) * daz, radius(j)),
                E::Ray(i, j) => destination(self.at, i as f64 * daz, (radius(j) + radius(j + 1)) / 2.0),
            }
        };
        let mut used = vec![false; segs.len()];
        let mut lines = Vec::new();
        for s in 0..segs.len() {
            if used[s] {
                continue;
            }
            used[s] = true;
            let mut chain: std::collections::VecDeque<E> = [segs[s].0, segs[s].1].into();
            for forward in [true, false] {
                loop {
                    let end = if forward { *chain.back().unwrap() } else { *chain.front().unwrap() };
                    let Some(&next) = by_edge.get(&end).and_then(|l| l.iter().find(|&&n| !used[n])) else { break };
                    used[next] = true;
                    let (x, y) = segs[next];
                    let far = if x == end { y } else { x };
                    if forward { chain.push_back(far) } else { chain.push_front(far) }
                }
            }
            lines.push(simplify(&chain.into_iter().map(point).collect::<Vec<_>>(), per * self.step / 2.0));
        }
        lines
    }
}

/// Douglas–Peucker, `tol` metres, on a local flat projection.
fn simplify(line: &[LatLon], tol: f64) -> Vec<LatLon> {
    if line.len() < 3 {
        return line.to_vec();
    }
    let o = line[0];
    let k = o.lat.to_radians().cos();
    let xy: Vec<(f64, f64)> = line
        .iter()
        .map(|p| ((p.lon - o.lon) * k * 111_195.0, (p.lat - o.lat) * 111_195.0))
        .collect();
    let mut keep = vec![false; line.len()];
    keep[0] = true;
    keep[line.len() - 1] = true;
    let mut stack = vec![(0, line.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let (ax, ay) = xy[a];
        let (bx, by) = xy[b];
        let (dx, dy) = (bx - ax, by - ay);
        let len = dx.hypot(dy);
        let mut far = (0.0, a);
        for m in a + 1..b {
            let (px, py) = xy[m];
            let d = if len < 1e-9 { (px - ax).hypot(py - ay) } else { ((px - ax) * dy - (py - ay) * dx).abs() / len };
            if d > far.0 {
                far = (d, m);
            }
        }
        if far.0 > tol {
            keep[far.1] = true;
            stack.push((a, far.1));
            stack.push((far.1, b));
        }
    }
    line.iter().zip(keep).filter(|(_, k)| *k).map(|(p, _)| *p).collect()
}

/// Each threat's viewshed, kept until it moves more than `MOVE_M`.
#[derive(Default)]
pub struct Masks {
    /// A fixed count of rays (a display's); None for the planner's.
    rays: Option<usize>,
    cache: Mutex<HashMap<String, Arc<Viewshed>>>,
}

impl Masks {
    /// Viewsheds of `rays` rays each.
    pub fn with_rays(rays: usize) -> Masks {
        Masks { rays: Some(rays), ..Default::default() }
    }

    /// The viewshed for threat `id` at `at`, reaching `range_m`, from ground of `generation`: the one kept if it
    /// still stands, otherwise a new one (kept in its place).
    pub fn get(&self, id: &str, at: LatLon, antenna_m: f64, range_m: f64, ground: &SharedGround, generation: u64) -> Arc<Viewshed> {
        let mut c = self.cache.lock().expect("masks");
        if let Some(v) = c.get(id)
            && v.generation == generation
            && v.antenna_m == antenna_m
            && v.range_m >= range_m
            && distance_m(v.at, at) <= MOVE_M
        {
            return v.clone();
        }
        let v = Arc::new(Viewshed::new(at, antenna_m, range_m, ground.clone(), self.rays, generation));
        c.insert(id.to_string(), v.clone());
        v
    }

    /// How many threats' viewsheds are kept.
    pub fn len(&self) -> usize {
        self.cache.lock().expect("masks").len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Forgets the threats not in `ids`.
    pub fn keep(&self, ids: &[&str]) {
        self.cache.lock().expect("masks").retain(|k, _| ids.contains(&k.as_str()));
    }
}

#[cfg(test)]
mod tests;
