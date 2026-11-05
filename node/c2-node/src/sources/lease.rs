//! One fetcher at a time for each source (WEATHER_PLAN.md step 3). Any node with internet may be given the source
//! files (`--sources`), not only a gateway, and each source is fetched by one of them at a time: the source's own
//! entity says who fetches it (`Source.fetcher`) and until when (`Source.lease_until`). A node stands by while a
//! node with a lower id holds a live lease, and takes over once it lapses, carrying on from what the last fetcher
//! published (its tiles and snapshots are objects any node can fetch). Two fetchers after a mesh split both fetch;
//! once healed, the higher id yields at its next pass.

use std::sync::Arc;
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

/// The node whose live lease this node yields to, if any: one with a lower id than its own.
pub async fn yields_to(node: &Node, id: &str) -> Option<String> {
    let st = node.state.lock().await;
    let s = st.store.get(&source_entity_id(id))?.source?;
    yields(&node.node_id, &s.fetcher, s.lease_until.as_ref().map_or(0, ms), Node::now_ms())
}

fn yields(me: &str, fetcher: &str, lease_until_ms: i64, now_ms: i64) -> Option<String> {
    (!fetcher.is_empty() && fetcher != me && lease_until_ms > now_ms && fetcher < me).then(|| fetcher.to_string())
}

/// Waits until this node may fetch the source: at once, unless another node holds it.
pub async fn turn(node: &Node, id: &str) {
    static STARTED: std::sync::OnceLock<tokio::time::Instant> = std::sync::OnceLock::new();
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
        assert_eq!(yields("gw-2", "gw-1", 2_000, 1_000), Some("gw-1".into()));
        assert_eq!(yields("gw-2", "gw-1", 1_000, 1_000), None, "lapsed");
        assert_eq!(yields("gw-1", "gw-2", 2_000, 1_000), None, "the lower id keeps fetching");
        assert_eq!(yields("gw-1", "gw-1", 2_000, 1_000), None, "its own");
        assert_eq!(yields("gw-1", "", 2_000, 1_000), None, "nobody");
    }
}
