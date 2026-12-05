//! On board (WEATHER_PLAN.md step 3): every node holds what it decides with for its assets' reach, so its planner,
//! its agent and its own judgement keep working with no frontend and no link.
//!
//! A source file says who holds it (`onboard = ["asset", "operator"]`). Every 20 s each node works out its areas (on
//! an asset node, round each asset it publishes, its home and its live order's target, as far as it can reach and
//! a margin; on an operator or gateway node, every asset's), lists the objects of each such source over them in
//! priority order (the forecast hours holding now first, nearest an asset first), fetches what it lacks from
//! whichever peer holds it, one at a time, and pins it: a pinned object is never pushed out by its type's budget.
//! What falls outside is let go and ages out as any other object. There is no cap on what is held: the area is
//! the bound, and each asset's own storage the limit (sized later). The node says what it holds on its own entity (`node-<id>`, `HeldData`), and answers the weather and the
//! ground at any point or along any path from what it holds (`Query`'s `WeatherAt`, `WeatherAlong`, `TerrainAt`,
//! `TerrainAlong`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use c2_route::dem::{Highest, Maxima, Square, MAXIMA_BLOCK};
use c2_wx::Tile;

use crate::node::{Node, State};
use crate::pb::client_message::Body as Request;
use crate::pb::{
    task_spec, Aliases, ClientRole, Entity, HeldData, HeldSource, LatLon, Ontology, Point4, PublishEntity, Source,
    Template, TerrainSample, WeatherSample, WeatherTile,
};
use crate::sources::{ms, timestamp};

/// How often a node looks at what it should hold; `C2_ONBOARD_S` for a check.
fn every() -> Duration {
    std::env::var("C2_ONBOARD_S")
        .ok()
        .and_then(|s| s.parse().ok())
        .map_or(Duration::from_secs(20), Duration::from_secs)
}

/// The node's own entity is published again at least this often, and lives three times as long.
const REPUBLISH_MS: i64 = 5 * 60_000;
/// Decoded tiles kept in memory for queries, by their size: a 250 km reach reads some 335 terrain tiles (about
/// 0.4 MB each) and 25 of a model's (about 3 MB), and the route checks read every model's for every asset's reach.
const CACHE_BYTES: usize = 768 << 20;
/// The most samples one query answers.
const MAX_WEATHER: usize = 2_000;
const MAX_TERRAIN: usize = 10_000;
/// The terrain's own spacing, the default along a path: GLO-30's 1″ (TERRAIN_PLAN.md).
const TERRAIN_SPACING_M: f64 = 30.0;

/// A disk of the globe: centre and radius.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Disc {
    pub lat: f64,
    pub lon: f64,
    pub r_m: f64,
}

/// How far round an asset is held: its reach at least `least_m`, plus `frac` of it or `margin_m`, whichever is
/// more.
#[derive(Debug, Clone, Copy)]
pub struct Margin {
    pub least_m: f64,
    pub frac: f64,
    pub margin_m: f64,
}

/// The weather: 5° squares, so the reach of even a ground robot takes one whole.
pub const WEATHER: Margin = Margin { least_m: 50_000.0, frac: 0.25, margin_m: 50_000.0 };
/// The ground: 0.25° squares, so the margin can be tighter.
pub const TERRAIN: Margin = Margin { least_m: 30_000.0, frac: 0.25, margin_m: 10_000.0 };

/// The disks round one asset: where it is, its home and its live order's target, each as far as it can reach.
pub fn asset_discs(e: &Entity, target: Option<(f64, f64)>, m: Margin) -> Vec<Disc> {
    let Some((lat, lon)) = crate::capable::position(e) else {
        return Vec::new();
    };
    let reach = crate::capable::reach(e);
    let r = reach.as_ref().map_or(0.0, |r| r.metres).max(m.least_m);
    let r = r + (r * m.frac).max(m.margin_m);
    let mut out = vec![Disc { lat, lon, r_m: r }];
    if let Some(home) = reach.map(|r| r.home) {
        out.push(Disc { lat: home.0, lon: home.1, r_m: r });
    }
    if let Some((lat, lon)) = target {
        out.push(Disc { lat, lon, r_m: m.least_m });
    }
    out
}

/// Where an order sends its asset, when it says.
fn target_of(st: &State, asset_id: &str) -> Option<(f64, f64)> {
    let task = st.tasks.live_for(asset_id)?;
    let held = |id: &str| st.store.get(id).and_then(|e| crate::capable::position(&e));
    match task.spec.as_ref()?.spec.as_ref()? {
        task_spec::Spec::MoveTo(m) => m.point.as_ref().map(|p| (p.lat_deg, p.lon_deg)),
        task_spec::Spec::Orbit(o) => o.center.as_ref().map(|p| (p.lat_deg, p.lon_deg)),
        task_spec::Spec::Investigate(i) => held(&i.track_id),
        task_spec::Spec::Engage(e) => held(&e.track_id),
        task_spec::Spec::Search(s) => held(&s.zone_id),
        _ => None,
    }
}

/// The assets a node holds for: on an asset node those it publishes, on any other every asset it knows.
pub fn assets_held_for(st: &State, node_id: &str, asset_node: bool) -> Vec<Entity> {
    st.store
        .all_published()
        .filter(|(owner, e)| crate::capable::is_asset(e) && (!asset_node || crate::node::is_local(node_id, owner)))
        .map(|(_, e)| e.clone())
        .collect()
}

/// The areas a node holds for, with the given margin.
pub fn areas(st: &State, assets: &[Entity], m: Margin) -> Vec<Disc> {
    assets
        .iter()
        .flat_map(|e| asset_discs(e, target_of(st, &e.entity_id), m))
        .collect()
}

/// The squares of `size` degrees (aligned on multiples of it from 90° S, 180° W) that any disk touches, nearest a
/// disk's centre first, at most `max`, as their south-west corners.
pub fn squares(discs: &[Disc], size: f64, max: usize) -> Vec<(f64, f64)> {
    let key = |la: f64, lo: f64| ((la * 1e4).round() as i64, (c2_wx::wrap_lon(lo) * 1e4).round() as i64);
    let mut found: BTreeMap<(i64, i64), f64> = BTreeMap::new();
    for d in discs {
        let dlat = d.r_m / 111_000.0;
        let dlon = (d.r_m / (111_000.0 * d.lat.to_radians().cos().max(0.05))).min(180.0);
        let s = c2_wx::tile_origin(d.lat - dlat, 0.0, size).0;
        // West unwrapped, so a disk across the dateline walks east over it.
        let w = ((d.lon - dlon + 180.0) / size).floor() * size - 180.0;
        let n = (d.lat + dlat).min(89.999);
        let mut la = s;
        while la <= n {
            let mut lo = w;
            let mut steps = 0;
            while lo <= d.lon + dlon && steps < 4_000 {
                let near = geodesic_m(d.lat, d.lon, d.lat.clamp(la, la + size), d.lon.clamp(lo, lo + size));
                if near <= d.r_m {
                    let e = found.entry(key(la, lo)).or_insert(f64::MAX);
                    *e = e.min(near);
                }
                lo += size;
                steps += 1;
            }
            la += size;
        }
    }
    let mut list: Vec<((i64, i64), f64)> = found.into_iter().collect();
    list.sort_by(|a, b| a.1.total_cmp(&b.1));
    list.truncate(max);
    list.into_iter().map(|((a, b), _)| (a as f64 / 1e4, b as f64 / 1e4)).collect()
}

/// The geodesic distance on WGS-84, metres.
pub fn geodesic_m(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    crate::capable::distance_m(lat1, lon1, lat2, lon2)
}

/// The role a source names for this node: asset nodes hold what assets do; operators and gateways what operators do.
pub(crate) fn role_key(node: &Node) -> &'static str {
    if node.is_asset_node() { "asset" } else { "operator" }
}

/// One object a node wants on board.
#[derive(Debug, Clone)]
struct Want {
    id: String,
    source: String,
    /// Lower first: (class, then rank within it).
    order: (u8, i64, usize),
    /// Its size where the source says it; 0 where not.
    bytes: u64,
}

/// A versioned source's parts this node holds (CRITICAL_DATA_PLAN.md step 4): the sheets and parts of the edition in
/// force and of the next, held beside it until it takes over.
#[derive(Debug, Clone, Default)]
struct EditionWants {
    sheets: Vec<String>,
    parts: Vec<crate::pb::SheetPart>,
    /// A store (`--store`, MESH_DATA_PLAN.md step 5): every part wanted, the reach's first.
    all: bool,
}

/// What one source asks of this node, worked out from its entity (and its editions' parts, where it has them).
fn wants_of(source_id: &str, s: &Source, weather: &[(f64, f64)], terrain: &[(f64, f64)], now_ms: i64, editions: Option<&EditionWants>) -> Vec<Want> {
    let mut out = Vec::new();
    let rank_of = |list: &[(f64, f64)], t: &WeatherTile| {
        list.iter()
            .position(|&(la, lo)| (la - t.lat0).abs() < 1e-6 && (c2_wx::wrap_lon(lo) - c2_wx::wrap_lon(t.lon0)).abs() < 1e-6)
    };
    if let Some(run) = &s.weather {
        let run_ms = run.run_time.as_ref().map_or(0, ms);
        let now_h = (now_ms - run_ms) / 3_600_000;
        for t in run.tiles.iter().filter(|t| !t.overview) {
            let Some(near) = rank_of(weather, t) else { continue };
            let (first, last) = (i64::from(t.first_hour), i64::from(t.last_hour));
            // The block holding now first, then the ones after it in order, then those already past.
            let (class, rank) = if (first..=last).contains(&now_h) {
                (1, 0)
            } else if first > now_h {
                (3, first)
            } else {
                (4, now_h - last)
            };
            out.push(Want { id: t.object_id.clone(), source: source_id.into(), order: (class, rank, near), bytes: u64::from(t.bytes) });
        }
    }
    if let Some(set) = &s.terrain {
        match editions {
            // The editions' sheets first: without them no square is used (CRITICAL_DATA_PLAN.md steps 3, 4).
            Some(ed) => {
                // Each object once: the edition in force and the next may name the same sheet or square (ISSUES.md,
                // fixed with MESH_DATA_PLAN.md step 6), which counted it twice in what is wanted.
                let mut seen = std::collections::HashSet::new();
                for sheet in ed.sheets.iter().filter(|s| seen.insert(s.as_str())) {
                    out.push(Want { id: sheet.clone(), source: source_id.into(), order: (0, 0, 0), bytes: 0 });
                }
                for p in ed.parts.iter().filter(|p| seen.insert(p.object_id.as_str())) {
                    let t = WeatherTile { lat0: p.lat0, lon0: p.lon0, size_deg: p.size_deg, ..Default::default() };
                    let Some(near) = rank_of(terrain, &t).or(ed.all.then_some(terrain.len())) else { continue };
                    let bytes = set.tiles.iter().find(|t| t.object_id == p.object_id).map_or(0, |t| u64::from(t.bytes));
                    out.push(Want { id: p.object_id.clone(), source: source_id.into(), order: (0, 0, near), bytes });
                }
            }
            None => {
                for t in &set.tiles {
                    let Some(near) = rank_of(terrain, t) else { continue };
                    out.push(Want { id: t.object_id.clone(), source: source_id.into(), order: (0, 0, near), bytes: u64::from(t.bytes) });
                }
            }
        }
    }
    for (k, part) in s.layers.iter().flat_map(|l| l.snapshot_parts.iter()).enumerate() {
        out.push(Want { id: part.clone(), source: source_id.into(), order: (2, 0, k), bytes: 0 });
    }
    out
}

/// Runs for as long as the node does.
pub async fn run(node: Arc<Node>) {
    tokio::spawn(load(node.clone()));
    let mut last: Option<(HeldData, i64)> = None;
    loop {
        tokio::time::sleep(every()).await;
        let held = pass(&node).await;
        let now = Node::now_ms();
        if last.as_ref().is_none_or(|(h, at)| *h != held || now - at >= REPUBLISH_MS) {
            publish(&node, held.clone()).await;
            last = Some((held, now));
        }
    }
}

/// Loads what the last pass wants and isn't held, in its order (MESH_DATA_PLAN.md step 2), beside the passes, so
/// what is held and loading is said every pass while a square takes minutes to arrive. One that doesn't come is
/// tried again once the list is worked through and a pass has run.
async fn load(node: Arc<Node>) {
    let mut failed: BTreeSet<String> = BTreeSet::new();
    loop {
        // Off a cable, what is known to be bulk waits for one (MESH_DATA_PLAN.md step 3); what is small still comes.
        let cable = node.carries_bulk();
        let next = node
            .load_list
            .lock()
            .expect("load list")
            .iter()
            .find(|(id, _, bytes)| !failed.contains(id) && (cable || *bytes as usize <= crate::pieces::over()))
            .cloned();
        let Some((id, source, _)) = next else {
            node.load_wake.notified().await;
            failed.clear();
            continue;
        };
        match node.load(&id).await {
            Some((_, bytes)) => {
                let st = node.state.lock().await;
                // Still wanted: a pass may have let it go meanwhile.
                if node.load_list.lock().expect("load list").iter().any(|(i, ..)| *i == id) {
                    let _ = st.db.pin(&id, &source, bytes.len() as u64);
                }
                node.load_list.lock().expect("load list").retain(|(i, ..)| *i != id);
            }
            None => {
                failed.insert(id);
            }
        }
    }
}

/// One look: everything wanted over the reach, handed to the loader in order (nearest and latest first), the rest
/// let go. No cap on what is held: a node holds its assets' whole reach. Returns what is held and loading.
async fn pass(node: &Node) -> HeldData {
    let role = role_key(node);
    let now = Node::now_ms();
    let (sources, assets, weather, terrain, pinned) = {
        let st = node.state.lock().await;
        let assets = assets_held_for(&st, &node.node_id, node.is_asset_node());
        let weather = squares(&areas(&st, &assets, WEATHER), crate::weather::SIZE, usize::MAX);
        let terrain = squares(&areas(&st, &assets, TERRAIN), crate::weather::terrain::SQUARE, usize::MAX);
        let reach = areas(&st, &assets, WEATHER).iter().map(|d| d.r_m).fold(0.0, f64::max);
        let sources: Vec<(String, Source)> = st
            .store
            .matching(|e| e.ontology.as_ref().is_some_and(|o| o.template == Template::Source as i32))
            .into_iter()
            .filter_map(|e| Some((e.entity_id.clone(), e.source?)))
            .filter(|(_, s)| s.onboard.iter().any(|r| r == role))
            .collect();
        let pinned: BTreeMap<String, (String, u64)> = st
            .db
            .pinned()
            .unwrap_or_default()
            .into_iter()
            .map(|(id, src, b)| (id, (src, b)))
            .collect();
        (sources, (assets.iter().map(|a| a.entity_id.clone()).collect::<Vec<_>>(), reach), weather, terrain, pinned)
    };
    let (asset_ids, reach) = assets;
    // Each versioned source's edition in force here, and the next (CRITICAL_DATA_PLAN.md step 4).
    let mut chosen: HashMap<String, Chosen> = HashMap::new();
    for (id, s) in sources.iter().filter(|(_, s)| !s.editions.is_empty() && s.fetcher != node.node_id) {
        let kept = node.in_force.lock().expect("in force").get(id).cloned();
        chosen.insert(id.clone(), choose(node, s, kept, &terrain, &pinned, now, crate::copies::is_store() && s.critical).await);
    }
    {
        let mut in_force = node.in_force.lock().expect("in force");
        for (id, c) in &chosen {
            match &c.in_force {
                Some(e) => in_force.insert(id.clone(), e.clone()),
                None => in_force.remove(id),
            };
        }
    }
    // Nothing to hold for: no assets here (an operator node before the picture comes, an asset node with none).
    let mut wanted: Vec<Want> = Vec::new();
    for (id, s) in &sources {
        // The fetcher holds the lot anyway, kept under its own budgets.
        if s.fetcher == node.node_id {
            continue;
        }
        let w = wants_of(id, s, &weather, &terrain, now, chosen.get(id).map(|c| &c.wants));
        if s.onboard_off {
            // Switched off: nothing more fetched, and what is held stays until its run or snapshot is replaced.
            wanted.extend(w.into_iter().filter(|w| pinned.contains_key(&w.id)));
        } else {
            wanted.extend(w);
        }
    }
    wanted.sort_by_key(|w| w.order);
    // All of it is kept: there is no cap on what a node holds.
    let kept = wanted;
    let keep_ids: BTreeSet<&str> = kept.iter().map(|w| w.id.as_str()).collect();
    // Let go what isn't wanted any more, and the pieces of what was on its way; nothing of a source whose editions'
    // sheets aren't all in yet.
    let unsure: BTreeSet<&str> = chosen.iter().filter(|(_, c)| !c.known).map(|(id, _)| id.as_str()).collect();
    let loading: BTreeMap<String, u64> = {
        let st = node.state.lock().await;
        for (id, _) in pinned.iter().filter(|(id, (src, _))| !keep_ids.contains(id.as_str()) && !unsure.contains(src.as_str())) {
            let _ = st.db.unpin(id);
        }
        let mut loading = BTreeMap::new();
        for (id, b) in st.db.pieces_held().unwrap_or_default() {
            if keep_ids.contains(id.as_str()) {
                loading.insert(id, b);
            } else if unsure.is_empty() {
                let _ = st.db.drop_pieces(&id);
            }
        }
        loading
    };
    // What is missing goes to the loader, in order.
    *node.load_list.lock().expect("load list") =
        kept.iter().filter(|w| !pinned.contains_key(&w.id)).map(|w| (w.id.clone(), w.source.clone(), w.bytes)).collect();
    // Off a cable, the bulk wanted and not held waits for one (MESH_DATA_PLAN.md step 3).
    let cable = node.carries_bulk();
    node.load_wake.notify_one();
    let rates = node.received.rates();
    let from = node.received.holders();
    say_old(node, &sources, now).await;
    // Each versioned source's sheets held whole (MESH_DATA_PLAN.md step 4): of the edition in force here, or, on its
    // maker, of its newest; with the parts held and named, which the maker says as its own line.
    let mut whole: HashMap<&str, (Holding, String)> = HashMap::new();
    for (id, s) in sources.iter().filter(|(_, s)| !s.editions.is_empty()) {
        let e = if s.fetcher == node.node_id {
            crate::editions::in_force_here(node, id, s)
        } else {
            chosen.get(id).and_then(|c| c.in_force.clone())
        };
        if let Some(e) = e {
            whole.insert(id.as_str(), (holding(node, &e).await, edition_name(&e)));
        }
    }
    // Whole copies of what this node holds for, of each critical source (MESH_DATA_PLAN.md step 5).
    let arriving: BTreeSet<&str> =
        kept.iter().filter(|w| rates.get(&w.id).is_some_and(|r| *r > 0.0)).map(|w| w.source.as_str()).collect();
    let copies = count_copies(node, &sources, &kept, &whole, &arriving).await;
    // What is held now, by source.
    let pinned: BTreeMap<String, (String, u64)> = {
        let st = node.state.lock().await;
        st.db.pinned().unwrap_or_default().into_iter().map(|(id, src, b)| (id, (src, b))).collect()
    };
    let mut by_source: BTreeMap<&str, (u32, u32, u64)> = BTreeMap::new();
    // While loading: the sizes wanted (known, and how many aren't), the pieces in, the rate.
    let mut sizes: BTreeMap<&str, (u64, u32, u64, f64)> = BTreeMap::new();
    let mut waits: BTreeMap<&str, u64> = BTreeMap::new();
    for w in &kept {
        let e = by_source.entry(w.source.as_str()).or_default();
        e.1 += 1;
        let z = sizes.entry(w.source.as_str()).or_default();
        match pinned.get(&w.id) {
            Some((_, b)) => {
                e.0 += 1;
                e.2 += b;
                z.0 += b;
            }
            None if w.bytes > 0 => {
                z.0 += w.bytes;
                if !cable && w.bytes as usize > crate::pieces::over() {
                    *waits.entry(w.source.as_str()).or_default() += w.bytes;
                }
            }
            None => z.1 += 1,
        }
        z.2 += loading.get(&w.id).copied().unwrap_or(0);
        z.3 += rates.get(&w.id).copied().unwrap_or(0.0);
    }
    // What the held-data checks found (CRITICAL_DATA_PLAN.md step 3).
    let tally = node.scrub.lock().expect("scrub").clone();
    let held_sources = sources
        .iter()
        .filter(|(_, s)| s.fetcher != node.node_id)
        .map(|(id, s)| {
            let (held, wanted, bytes) = by_source.get(id.as_str()).copied().unwrap_or_default();
            let (known, unknown, loading_bytes, rate) = sizes.get(id.as_str()).copied().unwrap_or_default();
            // A size the source doesn't give is taken as the average of those it does.
            let known_count = u64::from(wanted - unknown);
            let wanted_bytes = known + if known_count > 0 { known / known_count * u64::from(unknown) } else { 0 };
            let live = s.shape == crate::pb::SourceShape::Live as i32;
            HeldSource {
                source_id: id.clone(),
                name: s.name.clone(),
                held: if live { s.item_count } else { held },
                wanted: if live { s.item_count } else { wanted },
                bytes,
                run_time: s.weather.as_ref().and_then(|w| w.run_time).or(s.fetched_time),
                off: s.onboard_off,
                live,
                model: s.weather.as_ref().map(|w| w.model.clone()).unwrap_or_default(),
                verified_time: tally.verified_ms.get(id).map(|&ms| crate::tasks::timestamp(ms)),
                failed: tally.failed.get(id).copied().unwrap_or(0),
                edition: chosen.get(id).and_then(|c| c.in_force.as_ref()).map(edition_name).unwrap_or_default(),
                next_edition: chosen.get(id).and_then(|c| c.next.as_ref()).map(|(e, _)| edition_name(e)).unwrap_or_default(),
                next_percent: chosen.get(id).and_then(|c| c.next.as_ref()).map_or(0, |(_, p)| *p),
                tier: s.tier,
                critical: s.critical,
                wanted_bytes: if live { 0 } else { wanted_bytes },
                loading_bytes,
                rate_bytes_per_s: rate.round() as u32,
                waits_bytes: waits.get(id.as_str()).copied().unwrap_or(0),
                whole_sheets: whole.get(id.as_str()).map(|w| w.0.whole.clone()).unwrap_or_default(),
                part_sheets: whole.get(id.as_str()).map(|w| w.0.parts.clone()).unwrap_or_default(),
                copies: copies.get(id.as_str()).cloned().unwrap_or_default(),
                from_node: most_from(kept.iter().filter(|w| w.source == *id).filter_map(|w| from.get(&w.id))),
            }
        })
        // A source this node makes, versioned: what it holds of its own edition, so its copies are counted too.
        .chain(sources.iter().filter(|(_, s)| s.fetcher == node.node_id).filter_map(|(id, s)| {
            let (h, edition) = whole.get(id.as_str())?;
            let (held, named, edition) = (h.held, h.named, edition.clone());
            Some(HeldSource {
                source_id: id.clone(),
                name: s.name.clone(),
                held,
                wanted: named,
                edition,
                tier: s.tier,
                critical: s.critical,
                whole_sheets: h.whole.clone(),
                part_sheets: h.parts.clone(),
                ..Default::default()
            })
        }))
        .collect();
    HeldData {
        role: node.role.get().cloned().unwrap_or_default(),
        sources: held_sources,
        reach_m: reach,
        bytes: pinned.values().map(|(_, b)| b).sum(),
        cap_bytes: 0,
        asset_ids,
        received_bytes: node.received.total(),
        capabilities: Some({
            let mut c = crate::machine::read(node.data_dir());
            (c.fetching, c.standby) = crate::sources::lease::fetching_and_standby(node).await;
            c
        }),
    }
}

/// The holder most bytes came from, of those by holder for each object.
fn most_from<'a>(by: impl Iterator<Item = &'a HashMap<String, usize>>) -> String {
    let mut total: BTreeMap<&str, usize> = BTreeMap::new();
    for m in by {
        for (h, n) in m {
            *total.entry(h.as_str()).or_default() += n;
        }
    }
    total.into_iter().max_by_key(|&(h, n)| (n, std::cmp::Reverse(h))).map(|(h, _)| h.to_string()).unwrap_or_default()
}

/// What a node holds of an edition (MESH_DATA_PLAN.md steps 4, 5), from the sheets it has.
#[derive(Debug, Clone, Default)]
struct Holding {
    /// The sheets it holds every part of, by object id. A sheet naming no part (all sea) isn't counted: holding
    /// nothing is no copy.
    whole: Vec<String>,
    /// The sheets it holds in part, with which parts.
    parts: Vec<crate::pb::SheetHeld>,
    /// Parts held and named over the sheets it has.
    held: u32,
    named: u32,
    /// Each part's object id: the sheets naming it and its place in each one's list, for counting copies (of a union,
    /// several sheets may name one square; MESH_DATA_PLAN.md step 6).
    place: HashMap<String, Vec<(String, usize)>>,
}

/// What this node holds of an edition: each sheet from its cache, or, on the maker, its own object.
async fn holding(node: &Node, e: &crate::pb::Edition) -> Holding {
    let mut lists = Vec::new();
    for sheet in &e.sheets {
        let cached = node.sheets.lock().expect("sheets").get(&sheet.object_id).cloned();
        let list = match cached {
            Some(l) => Some(l),
            // Its own: the maker holds its sheets as objects, read without asking the mesh.
            None => node
                .local_object(&sheet.object_id)
                .await
                .and_then(|(_, b)| <crate::pb::SheetList as prost::Message>::decode(&b[..]).ok().map(Arc::new)),
        };
        if let Some(l) = list {
            lists.push((sheet.object_id.clone(), l));
        }
    }
    let st = node.state.lock().await;
    let mut out = Holding::default();
    for (id, list) in lists {
        let have: Vec<bool> = list
            .parts
            .iter()
            .map(|p| !p.object_id.is_empty() && st.db.has_object(&p.object_id).unwrap_or(false))
            .collect();
        let named = list.parts.iter().filter(|p| !p.object_id.is_empty()).count();
        let held = have.iter().filter(|h| **h).count();
        out.held += held as u32;
        out.named += named as u32;
        for (i, p) in list.parts.iter().enumerate().filter(|(_, p)| !p.object_id.is_empty()) {
            out.place.entry(p.object_id.clone()).or_default().push((id.clone(), i));
        }
        if named > 0 && held == named {
            out.whole.push(id);
        } else if held > 0 {
            out.parts.push(crate::pb::SheetHeld { sheet_id: id, parts: crate::copies::bitmap(have) });
        }
    }
    out
}

/// Counts, for each critical versioned source, the nodes holding a whole copy of the squares this node holds for, of
/// its edition in force: itself, and every peer heard now but an asset's, by what it announces (MESH_DATA_PLAN.md
/// step 5). Raises a Caution alert on the source when there are fewer than `--copies`, unless its bytes are arriving
/// here now (this node is about to be one; one merely wanting what no holder has is not); clears it once there are
/// enough. Not on an asset's node.
async fn count_copies(
    node: &Node,
    sources: &[(String, Source)],
    kept: &[Want],
    whole: &HashMap<&str, (Holding, String)>,
    arriving: &BTreeSet<&str>,
) -> HashMap<String, Vec<String>> {
    let mut out = HashMap::new();
    if node.is_asset_node() {
        return out;
    }
    let peers = match node.mesh.get() {
        Some(m) => m.up_peers().await,
        None => Vec::new(),
    };
    for (id, s) in sources.iter().filter(|(_, s)| s.critical && s.fetcher != node.node_id) {
        let Some((mine, _)) = whole.get(id.as_str()) else { continue };
        // The squares this node holds for, each as its places in the edition in force's sheets.
        let wanted: Vec<Vec<(String, usize)>> =
            kept.iter().filter(|w| w.source == *id).filter_map(|w| mine.place.get(&w.id).cloned()).collect();
        if wanted.is_empty() {
            continue;
        }
        let mut copies = Vec::new();
        if crate::copies::holds_all(&mine.whole, &mine.parts, &wanted) {
            copies.push(node.node_id.clone());
        }
        {
            let st = node.state.lock().await;
            for (peer, _) in peers.iter().filter(|(_, role)| role != "asset") {
                let Some(e) = st.store.get(&format!("node-{peer}")) else { continue };
                let Some(h) = e.held_data.as_ref().and_then(|h| h.sources.iter().find(|x| x.source_id == *id)) else {
                    continue;
                };
                if crate::copies::holds_all(&h.whole_sheets, &h.part_sheets, &wanted) {
                    copies.push(peer.clone());
                }
            }
        }
        copies.sort();
        say_copies(node, id, s, &copies, arriving.contains(id.as_str())).await;
        out.insert(id.clone(), copies);
    }
    out
}

/// Raises, changes or clears the source's too-few-copies alert. One id whoever raises it: laptops seeing the same
/// shortage raise one alert.
async fn say_copies(node: &Node, id: &str, s: &Source, copies: &[String], loading: bool) {
    let alert_id = format!("copies-{id}");
    let said = node.said_few.lock().expect("said few").get(id).cloned();
    match crate::copies::short(copies) {
        Some(what) if !loading => {
            let detail = format!("{}: {what}", s.name);
            if said.as_deref() == Some(detail.as_str()) {
                return;
            }
            node.said_few.lock().expect("said few").insert(id.to_string(), detail.clone());
            node.raise_alert(crate::pb::Alert {
                alert_id,
                level: crate::pb::AlertLevel::Caution as i32,
                subject_id: id.to_string(),
                subject_name: s.name.clone(),
                rule: "Too few copies".into(),
                detail,
                raised_time: Some(timestamp(Node::now_ms())),
                ..Default::default()
            })
            .await;
        }
        None if said.is_some() => {
            node.said_few.lock().expect("said few").remove(id);
            node.clear_raised_alert(&alert_id).await;
        }
        _ => {}
    }
}

/// A versioned source's editions as this node stands with them.
struct Chosen {
    in_force: Option<crate::pb::Edition>,
    /// The sheets of the editions in force and next are all had, so what they name is known. Until they are, nothing
    /// of the source is let go (MESH_DATA_PLAN.md step 2): a new edition whose sheets are still on their way names no
    /// parts, and over a slow link that would let go every square held.
    known: bool,
    /// The next, and how much of it within this node's reach is held, percent.
    next: Option<(crate::pb::Edition, u32)>,
    wants: EditionWants,
}

/// "GLO-30 · EGM96 v1 r17".
fn edition_name(e: &crate::pb::Edition) -> String {
    format!("{} r{}", e.version, e.revision)
}

/// Chooses the edition in force: the newest in effect held whole over this node's reach (`terrain`), else the one
/// before it; and the next, wanted beside it. `kept` is the one this node had in force: it stays until a newer one is
/// whole here, even once its publisher no longer lists it (a store lists only its newest revision, and over a radio a
/// node may take minutes to read each new one's sheets; MESH_DATA_PLAN.md step 3).
/// A store (`all`) takes every part as within its reach (MESH_DATA_PLAN.md step 5).
#[allow(clippy::too_many_arguments)]
async fn choose(node: &Node, s: &Source, kept: Option<crate::pb::Edition>, terrain: &[(f64, f64)], pinned: &BTreeMap<String, (String, u64)>, now: i64, all: bool) -> Chosen {
    let in_reach = |p: &crate::pb::SheetPart| {
        all || terrain.iter().any(|&(la, lo)| (la - p.lat0).abs() < 1e-6 && (c2_wx::wrap_lon(lo) - c2_wx::wrap_lon(p.lon0)).abs() < 1e-6)
    };
    // Each edition's parts within reach, how many are held, and whether its sheets were all had: one whose sheets
    // aren't in yet is never whole, or a new edition would go into force over the one held (MESH_DATA_PLAN.md step 2).
    let mut by: Vec<(crate::pb::Edition, Vec<crate::pb::SheetPart>, usize, bool)> = Vec::new();
    // One union per version, every maker's (MESH_DATA_PLAN.md step 6); the one held folded into its version's, or kept
    // as it was when its version is no longer listed.
    let mut cands: Vec<crate::pb::Edition> =
        crate::editions::unions(&s.editions).into_iter().map(|u| crate::editions::fold(u, kept.as_ref())).collect();
    if let Some(k) = kept.as_ref().filter(|k| !cands.iter().any(|e| e.version == k.version)) {
        cands.push(k.clone());
    }
    for e in cands.iter().cloned() {
        let (parts, sheets) = crate::editions::parts(node, &e).await;
        let parts: Vec<_> = parts.into_iter().filter(in_reach).collect();
        let held = parts.iter().filter(|p| pinned.contains_key(&p.object_id)).count();
        by.push((e, parts, held, sheets));
    }
    let whole = |e: &crate::pb::Edition| by.iter().any(|(x, parts, held, sheets)| x.version == e.version && *sheets && *held == parts.len());
    let live = crate::editions::newest_first_of(cands.iter().filter(|e| crate::editions::effective(e, now)).cloned().collect());
    let in_force = match (live.first(), kept.as_ref()) {
        // Within a version the newest union is in force at once: it names all the one held named, and squares made
        // since count as soon as they are held (ISSUES.md: a group cut off between two revisions).
        (Some(n), Some(k)) if n.version == k.version => Some(n.clone()),
        // Between versions (item 19): the newest whole here; while none newer is, the one held stays; else the newest.
        _ => live
            .iter()
            .find(|e| whole(e))
            .or_else(|| kept.as_ref().and_then(|k| cands.iter().find(|c| c.version == k.version)).filter(|c| whole(c)))
            .or(live.first())
            .cloned(),
    };
    let next = live.first().filter(|n| in_force.as_ref().is_none_or(|f| f.version != n.version)).cloned();
    let mut wants = EditionWants { all, ..Default::default() };
    let mut next_out = None;
    let mut known = true;
    for (e, parts, held, sheets) in &by {
        let is = |o: &Option<crate::pb::Edition>| o.as_ref().is_some_and(|x| x.version == e.version);
        if is(&in_force) || is(&next) {
            known &= *sheets;
            wants.sheets.extend(e.sheets.iter().map(|s| s.object_id.clone()));
            wants.parts.extend(parts.iter().cloned());
        }
        if is(&next) {
            let pct = if parts.is_empty() { 100 } else { (100 * held / parts.len()) as u32 };
            next_out = Some((e.clone(), pct));
        }
    }
    Chosen { in_force, known, next: next_out, wants }
}

/// Says once on this node, as an alert, each source it holds whose data is past its tier's limit (CRITICAL_DATA_PLAN.md
/// step 4): `asset-1: GFS 0.25° (NOAA) 17 h old`, `asset-1: Airfields out of date`; cleared once current again.
pub async fn say_old(node: &Node, sources: &[(String, Source)], now: i64) {
    for (id, s) in sources {
        let Some(rules) = crate::sources::tier::Rules::of(s) else { continue };
        let made = s.weather.as_ref().and_then(|w| w.run_time.as_ref()).or(s.fetched_time.as_ref()).map_or(0, ms);
        let ended = s.tier == crate::pb::SourceTier::Cycled as i32
            && crate::editions::in_force_here(node, id, s).is_some_and(|e| crate::editions::expired(&e, now));
        let old = ended || (made > 0 && rules.age_state(made, now) == crate::sources::tier::AgeState::Old);
        let alert_id = format!("old-{}-{id}", node.node_id);
        let said = node.said_old.lock().expect("said old").contains(id);
        if old && !said {
            let hours = (now - made) / 3_600_000;
            let what = match rules.tier {
                crate::sources::tier::Tier::Perishable if hours >= 1 => format!("{hours} h old"),
                crate::sources::tier::Tier::Perishable => format!("{} min old", (now - made) / 60_000),
                _ => "out of date".to_string(),
            };
            node.said_old.lock().expect("said old").insert(id.clone());
            node.raise_alert(crate::pb::Alert {
                alert_id,
                level: crate::pb::AlertLevel::Caution as i32,
                subject_id: id.clone(),
                subject_name: s.name.clone(),
                rule: "Data out of date".into(),
                detail: format!("{}: {} {what}", node.node_id, s.name),
                raised_time: Some(timestamp(now)),
                ..Default::default()
            })
            .await;
        } else if !old && said {
            node.said_old.lock().expect("said old").remove(id);
            node.clear_raised_alert(&alert_id).await;
        }
    }
}

/// The node's own entity, saying what it holds.
async fn publish(node: &Node, held: HeldData) {
    let entity = Entity {
        entity_id: format!("node-{}", node.node_id),
        is_live: true,
        expiry_time: Some(timestamp(Node::now_ms() + 3 * REPUBLISH_MS)),
        ontology: Some(Ontology { template: Template::Node as i32, ..Default::default() }),
        aliases: Some(Aliases { name: node.node_id.clone(), ..Default::default() }),
        held_data: Some(held),
        ..Default::default()
    };
    let owner = format!("{}/onboard", node.node_id);
    if let Err(why) = node
        .apply_here(ClientRole::Workload, &owner, Request::PublishEntity(PublishEntity { entity: Some(entity) }))
        .await
    {
        tracing::debug!(why, "the node's own entity wasn't taken");
    }
}

// Answers from what is held.

/// Decoded tiles by object id, each with when it was last used.
type TileCache = Mutex<HashMap<String, (Arc<Tile>, u64)>>;

/// What a decoded tile holds in memory, bytes.
fn tile_bytes(t: &Tile) -> usize {
    t.fields.iter().map(|f| f.values.len() * 4).sum::<usize>() + 256
}

/// Tiles read from the database and decoded, rather than found in the cache: for the reach's timing log.
pub static TILE_MISSES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn cache() -> &'static TileCache {
    static CACHE_: std::sync::OnceLock<TileCache> = std::sync::OnceLock::new();
    CACHE_.get_or_init(Default::default)
}

/// A tile, decoded: held here, or fetched from a peer while the link allows.
async fn tile(node: &Node, id: &str) -> Option<Arc<Tile>> {
    static USE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = USE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if let Some((t, used)) = cache().lock().expect("tile cache").get_mut(id) {
        *used = n;
        return Some(t.clone());
    }
    TILE_MISSES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let (_, bytes) = node.object(id).await?;
    // Decompressing and decoding is a few milliseconds to tens of them: off the runtime's threads, which answer
    // every other question and keep the picture flowing meanwhile.
    let t = Arc::new(tokio::task::spawn_blocking(move || Tile::decode(&bytes)).await.ok()?.ok()?);
    let mut c = cache().lock().expect("tile cache");
    // The least recently used go until the new one fits.
    let mut held: usize = c.values().map(|(t, _)| tile_bytes(t)).sum();
    while held + tile_bytes(&t) > CACHE_BYTES
        && let Some(oldest) = c.iter().min_by_key(|(_, (_, u))| *u).map(|(k, _)| k.clone())
    {
        held -= c.remove(&oldest).map_or(0, |(t, _)| tile_bytes(&t));
    }
    c.insert(id.to_string(), (t.clone(), n));
    Some(t)
}

fn in_square(t: &WeatherTile, lat: f64, lon: f64) -> bool {
    let dlon = (c2_wx::wrap_lon(lon) - c2_wx::wrap_lon(t.lon0)).rem_euclid(360.0);
    lat >= t.lat0 - 1e-9 && lat <= t.lat0 + t.size_deg + 1e-9 && dlon <= t.size_deg + 1e-9
}

/// Every grid source with a run, as held: its model and run.
async fn models(node: &Node) -> Vec<Source> {
    let held = |s: &Source| s.weather.as_ref().is_some_and(|w| !w.tiles.is_empty() && w.model != "DAFS");
    let st = node.state.lock().await;
    st.store
        .matching(|e| e.source.as_ref().is_some_and(held))
        .into_iter()
        .filter_map(|e| e.source)
        .collect()
}

/// Every model's weather at each point, or only `model`'s.
pub async fn weather_at(node: &Node, points: &[Point4], model: &str) -> Vec<WeatherSample> {
    let sources = models(node).await;
    let now = Node::now_ms();
    let mut out = Vec::new();
    for p in points.iter().take(MAX_WEATHER) {
        let time_ms = if p.time_ms == 0 { now } else { p.time_ms };
        for s in sources.iter().filter(|s| model.is_empty() || s.weather.as_ref().is_some_and(|w| w.model == model)) {
            out.push(sample_one(node, s, p, time_ms).await);
        }
    }
    out
}

/// One model at one point: from the fine tiles over it, or the world grid where those aren't held.
async fn sample_one(node: &Node, s: &Source, p: &Point4, time_ms: i64) -> WeatherSample {
    let run = s.weather.as_ref().expect("a model's source");
    let run_ms = run.run_time.as_ref().map_or(0, ms);
    let h = (time_ms - run_ms) as f64 / 3_600_000.0;
    let mut answer = WeatherSample {
        at: Some(Point4 { time_ms, ..*p }),
        model: run.model.clone(),
        run_time: run.run_time,
        ..Default::default()
    };
    let last = run.step_hours.iter().copied().max().map_or(-1.0, f64::from);
    if h < -1e-6 || h > last + 1e-6 {
        answer.why = "No forecast".into();
        return answer;
    }
    for overview in [false, true] {
        // The blocks round the hour, so it is interpolated between steps that sit in two tiles.
        let near: Vec<&WeatherTile> = run
            .tiles
            .iter()
            .filter(|t| t.overview == overview && in_square(t, p.lat_deg, p.lon_deg))
            .filter(|t| f64::from(t.first_hour) <= h.ceil() + 6.0 && f64::from(t.last_hour) >= h.floor() - 6.0)
            .collect();
        if near.is_empty() {
            continue;
        }
        let mut tiles = c2_wx::Tiles::new();
        for t in near {
            if let Some(tile) = tile(node, &t.object_id).await {
                tiles.add(tile);
            }
        }
        if let Some(sample) = tiles.sample(&run.model, p.lat_deg, p.lon_deg, p.alt_m, time_ms) {
            answer.values = sample.values.into_iter().filter(|(_, v)| v.is_finite()).collect();
            answer.run_time = Some(timestamp(sample.run_ms));
            return answer;
        }
    }
    answer.why = "Not held".into();
    answer
}

/// The same along a path, every `spacing_m`.
pub async fn weather_along(node: &Node, path: &[Point4], spacing_m: f64, model: &str) -> Vec<WeatherSample> {
    let now = Node::now_ms();
    let timed: Vec<Point4> = path.iter().map(|p| Point4 { time_ms: if p.time_ms == 0 { now } else { p.time_ms }, ..*p }).collect();
    let points = along(&timed, spacing_m, MAX_WEATHER);
    let mut out = Vec::new();
    for (p, d) in points {
        for mut s in weather_at(node, std::slice::from_ref(&p), model).await {
            s.along_m = d;
            out.push(s);
        }
    }
    out
}

/// Points every `spacing_m` along each leg (the ends included), height and time interpolated, with the distance
/// from the first; at most `max`.
pub fn along(path: &[Point4], spacing_m: f64, max: usize) -> Vec<(Point4, f64)> {
    let mut out = Vec::new();
    let mut d0 = 0.0;
    for (k, p) in path.iter().enumerate() {
        if k == 0 {
            out.push((*p, 0.0));
            continue;
        }
        let a = &path[k - 1];
        let len = geodesic_m(a.lat_deg, a.lon_deg, p.lat_deg, p.lon_deg);
        let n = if spacing_m > 0.0 { (len / spacing_m).ceil().max(1.0) as usize } else { 1 };
        for i in 1..=n {
            let f = i as f64 / n as f64;
            let q = Point4 {
                lat_deg: a.lat_deg + (p.lat_deg - a.lat_deg) * f,
                lon_deg: a.lon_deg + c2_wx::wrap_lon(p.lon_deg - a.lon_deg) * f,
                alt_m: a.alt_m + (p.alt_m - a.alt_m) * f,
                time_ms: a.time_ms + ((p.time_ms - a.time_ms) as f64 * f).round() as i64,
            };
            out.push((q, d0 + len * f));
            if out.len() >= max {
                return out;
            }
        }
        d0 += len;
    }
    out
}

/// The terrain sources held: their squares, those their editions name (CRITICAL_DATA_PLAN.md step 3).
async fn terrain_tiles(node: &Node) -> Vec<WeatherTile> {
    let sources: Vec<(String, crate::pb::Source)> = {
        let st = node.state.lock().await;
        st.store
            .matching(|e| e.source.as_ref().is_some_and(|s| s.terrain.is_some()))
            .into_iter()
            .filter_map(|e| Some((e.entity_id.clone(), e.source?)))
            .collect()
    };
    let mut out = Vec::new();
    for (id, s) in &sources {
        out.extend(crate::editions::named_tiles(node, id, s).await);
    }
    out
}

/// The ground at each point.
pub async fn terrain_at(node: &Node, points: &[LatLon]) -> Vec<TerrainSample> {
    let squares = terrain_tiles(node).await;
    let mut out = Vec::new();
    for p in points.iter().take(MAX_TERRAIN) {
        out.push(ground(node, &squares, p.lat_deg, p.lon_deg, 0.0).await);
    }
    out
}

/// The ground along a path, every `spacing_m` (the terrain's own spacing when 0).
pub async fn terrain_along(node: &Node, path: &[LatLon], spacing_m: f64) -> Vec<TerrainSample> {
    let squares = terrain_tiles(node).await;
    let flat: Vec<Point4> = path.iter().map(|p| Point4 { lat_deg: p.lat_deg, lon_deg: p.lon_deg, ..Default::default() }).collect();
    let spacing = if spacing_m > 0.0 { spacing_m } else { TERRAIN_SPACING_M };
    let mut out = Vec::new();
    for (p, d) in along(&flat, spacing, MAX_TERRAIN) {
        out.push(ground(node, &squares, p.lat_deg, p.lon_deg, d).await);
    }
    out
}

/// The ground held over a disk, its heights and their index (`c2_route::dem::Square`), for work that reads it point by
/// point without waiting: the planner's terrain floor, masking, the route check.
///
/// Each square is read the first time something asks for a height in it, and the oldest read are let go past `cap`:
/// a long route's disc holds every square of the region (Morocco's, 1,872 of them, about 8 GB decoded), and loading
/// them all up front ran the planner out of memory. The terrain raster reads them in bands along the route
/// (`c2_route::compile::terrain`), so only the squares round the band it is in are held at once.
pub struct HeldGround {
    tiles: Vec<WeatherTile>,
    slots: Vec<std::sync::RwLock<Slot>>,
    /// Reads a square by its object id, None where it can't be had; none where every square was given.
    load: Option<LoadSquare>,
    /// The squares held now, oldest read first, and their bytes.
    held: Mutex<(std::collections::VecDeque<usize>, usize)>,
    /// The most bytes of squares held at once; the oldest read are let go past it.
    cap: usize,
    /// The posts' spacing, worked out from the first square read.
    post_m: std::sync::OnceLock<Option<f64>>,
    /// Each square's block maxima (`c2_route::dem::Maxima`), read once and kept: 3.4 KB a square.
    maxima: Vec<std::sync::OnceLock<Option<Arc<Maxima>>>>,
    /// Reads a square's maxima as the node made them (`maxima::run`); where it has none, they are made from the posts.
    load_maxima: Option<LoadMaxima>,
    /// The tiles by their square, at the size of the first: a point is looked up, not searched for.
    size: f64,
    by_square: HashMap<(i64, i64), Vec<usize>>,
    /// Every tile that size: none need searching for.
    uniform: bool,
}

/// A square of a `HeldGround`.
enum Slot {
    /// Not read yet, or let go.
    Unread,
    Held(Arc<Square>),
    /// Not to be had: not held, or its object is bad.
    Missing,
}

type LoadSquare = Box<dyn Fn(&str) -> Option<Arc<Square>> + Send + Sync>;
type LoadMaxima = Box<dyn Fn(&str) -> Option<Maxima> + Send + Sync>;

/// The most a `HeldGround` holds of its squares at once: an eighth of the machine's memory (a quarter of the planner
/// process's limit), 2 GB on 16 GB, some 470 GLO-30 squares. A band of the raster across a 2,000 km box reads under
/// 300 of them.
fn ground_cap() -> usize {
    static CAP: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *CAP.get_or_init(|| (crate::planner::machine_mb().unwrap_or(8192) as usize / 8) << 20)
}


/// The heights of terrain squares, with their index, kept for the planner: about 4.3 MB a GLO-30 square.
const SQUARE_CACHE_BYTES: usize = 3 << 30;

type SquareCache = Mutex<HashMap<String, (Arc<Square>, u64)>>;

fn squares_cache() -> &'static SquareCache {
    static C: std::sync::OnceLock<SquareCache> = std::sync::OnceLock::new();
    C.get_or_init(Default::default)
}

/// A terrain square's heights and index: held here, or fetched from a peer while the link allows. Only `elev` is
/// kept; the error map and masks are read when asked for (`terrain_at`).
pub async fn square(node: &Node, id: &str) -> Option<Arc<Square>> {
    static USE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = USE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if let Some((s, used)) = squares_cache().lock().expect("square cache").get_mut(id) {
        *used = n;
        return Some(s.clone());
    }
    let (_, bytes) = node.object(id).await?;
    let s = Arc::new(tokio::task::spawn_blocking(move || decode_square(&bytes)).await.ok()??);
    let mut c = squares_cache().lock().expect("square cache");
    let mut held: usize = c.values().map(|(s, _)| s.bytes()).sum();
    while held + s.bytes() > SQUARE_CACHE_BYTES
        && let Some(oldest) = c.iter().min_by_key(|(_, (_, u))| *u).map(|(k, _)| k.clone())
    {
        held -= c.remove(&oldest).map_or(0, |(s, _)| s.bytes());
    }
    c.insert(id.to_string(), (s.clone(), n));
    Some(s)
}

impl HeldGround {
    /// Over these squares, every one held from the start (the examples, from a store).
    pub fn new(tiles: Vec<(WeatherTile, Arc<Square>)>) -> HeldGround {
        let (tiles, squares): (Vec<WeatherTile>, Vec<Arc<Square>>) = tiles.into_iter().unzip();
        let mut g = HeldGround::over(tiles, None, usize::MAX);
        g.slots = squares.into_iter().map(|s| std::sync::RwLock::new(Slot::Held(s))).collect();
        g
    }

    /// Over these tiles, each square read with `load` the first time it is asked for, at most `cap` bytes of them
    /// held at once.
    pub fn lazy(tiles: Vec<WeatherTile>, load: impl Fn(&str) -> Option<Arc<Square>> + Send + Sync + 'static, cap: usize) -> HeldGround {
        HeldGround::over(tiles, Some(Box::new(load)), cap)
    }

    fn over(tiles: Vec<WeatherTile>, load: Option<LoadSquare>, cap: usize) -> HeldGround {
        let size = tiles.first().map_or(0.0, |t| t.size_deg);
        let mut by_square: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
        let mut uniform = true;
        for (k, t) in tiles.iter().enumerate() {
            if (t.size_deg - size).abs() < 1e-9 {
                by_square.entry(square_key(t.lat0 + size / 2.0, t.lon0 + size / 2.0, size)).or_default().push(k);
            } else {
                uniform = false;
            }
        }
        let slots = tiles.iter().map(|_| std::sync::RwLock::new(Slot::Unread)).collect();
        let maxima = tiles.iter().map(|_| std::sync::OnceLock::new()).collect();
        HeldGround {
            tiles,
            slots,
            load,
            held: Default::default(),
            cap,
            post_m: Default::default(),
            maxima,
            load_maxima: None,
            size,
            by_square,
            uniform,
        }
    }

    /// Reading each square's block maxima with `load` first, made from its posts only where it gives none.
    pub fn with_maxima(mut self, load: impl Fn(&str) -> Option<Maxima> + Send + Sync + 'static) -> HeldGround {
        self.load_maxima = Some(Box::new(load));
        self
    }

    /// Tile `k`'s block maxima: as the node made them, else from its posts; None where neither can be had.
    fn maxima_of(&self, k: usize) -> Option<Arc<Maxima>> {
        self.maxima[k]
            .get_or_init(|| {
                let made = self.load_maxima.as_ref().and_then(|f| f(&self.tiles[k].object_id));
                made.or_else(|| self.with(k, |sq| sq.maxima(MAXIMA_BLOCK))).map(Arc::new)
            })
            .clone()
    }

    /// The highest of what `f` says of each square a box meets; None if any part of it isn't held.
    fn highest_over(&self, south: f64, north: f64, west: f64, east: f64, f: impl Fn(usize) -> Highest) -> Option<f64> {
        if !self.uniform || self.size <= 0.0 {
            return None;
        }
        let size = self.size;
        // A box ending on a square's edge needs only the square below it: its edge row is the square's own.
        let (i0, i1) = (((south + 90.0) / size).floor() as i64, ((north + 90.0) / size - 1e-9).floor() as i64);
        let (j0, j1) = (((west + 180.0) / size).floor() as i64, ((east + 180.0) / size - 1e-9).floor() as i64);
        let per_turn = (360.0 / size).round() as i64;
        let mut best = f32::NEG_INFINITY;
        for i in i0..=i1 {
            for j in j0..=j1 {
                let ks = self.by_square.get(&(i, j.rem_euclid(per_turn)))?;
                let mut found = false;
                for &k in ks {
                    match f(k) {
                        Highest::Max(v) => {
                            best = best.max(v);
                            found = true;
                        }
                        Highest::Missing => return None,
                        Highest::Outside => {}
                    }
                }
                if !found {
                    return None;
                }
            }
        }
        best.is_finite().then_some(f64::from(best))
    }

    /// `f` of tile `k`'s square, read first if it isn't held; None where it can't be had.
    fn with<R>(&self, k: usize, f: impl FnOnce(&Square) -> R) -> Option<R> {
        {
            let slot = self.slots[k].read().expect("a square");
            match &*slot {
                Slot::Held(s) => return Some(f(s)),
                Slot::Missing => return None,
                Slot::Unread => {}
            }
        }
        let load = self.load.as_ref()?;
        let mut slot = self.slots[k].write().expect("a square");
        // Another reader may have read it while this one waited.
        let mut read = 0;
        if matches!(*slot, Slot::Unread) {
            *slot = match load(&self.tiles[k].object_id) {
                Some(s) => {
                    read = s.bytes();
                    Slot::Held(s)
                }
                None => Slot::Missing,
            };
        }
        let out = match &*slot {
            Slot::Held(s) => Some(f(s)),
            _ => None,
        };
        drop(slot);
        if read > 0 {
            self.keep(k, read);
        }
        out
    }

    /// Counts square `k`, just read, and lets go of the oldest read past the cap (never `k`).
    fn keep(&self, k: usize, bytes: usize) {
        let mut held = self.held.lock().expect("held squares");
        held.0.push_back(k);
        held.1 += bytes;
        while held.1 > self.cap && held.0.len() > 1 {
            let Some(old) = held.0.pop_front() else { break };
            // Taken only while no reader is in it; a reader holds no other lock, so this waits on none.
            let mut slot = self.slots[old].write().expect("a square");
            if let Slot::Held(s) = &*slot {
                held.1 -= s.bytes();
                *slot = Slot::Unread;
            }
        }
    }

    /// The bytes of squares held now.
    pub fn held_bytes(&self) -> usize {
        self.held.lock().expect("held squares").1
    }
}

fn square_key(lat: f64, lon: f64, size: f64) -> (i64, i64) {
    (((lat + 90.0) / size).floor() as i64, ((c2_wx::wrap_lon(lon) + 180.0) / size).floor() as i64)
}

impl c2_route::compile::Ground for HeldGround {
    fn ground_msl(&self, at: c2_route::geo::LatLon) -> Option<f64> {
        if self.size > 0.0 {
            let found = self
                .by_square
                .get(&square_key(at.lat, at.lon, self.size))
                .and_then(|ks| ks.iter().find_map(|&k| self.with(k, |sq| sq.ground(at.lat, at.lon)).flatten()));
            if found.is_some() || self.uniform {
                return found;
            }
        }
        // Squares of another size.
        (0..self.tiles.len())
            .filter(|&k| in_square(&self.tiles[k], at.lat, at.lon))
            .find_map(|k| self.with(k, |sq| sq.ground(at.lat, at.lon)).flatten())
    }

    /// The posts' spacing in latitude: a cell is never smaller than the posts are apart. Every square of a terrain
    /// source has its source's (GLO-30's 1″), so it is read from the first square that can be had.
    fn post_spacing_m(&self) -> Option<f64> {
        *self.post_m.get_or_init(|| (0..self.tiles.len()).find_map(|k| self.maxima_of(k).map(|m| m.post_m())))
    }

    /// The highest post over the box, from every square it meets; None if any part of it isn't held.
    fn highest_in(&self, south: f64, north: f64, west: f64, east: f64) -> Option<f64> {
        // A square that can't be had is no part of the box held.
        self.highest_over(south, north, west, east, |k| {
            self.with(k, |sq| sq.highest_in(south, north, west, east)).unwrap_or(Highest::Outside)
        })
    }

    /// Blocks of `MAXIMA_BLOCK` posts.
    fn block_m(&self) -> Option<f64> {
        self.post_spacing_m().map(|p| p * MAXIMA_BLOCK as f64)
    }

    /// From each square's block maxima, its posts not read where the node made them.
    fn highest_round(&self, south: f64, north: f64, west: f64, east: f64) -> Option<f64> {
        self.highest_over(south, north, west, east, |k| {
            self.maxima_of(k).map_or(Highest::Outside, |m| m.highest_round(south, north, west, east))
        })
    }

    /// Whether any tile held meets the box of latitude and longitude round the disc (a degree of latitude at least
    /// 110,574 m, of longitude its cosine at the disc's farthest latitude from the equator); near a pole, always.
    fn may_hold(&self, at: c2_route::geo::LatLon, radius_m: f64) -> bool {
        let dlat = radius_m / 110_574.0 + 1e-6;
        let far = at.lat.abs() + dlat;
        if far >= 89.0 {
            return !self.tiles.is_empty();
        }
        let dlon = radius_m / (111_319.0 * far.to_radians().cos()) + 1e-6;
        if dlon >= 180.0 {
            return !self.tiles.is_empty();
        }
        let west = c2_wx::wrap_lon(at.lon - dlon);
        self.tiles.iter().any(|t| {
            let lat = t.lat0 <= at.lat + dlat && t.lat0 + t.size_deg >= at.lat - dlat;
            let lon0 = c2_wx::wrap_lon(t.lon0);
            let lon = (lon0 - west).rem_euclid(360.0) <= 2.0 * dlon || (west - lon0).rem_euclid(360.0) <= t.size_deg;
            lat && lon
        })
    }
}

/// The ground held over `disc`, and a generation that changes when what is held there does.
pub async fn held_ground(node: &Node, disc: Disc) -> (HeldGround, u64) {
    use std::hash::{Hash, Hasher};
    let mut tiles = Vec::new();
    let mut ids: Vec<String> = Vec::new();
    // The squares the disc touches, worked out once a square size rather than once a tile held.
    let mut touched: HashMap<u64, Vec<(f64, f64)>> = HashMap::new();
    for t in terrain_tiles(node).await {
        let same = |(la, lo): &(f64, f64)| (la - t.lat0).abs() < 1e-6 && (lo - c2_wx::wrap_lon(t.lon0)).abs() < 1e-6;
        let sq = touched.entry(t.size_deg.to_bits()).or_insert_with(|| squares(&[disc], t.size_deg, usize::MAX));
        if !sq.iter().any(same) {
            continue;
        }
        // Held here, or fetched from a peer while the link allows; read into memory only when asked for.
        if held_here(node, &t.object_id).await || node.object(&t.object_id).await.is_some() {
            ids.push(t.object_id.clone());
            tiles.push(t);
        }
    }
    ids.sort();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    ids.hash(&mut h);
    let (shared, runtime) = (node.shared(), tokio::runtime::Handle::current());
    let load = move |id: &str| {
        if let Some((s, _)) = squares_cache().lock().expect("square cache").get(id) {
            return Some(s.clone());
        }
        let (_, bytes) = block_on(&runtime, shared.as_ref()?.object(id))?;
        decode_square(&bytes).map(Arc::new)
    };
    let (shared, runtime) = (node.shared(), tokio::runtime::Handle::current());
    let maxima = move |id: &str| Maxima::decode(&block_on(&runtime, maxima_held(shared.as_ref()?, id))?);
    (HeldGround::lazy(tiles, load, ground_cap()).with_maxima(maxima), h.finish())
}

/// A square's block maxima as this node made them (`maxima::run`), or the node its planner process reads.
async fn maxima_held(node: &Node, id: &str) -> Option<Vec<u8>> {
    if let Some(b) = node.state.lock().await.db.maxima(id) {
        return Some(b);
    }
    node.objects_from.get()?.lock().expect("objects from").maxima(id)
}

/// Whether the object is in this node's database, or the one its planner process reads.
async fn held_here(node: &Node, id: &str) -> bool {
    if node.state.lock().await.db.has_object(id).unwrap_or(false) {
        return true;
    }
    node.objects_from.get().is_some_and(|db| db.lock().expect("objects from").has_object(id).unwrap_or(false))
}

/// A terrain square's heights and index from its object: only `elev` is kept.
pub fn decode_square(bytes: &[u8]) -> Option<Square> {
    let mut t = Tile::decode(bytes).ok()?;
    let i = t.fields.iter().position(|f| f.name == "elev")?;
    let elev = t.fields.swap_remove(i).values;
    Some(Square::new(t.lat0, t.lon0, t.dlat, t.dlon, t.nlat, t.nlon, elev))
}

/// `f` run to its end from code that can't wait (a square read by the raster on one of its threads, or inside a
/// blocking task): on a runtime's worker it gives up the worker while it waits.
fn block_on<F: std::future::Future>(runtime: &tokio::runtime::Handle, f: F) -> F::Output {
    match tokio::runtime::Handle::try_current().map(|h| h.runtime_flavor()) {
        Ok(tokio::runtime::RuntimeFlavor::MultiThread) => tokio::task::block_in_place(|| runtime.block_on(f)),
        _ => runtime.block_on(f),
    }
}

/// The forecast held over a disk for a span of hours, decoded, for work that reads it point by point without
/// waiting (the reach, the divert table, the planner's compile): one model, GFS where held, else the first held.
/// Each sample is read afresh: the planner asks hundreds of thousands, almost none twice.
pub struct HeldWeather {
    model: String,
    run_ms: i64,
    fine: c2_wx::Tiles,
    overview: c2_wx::Tiles,
}

/// The fields the planner reads, in `Held`'s order: wind, temperature, the surface gust and the model's ground,
/// icing, turbulence and rain.
const HELD: [&str; 8] = ["u", "v", "t", "gust", "orog", "ice", "edr", "prate"];
/// One sample of `HELD`, NaN where not given.
type Held = [f64; 8];
const U: usize = 0;
const V: usize = 1;
const T: usize = 2;
const GUST: usize = 3;
const OROG: usize = 4;
const ICE: usize = 5;
const EDR: usize = 6;
const PRATE: usize = 7;

/// Height over the model's ground within which its surface gust is taken to apply, metres.
pub const GUST_LAYER_M: f64 = 300.0;

impl HeldWeather {
    pub fn is_empty(&self) -> bool {
        self.fine.is_empty() && self.overview.is_empty()
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    fn sample(&self, lat: f64, lon: f64, alt: f64, t_ms: i64) -> Option<Held> {
        [&self.fine, &self.overview].iter().find_map(|t| t.fields(&self.model, &HELD, lat, lon, alt, t_ms))
    }
}

fn field(v: &Held, k: usize) -> Option<f64> {
    Some(v[k]).filter(|x| x.is_finite())
}

impl c2_route::reach::Winds for HeldWeather {
    fn aloft(&self, at: c2_route::geo::LatLon, alt_m: f64, t_ms: i64) -> Option<c2_route::reach::Aloft> {
        let v = self.sample(at.lat, at.lon, alt_m, t_ms)?;
        let near_ground = field(&v, OROG).is_none_or(|g| alt_m - g <= GUST_LAYER_M);
        Some(c2_route::reach::Aloft {
            wind: c2_route::perf::Wind { east_mps: field(&v, U)?, north_mps: field(&v, V)? },
            temp_c: field(&v, T).map(|k| k - 273.15),
            gust_mps: field(&v, GUST).filter(|_| near_ground),
        })
    }

    /// The wind and temperature alone: three fields read, not eight.
    fn wind_and_temp(&self, at: c2_route::geo::LatLon, alt_m: f64, t_ms: i64) -> Option<c2_route::reach::Aloft> {
        let v = [&self.fine, &self.overview].iter().find_map(|t| t.fields(&self.model, &["u", "v", "t"], at.lat, at.lon, alt_m, t_ms))?;
        let f = |k: usize| Some(v[k]).filter(|x| x.is_finite());
        Some(c2_route::reach::Aloft {
            wind: c2_route::perf::Wind { east_mps: f(0)?, north_mps: f(1)? },
            temp_c: f(2).map(|k| k - 273.15),
            gust_mps: None,
        })
    }
}

impl c2_route::compile::Weather for HeldWeather {
    fn at(&self, at: c2_route::geo::LatLon, alt_msl: f64, t_ms: i64) -> Option<c2_route::compile::Wx> {
        let v = self.sample(at.lat, at.lon, alt_msl, t_ms)?;
        let near_ground = field(&v, OROG).is_none_or(|g| alt_msl - g <= GUST_LAYER_M);
        Some(c2_route::compile::Wx {
            wind_mps: field(&v, U)?.hypot(field(&v, V)?),
            gust_mps: field(&v, GUST).filter(|_| near_ground),
            icing: field(&v, ICE).map_or(0, |i| i.round().clamp(0.0, 3.0) as u8),
            edr: field(&v, EDR).unwrap_or(f64::NAN),
            precip_mm_h: field(&v, PRATE).unwrap_or(0.0),
        })
    }
}

/// The forecast held over `disc` from `from_ms` to `to_ms`.
pub async fn held_weather(node: &Node, disc: Disc, from_ms: i64, to_ms: i64) -> HeldWeather {
    let sources = models(node).await;
    let run = sources
        .iter()
        .filter_map(|s| s.weather.as_ref())
        .find(|w| w.model == "GFS")
        .or_else(|| sources.iter().filter_map(|s| s.weather.as_ref()).next());
    match run {
        Some(run) => held_run(node, run, disc, from_ms, to_ms).await,
        None => HeldWeather::empty(),
    }
}

/// Every model held over `disc` from `from_ms` to `to_ms`, GFS first, each with its run (the route check prices
/// them together). Those with nothing over the disc are left out.
pub async fn held_models(node: &Node, disc: Disc, from_ms: i64, to_ms: i64) -> Vec<HeldWeather> {
    let mut runs: Vec<_> = models(node).await.into_iter().filter_map(|s| s.weather).collect();
    runs.sort_by_key(|w| (w.model != "GFS", w.model.clone()));
    let mut out = Vec::new();
    for run in &runs {
        let h = held_run(node, run, disc, from_ms, to_ms).await;
        if !h.is_empty() {
            out.push(h);
        }
    }
    out
}

impl HeldWeather {
    fn empty() -> HeldWeather {
        HeldWeather { model: String::new(), run_ms: 0, fine: c2_wx::Tiles::new(), overview: c2_wx::Tiles::new() }
    }

    /// When its run is from, ms since the epoch.
    pub fn run_ms(&self) -> i64 {
        self.run_ms
    }
}

async fn held_run(node: &Node, run: &crate::pb::WeatherRun, disc: Disc, from_ms: i64, to_ms: i64) -> HeldWeather {
    let mut out = HeldWeather::empty();
    out.model = run.model.clone();
    let run_ms = run.run_time.as_ref().map_or(0, ms);
    out.run_ms = run_ms;
    let (h0, h1) = ((from_ms - run_ms) as f64 / 3_600_000.0, (to_ms - run_ms) as f64 / 3_600_000.0);
    // The squares the disc touches, worked out once a square size rather than once a tile held.
    let mut touched: HashMap<u64, Vec<(f64, f64)>> = HashMap::new();
    for t in &run.tiles {
        touched.entry(t.size_deg.to_bits()).or_insert_with(|| squares(&[disc], t.size_deg, usize::MAX));
    }
    let over = |t: &&WeatherTile| {
        let sq = &touched[&t.size_deg.to_bits()];
        sq.iter().any(|(la, lo)| (la - t.lat0).abs() < 1e-6 && (lo - c2_wx::wrap_lon(t.lon0)).abs() < 1e-6)
            && f64::from(t.first_hour) <= h1.ceil() + 6.0
            && f64::from(t.last_hour) >= h0.floor() - 6.0
    };
    for t in run.tiles.iter().filter(over) {
        if let Some(tile) = tile(node, &t.object_id).await {
            if t.overview { out.overview.add(tile) } else { out.fine.add(tile) }
        }
    }
    out
}

async fn ground(node: &Node, squares: &[WeatherTile], lat: f64, lon: f64, along_m: f64) -> TerrainSample {
    let mut out = TerrainSample { at: Some(LatLon { lat_deg: lat, lon_deg: lon }), along_m, ..Default::default() };
    for t in squares.iter().filter(|t| in_square(t, lat, lon)) {
        // The same posts and the same reading between them as the planner's (`HeldGround`).
        if let Some(sq) = square(node, &t.object_id).await
            && let Some(h) = sq.ground(lat, lon)
        {
            out.elevation_m = h;
            out.held = true;
            if let Some((i, j, ty, tx)) = sq.cell(lat, lon)
                && let Some(full) = tile(node, &t.object_id).await
            {
                glo30_codes(&mut out, &full, i, j, ty, tx);
            }
            break;
        }
    }
    out
}

/// GLO-30's height error and codes round the posts `Square::ground` read (south-west post `i`, `j`), as published:
/// the error the largest of the four, the codes the nearest post's. A square without them (Terrarium) leaves 0.
fn glo30_codes(out: &mut TerrainSample, t: &Tile, i: usize, j: usize, ty: f64, tx: f64) {
    let at = |name: &str, i: usize, j: usize| {
        t.fields.iter().find(|f| f.name == name).and_then(|f| f.values.get(i * t.nlon + j).copied()).filter(|v| !v.is_nan())
    };
    let four = [(i, j), (i, j + 1), (i + 1, j), (i + 1, j + 1)];
    out.elevation_err_m = four.iter().filter_map(|&(a, b)| at("elev_err", a, b)).fold(0.0, |m, e| m.max(f64::from(e)));
    let near = (i + usize::from(ty >= 0.5), j + usize::from(tx >= 0.5));
    let code = |name: &str| at(name, near.0, near.1).map_or(0, |v| v as u32);
    out.edit_code = code("edm");
    out.fill_code = code("flm");
    out.water_code = code("wbm");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A long route's terrain read lazily, its squares let go past a cap of three: the same raster as with every
    /// square held, and never more than the cap held (and the square being read).
    #[test]
    fn squares_read_when_asked_and_let_go_give_the_same_terrain() {
        use c2_route::compile::terrain::Raster;
        use c2_route::geo::{Frame, LatLon, Sd};
        use c2_route::shape::Bbox;
        // 0.25° squares of 101 × 101 posts, the heights a function of where a post is, so neighbours agree.
        let (n, sp) = (101usize, 0.25 / 100.0);
        let height = move |lat: f64, lon: f64| (500.0 + 400.0 * (lat * 37.0).sin() * (lon * 23.0).cos()) as f32;
        let make = move |lat0: f64, lon0: f64| {
            let elev = (0..n * n).map(|k| height(lat0 + (k / n) as f64 * sp, lon0 + (k % n) as f64 * sp)).collect();
            Arc::new(Square::new(lat0, lon0, sp, sp, n, n, elev))
        };
        let mut tiles = Vec::new();
        for i in 0..4 {
            for j in 0..7 {
                let (lat0, lon0) = (31.0 + i as f64 * 0.25, -8.0 + j as f64 * 0.25);
                // One square not to be had.
                let id = if (i, j) == (2, 3) { "missing".to_string() } else { format!("{lat0},{lon0}") };
                tiles.push(WeatherTile { lat0, lon0, size_deg: 0.25, object_id: id, ..Default::default() });
            }
        }
        let all = HeldGround::new(
            tiles.iter().filter(|t| t.object_id != "missing").map(|t| (t.clone(), make(t.lat0, t.lon0))).collect(),
        );
        let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let one = make(31.0, -8.0).bytes();
        let lazy = HeldGround::lazy(
            tiles,
            {
                let reads = reads.clone();
                move |id: &str| {
                    reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let (lat0, lon0) = id.split_once(',')?;
                    Some(make(lat0.parse().ok()?, lon0.parse().ok()?))
                }
            },
            3 * one,
        );
        let frame = Frame::new(LatLon::new(31.3, -7.95), LatLon::new(31.8, -6.3));
        let area = Bbox { s0: 0.0, d0: -15_000.0, s1: frame.length, d1: 15_000.0 };
        let a = Raster::build(&frame, area, &all, 300.0, 150.0, 1_000.0, 0.0);
        let b = Raster::build(&frame, area, &lazy, 300.0, 150.0, 1_000.0, 0.0);
        assert!(lazy.held_bytes() <= 3 * one, "{} bytes held", lazy.held_bytes());
        assert!(reads.load(std::sync::atomic::Ordering::Relaxed) >= 20, "every square read at least once");
        assert_eq!((a.nx, a.ny, a.cell), (b.nx, b.ny, b.cell));
        let (mut held, mut gaps) = (0, 0);
        for y in 0..a.ny {
            for x in 0..a.nx {
                let p = Sd::new(a.s0 + (x as f64 + 0.5) * a.cell, a.d0 + (y as f64 + 0.5) * a.cell);
                assert_eq!(a.floor(p).map(f64::to_bits), b.floor(p).map(f64::to_bits), "the floor at {x},{y}");
                assert_eq!(a.ground(p).map(f64::to_bits), b.ground(p).map(f64::to_bits), "the ground at {x},{y}");
                if a.ground(p).is_some() { held += 1 } else { gaps += 1 }
            }
        }
        assert!(held > 1000 && gaps > 0, "{held} held, {gaps} not (the missing square)");
    }

    #[test]
    fn a_path_is_sampled_at_its_spacing_with_height_and_time_between_its_ends() {
        let a = Point4 { lat_deg: 31.0, lon_deg: -8.0, alt_m: 100.0, time_ms: 0 };
        let b = Point4 { lat_deg: 31.0, lon_deg: -7.9, alt_m: 300.0, time_ms: 1_000_000 };
        let pts = along(&[a, b], 1_000.0, 999);
        // 0.1° of longitude at 31° N is 9.55 km on WGS-84: ten legs of 955 m, the middle point halfway.
        assert_eq!(pts.len(), 11);
        let (mid, d) = pts[5];
        assert!((mid.alt_m - 200.0).abs() < 1e-9 && mid.time_ms == 500_000);
        let half = geodesic_m(a.lat_deg, a.lon_deg, b.lat_deg, b.lon_deg) / 2.0;
        assert!((half - 4_775.0).abs() < 5.0 && (d - half).abs() < 1.0, "{d} {half}");
        assert_eq!(along(&[a, b], 0.0, 999).len(), 2, "the points only");
        assert_eq!(along(&[a, b], 1.0, 50).len(), 50, "capped");
    }

    #[test]
    fn squares_nearest_first_and_only_those_a_disk_touches() {
        let s = squares(&[Disc { lat: 31.05, lon: -7.9, r_m: 30_000.0 }], 0.25, 999);
        assert_eq!(s[0], (31.0, -8.0), "its own square first");
        // 30 km is 0.27° of latitude and 0.315° of longitude at 31° N.
        assert!(s.contains(&(30.75, -8.0)) && s.contains(&(31.25, -8.0)));
        assert!(!s.contains(&(31.5, -8.0)), "0.45° north is 50 km");
        assert!(s.len() < 16, "{}", s.len());
        assert_eq!(squares(&[Disc { lat: 31.05, lon: -7.9, r_m: 30_000.0 }], 0.25, 1), vec![(31.0, -8.0)]);
    }

    #[test]
    fn the_block_holding_now_comes_before_later_ones_and_terrain_before_both() {
        let run_ms = 0;
        let tile = |first: u32, last: u32, id: &str| WeatherTile { lat0: 30.0, lon0: -10.0, size_deg: 5.0, first_hour: first, last_hour: last, object_id: id.into(), bytes: 10, overview: false };
        let s = Source {
            weather: Some(crate::pb::WeatherRun { run_time: Some(timestamp(run_ms)), tiles: vec![tile(0, 5, "past"), tile(12, 17, "later"), tile(6, 11, "now")], ..Default::default() }),
            terrain: Some(crate::pb::TerrainSet { tiles: vec![WeatherTile { lat0: 31.0, lon0: -8.0, size_deg: 0.25, object_id: "ground".into(), ..Default::default() }], ..Default::default() }),
            ..Default::default()
        };
        let mut w = wants_of("src-x", &s, &[(30.0, -10.0)], &[(31.0, -8.0)], 7 * 3_600_000, None);
        w.sort_by_key(|w| w.order);
        let ids: Vec<&str> = w.iter().map(|w| w.id.as_str()).collect();
        assert_eq!(ids, ["ground", "now", "later", "past"]);
        // A square not over any area isn't wanted.
        assert!(wants_of("src-x", &s, &[(35.0, -10.0)], &[], 0, None).is_empty());
    }
}
