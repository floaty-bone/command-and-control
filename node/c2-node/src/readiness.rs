//! Ready for the order (MESH_DATA_PLAN.md step 1): how an asset stands with its data along an order's route, read only
//! from what the asset's own node holds, never from whether a store or gateway is up.
//!
//! For each **critical** source (`Source.critical`: terrain, later obstacles) its node holds: every square the route
//! needs (within `CORRIDOR_M` of the route, and round its end) held whole on this node, named by the edition in force
//! here, and not short for a failed check. A square the edition holds as known empty (all sea) counts as held. For each
//! forecast it holds: whether its run is within its tier's limit. Only critical sources decide readiness: an old
//! forecast is said, never more.
//!
//! An order given when its asset isn't ready asks the operator to confirm (`NOT_READY`, `CreateTask.confirm_not_ready`);
//! the route check (`checks.rs`) says the shortfall on the order until the data arrives.

use std::collections::{BTreeMap, BTreeSet};

use crate::node::Node;
use crate::onboard::{squares, Disc};
use crate::pb::{ReadyLine, ReadyState, Source, SourceTier, Template};
use crate::sources::ms;

/// The start of the refusal an operator may override: the browser offers "Give anyway" on it.
pub const NOT_READY: &str = "Not ready:";
/// How far either side of the route, and round its end, its critical data must be held, metres: wider than the
/// terrain clearance's radius, and room to re-plan round something met on the way.
pub const CORRIDOR_M: f64 = 10_000.0;
/// Every square a route needs is counted, never cut short (the user, 2026-11-14: no caps on what is held).
const MAX_SQUARES: usize = usize::MAX;

/// `--order-gate refuse`: an order short of its critical data is never given, confirmed or not.
static REFUSE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_refuse(on: bool) {
    REFUSE.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether an order short of its data may still be given: confirmed by a person, with the gate set to warn. An agent
/// never confirms one (it asks the operator; its changes are made as "<agent> for <operator>"), nor does a rule or a
/// team's lead. The node strips the confirmation from an agent's change and from an asset's node's command too.
pub fn may_give_anyway(role: crate::pb::ClientRole, owner: &str, confirmed: bool) -> bool {
    confirmed && role == crate::pb::ClientRole::Operator && !owner.contains(" for ") && !REFUSE.load(std::sync::atomic::Ordering::Relaxed)
}

/// How an asset stands with its data along a route.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Readiness {
    pub lines: Vec<ReadyLine>,
}

impl Readiness {
    /// Every critical source held whole along the route.
    pub fn ready(&self) -> bool {
        self.lines.iter().filter(|l| l.critical).all(|l| l.state == ReadyState::Ok as i32)
    }

    /// The shortfall in words: "Terrain heights 1,204 of 1,468 squares along the route (82%)".
    pub fn short(&self) -> String {
        self.lines
            .iter()
            .filter(|l| l.critical && l.state != ReadyState::Ok as i32)
            .map(short_line)
            .collect::<Vec<_>>()
            .join(" · ")
    }
}

fn short_line(l: &ReadyLine) -> String {
    let pct = 100 * u64::from(l.held) / u64::from(l.wanted.max(1));
    let what = format!("{} {} of {} squares along the route ({pct}%)", l.name, thousands(l.held), thousands(l.wanted));
    match ReadyState::try_from(l.state) {
        Ok(ReadyState::Bad) => format!("{what}, held squares failed their check"),
        Ok(ReadyState::Old) => format!("{} out of date", l.name),
        _ => what,
    }
}

fn thousands(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (k, c) in s.chars().enumerate() {
        if k > 0 && (s.len() - k) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The discs a route needs its critical data over: every `CORRIDOR_M` along it, and its end.
pub fn corridor(points: &[(f64, f64)]) -> Vec<Disc> {
    let mut out = Vec::new();
    for w in points.windows(2) {
        let ((la0, lo0), (la1, lo1)) = (w[0], w[1]);
        let d = crate::onboard::geodesic_m(la0, lo0, la1, lo1);
        let n = (d / CORRIDOR_M).ceil().max(1.0) as usize;
        for k in 0..n {
            let f = k as f64 / n as f64;
            out.push(Disc { lat: la0 + (la1 - la0) * f, lon: lo0 + (lo1 - lo0) * f, r_m: CORRIDOR_M });
        }
    }
    if let Some(&(lat, lon)) = points.last() {
        out.push(Disc { lat, lon, r_m: CORRIDOR_M });
    }
    out
}

/// How this node stands with its data along the route through `points` (lat, lon). Only an asset's own node can
/// say: it reads what this node holds.
pub async fn of_route(node: &Node, points: &[(f64, f64)]) -> Readiness {
    let need: BTreeSet<(i64, i64)> = squares(&corridor(points), crate::weather::terrain::SQUARE, MAX_SQUARES).into_iter().map(key).collect();
    let (sources, pinned) = {
        let st = node.state.lock().await;
        let role = crate::onboard::role_key(node);
        let sources: Vec<(String, Source)> = st
            .store
            .matching(|e| e.ontology.as_ref().is_some_and(|o| o.template == Template::Source as i32))
            .into_iter()
            .filter_map(|e| Some((e.entity_id.clone(), e.source?)))
            .filter(|(_, s)| s.onboard.iter().any(|r| r == role))
            .collect();
        let pinned: BTreeSet<String> = st.db.pinned().unwrap_or_default().into_iter().map(|(id, _, _)| id).collect();
        (sources, pinned)
    };
    let failed = node.scrub.lock().expect("scrub").failed.clone();
    let now = Node::now_ms();
    let mut lines = Vec::new();
    for (id, s) in &sources {
        if s.critical {
            lines.push(critical_line(node, id, s, &need, &pinned, failed.get(id).copied().unwrap_or(0), now).await);
        } else if let Some(run) = &s.weather {
            let made = run.run_time.as_ref().map_or(0, ms);
            let old = crate::sources::tier::Rules::of(s).is_some_and(|r| r.age_state(made, now) == crate::sources::tier::AgeState::Old);
            lines.push(ReadyLine {
                source_id: id.clone(),
                name: s.name.clone(),
                state: if old { ReadyState::Old } else { ReadyState::Ok } as i32,
                made_time: run.run_time,
                model: run.model.clone(),
                ..Default::default()
            });
        }
    }
    // Critical first, then by name, so the line reads the same every time.
    lines.sort_by(|a, b| b.critical.cmp(&a.critical).then(a.name.cmp(&b.name)));
    Readiness { lines }
}

fn key((lat, lon): (f64, f64)) -> (i64, i64) {
    ((lat * 1e4).round() as i64, (c2_wx::wrap_lon(lon) * 1e4).round() as i64)
}

/// One critical source along the route: its in-force edition's parts over the squares needed, held or not.
async fn critical_line(
    node: &Node,
    id: &str,
    s: &Source,
    need: &BTreeSet<(i64, i64)>,
    pinned: &BTreeSet<String>,
    failed: u32,
    now: i64,
) -> ReadyLine {
    let wanted = need.len() as u32;
    let line = |held: u32, state: ReadyState| ReadyLine {
        source_id: id.to_string(),
        name: s.name.clone(),
        held,
        wanted,
        state: state as i32,
        critical: true,
        made_time: s.fetched_time,
        ..Default::default()
    };
    // The node that makes it holds it all.
    if s.fetcher == node.node_id {
        return line(wanted, ReadyState::Ok);
    }
    let Some(edition) = crate::editions::in_force_here(node, id, s) else {
        return line(0, ReadyState::Short);
    };
    // Each needed square's part in the edition: its object, or "" for one known empty.
    let mut parts: BTreeMap<(i64, i64), String> = BTreeMap::new();
    for sheet in &edition.sheets {
        let touches = need.iter().any(|&(la, lo)| {
            let (la, lo) = (la as f64 / 1e4, lo as f64 / 1e4);
            la >= sheet.lat0 && la < sheet.lat0 + crate::editions::SHEET_DEG && lo >= sheet.lon0 && lo < sheet.lon0 + crate::editions::SHEET_DEG
        });
        if !touches {
            continue;
        }
        let Some(list) = crate::editions::sheet_list(node, &sheet.object_id).await else { continue };
        for p in &list.parts {
            let k = key((p.lat0, p.lon0));
            if need.contains(&k) {
                parts.insert(k, p.object_id.clone());
            }
        }
    }
    let held = need.iter().filter(|k| parts.get(k).is_some_and(|o| o.is_empty() || pinned.contains(o))).count() as u32;
    let ended = s.tier == SourceTier::Cycled as i32 && crate::editions::expired(&edition, now);
    let state = if ended {
        ReadyState::Old
    } else if held == wanted {
        ReadyState::Ok
    } else if failed > 0 {
        ReadyState::Bad
    } else {
        ReadyState::Short
    };
    let mut l = line(held, state);
    l.made_time = edition.made_time.or(s.fetched_time);
    l
}

/// The refusal an order gets when its asset isn't ready: `NOT_READY` and the shortfall, for the operator to confirm.
pub fn refusal(asset_name: &str, r: &Readiness) -> String {
    format!("{NOT_READY} {asset_name} · {}", r.short())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(critical: bool, held: u32, wanted: u32, state: ReadyState) -> ReadyLine {
        ReadyLine { name: "Terrain heights".into(), critical, held, wanted, state: state as i32, ..Default::default() }
    }

    #[test]
    fn only_critical_sources_decide() {
        let r = Readiness { lines: vec![line(true, 1468, 1468, ReadyState::Ok), line(false, 0, 0, ReadyState::Old)] };
        assert!(r.ready(), "an old forecast is said, never more");
        let r = Readiness { lines: vec![line(true, 1204, 1468, ReadyState::Short)] };
        assert!(!r.ready());
        assert_eq!(r.short(), "Terrain heights 1,204 of 1,468 squares along the route (82%)");
        assert_eq!(refusal("BRAVO-2", &r), "Not ready: BRAVO-2 · Terrain heights 1,204 of 1,468 squares along the route (82%)");
        let r = Readiness { lines: vec![line(true, 10, 12, ReadyState::Bad)] };
        assert!(r.short().ends_with("held squares failed their check"));
    }

    #[test]
    fn only_a_person_gives_an_order_anyway() {
        use crate::pb::ClientRole::{Agent, Operator, Workload};
        assert!(may_give_anyway(Operator, "ops-1/browser", true));
        assert!(!may_give_anyway(Operator, "ops-1/browser", false), "not confirmed");
        assert!(!may_give_anyway(Operator, "ops-1/agent for ops-1/browser", true), "an agent's change, made as the operator's");
        assert!(!may_give_anyway(Agent, "ops-1/agent", true));
        assert!(!may_give_anyway(Workload, "asset-1/rules", true));
        set_refuse(true);
        assert!(!may_give_anyway(Operator, "ops-1/browser", true), "--order-gate refuse");
        set_refuse(false);
    }

    #[test]
    fn the_corridor_follows_the_route_and_holds_its_end() {
        // 100 km due east at the equator: a disc every 10 km, and the end.
        let c = corridor(&[(0.0, 0.0), (0.0, 0.8983)]);
        assert_eq!(c.len(), 11);
        assert!(c.iter().all(|d| d.r_m == CORRIDOR_M));
        assert!((c.last().unwrap().lon - 0.8983).abs() < 1e-9);
        let need = squares(&c, 0.25, MAX_SQUARES);
        // Four squares along, and the row either side the 10 km reaches into.
        assert!(need.len() >= 4 && need.len() <= 15, "{need:?}");
    }
}
