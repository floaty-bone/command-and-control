//! One fetcher at a time for each source (WEATHER_PLAN.md step 3). Any node with internet may be given the source
//! files (`--sources`), not only a gateway, and each source is fetched by one of them at a time: the source's own
//! entity says who fetches it (`Source.fetcher`) and until when (`Source.lease_until`). A node stands by while a
//! node with a lower id holds a live lease, and takes over once it lapses, carrying on from what the last fetcher
//! published (its tiles and snapshots are objects any node can fetch). Two fetchers after a mesh split both fetch;
//! once healed, the higher id yields at its next pass.
//!
//! By rank first (MESH_DATA_PLAN.md step 6): a store or gateway is rank 0, an operator node standing by rank 1, so a
//! laptop fetches only while no store is heard, and yields when one is back; the id breaks a tie.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::node::Node;
use crate::sources::{ms, publish, source_entity_id};

/// How long a lease lasts without being renewed; `C2_LEASE_S` shortens it for a check.
pub fn lease() -> Duration {
    std::env::var("C2_LEASE_S")
        .ok()
        .and_then(|s| s.parse().ok())
        .map_or(Duration::from_secs(180), Duration::from_secs)
}

/// How often a fetcher renews its lease: three times a lease.
fn renew_every() -> Duration {
    lease() / 3
}

/// How long after starting a node first looks for another fetcher, so it has heard the mesh.
const SETTLE: Duration = Duration::from_secs(10);

static RANK: AtomicU32 = AtomicU32::new(0);
/// For each source this node took over as a standby, when the lease it took over ended.
static SINCE: Mutex<Option<HashMap<String, i64>>> = Mutex::new(None);
/// The sources this node runs a fetcher for, by id.
static RUNS: Mutex<std::collections::BTreeSet<String>> = Mutex::new(std::collections::BTreeSet::new());

/// The sources this node runs, by name: those it fetches now (holding a live lease) and those it stands by for
/// (MESH_DATA_PLAN.md step 6).
pub async fn fetching_and_standby(node: &Node) -> (Vec<String>, Vec<String>) {
    let runs: Vec<String> = RUNS.lock().expect("runs").iter().cloned().collect();
    let st = node.state.lock().await;
    let now = Node::now_ms();
    let (mut fetching, mut standby) = (Vec::new(), Vec::new());
    for id in runs {
        let Some(s) = st.store.get(&source_entity_id(&id)).and_then(|e| e.source) else { continue };
        let name = if s.name.is_empty() { id.clone() } else { s.name.clone() };
        if s.fetcher == node.node_id && s.lease_until.as_ref().map_or(0, ms) > now {
            fetching.push(name);
        } else {
            standby.push(name);
        }
    }
    (fetching, standby)
}

/// This node's rank as a fetcher: 0 a store or gateway, 1 an operator node standing by.
pub fn set_rank(rank: u32) {
    RANK.store(rank, Ordering::Relaxed);
}

pub fn rank() -> u32 {
    RANK.load(Ordering::Relaxed)
}

/// When the lease this node took the source over from ended, if it took it over as a standby.
pub fn standby_since(id: &str) -> Option<i64> {
    SINCE.lock().expect("since").as_ref()?.get(id).copied()
}

/// The node whose live lease this node yields to, if any: one at a lower (rank, id) than its own.
pub async fn yields_to(node: &Node, id: &str) -> Option<String> {
    let st = node.state.lock().await;
    let s = st.store.get(&source_entity_id(id))?.source?;
    yields((rank(), &node.node_id), (s.fetch_rank, &s.fetcher), s.lease_until.as_ref().map_or(0, ms), Node::now_ms())
}

fn yields(me: (u32, &str), fetcher: (u32, &str), lease_until_ms: i64, now_ms: i64) -> Option<String> {
    (!fetcher.1.is_empty() && fetcher.1 != me.1 && lease_until_ms > now_ms && fetcher < me).then(|| fetcher.1.to_string())
}

/// On taking a source over: a standby notes when the lease of the store it replaces ended (none heard: unknown).
async fn note_since(node: &Node, id: &str) {
    let held = {
        let st = node.state.lock().await;
        st.store.get(&source_entity_id(id)).and_then(|e| e.source)
    };
    let mut since = SINCE.lock().expect("since");
    let map = since.get_or_insert_with(HashMap::new);
    match held {
        _ if rank() == 0 => {
            map.remove(id);
        }
        Some(s) if s.fetcher != node.node_id && s.fetch_rank < rank() => {
            map.insert(id.to_string(), s.lease_until.as_ref().map_or(0, ms));
            // Taking a store's place: it extends a lease only once a fetch since has reached the internet.
            crate::sources::http::unknown();
        }
        _ => {}
    }
}

/// Waits until this node may fetch the source: at once, unless another node holds it.
pub async fn turn(node: &Node, id: &str) {
    static STARTED: std::sync::OnceLock<tokio::time::Instant> = std::sync::OnceLock::new();
    RUNS.lock().expect("runs").insert(id.to_string());
    let started = *STARTED.get_or_init(tokio::time::Instant::now);
    tokio::time::sleep_until(started + SETTLE).await;
    let mut said = false;
    while let Some(other) = yields_to(node, id).await {
        if !said {
            tracing::info!(source = id, fetcher = other, "another node fetches this source; standing by");
            said = true;
        }
        tokio::time::sleep(renew_every().min(Duration::from_secs(15))).await;
    }
    if said {
        tracing::info!(source = id, "the source's lease lapsed; fetching it from here");
    }
    note_since(node, id).await;
}

/// Keeps the lease while this node is the source's fetcher, republishing its entity before the lease lapses.
pub async fn renew(node: Arc<Node>, id: String) {
    let entity_id = source_entity_id(&id);
    loop {
        tokio::time::sleep(renew_every()).await;
        if yields_to(&node, &id).await.is_some() {
            continue;
        }
        let held = {
            let st = node.state.lock().await;
            st.store.published(&entity_id).map(|(_, e)| e.clone())
        };
        let Some(mut e) = held else { continue };
        // Only a lease this node holds, on a source it still serves (not a withdrawn one).
        if e.source.as_ref().is_none_or(|s| s.fetcher != node.node_id) || !e.no_expiry {
            continue;
        }
        e.provenance = None;
        publish(&node, e).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_node_yields_only_to_a_live_lease_held_by_a_lower_id() {
        assert_eq!(yields((0, "gw-2"), (0, "gw-1"), 2_000, 1_000), Some("gw-1".into()));
        assert_eq!(yields((0, "gw-2"), (0, "gw-1"), 1_000, 1_000), None, "lapsed");
        assert_eq!(yields((0, "gw-1"), (0, "gw-2"), 2_000, 1_000), None, "the lower id keeps fetching");
        assert_eq!(yields((0, "gw-1"), (0, "gw-1"), 2_000, 1_000), None, "its own");
        assert_eq!(yields((0, "gw-1"), (0, ""), 2_000, 1_000), None, "nobody");
    }

    /// MESH_DATA_PLAN.md step 6: a laptop standing by yields to a store whatever their ids, and a store never to it.
    #[test]
    fn rank_comes_before_the_id() {
        assert_eq!(yields((1, "a-ops"), (0, "z-store"), 2_000, 1_000), Some("z-store".into()), "a store back");
        assert_eq!(yields((0, "z-store"), (1, "a-ops"), 2_000, 1_000), None, "a store takes over");
        assert_eq!(yields((1, "ops-2"), (1, "ops-1"), 2_000, 1_000), Some("ops-1".into()), "two laptops: the lower id");
    }
}
