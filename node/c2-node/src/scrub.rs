//! Data verified where it is held (CRITICAL_DATA_PLAN.md step 3). The wire checks what arrives; this catches what it
//! can't: a drone's flash going bad, a disk error, a database edited by hand.
//!
//! - **Before first use:** the first time after the node starts that an object of a versioned source (a terrain
//!   square, an edition's sheet) is read from this node's own store, its bytes are hashed against its id
//!   (`Node::local_object`).
//! - **Held:** every object pinned on board for a versioned source is hashed again, slowly (`C2_SCRUB_MBPS`, 4 MB/s:
//!   a drone's 5 GB of terrain in about 20 minutes), all of them once a day (`C2_SCRUB_S`). A terrain store also
//!   checks its raw GLO-30 files against the MD5 its edition names.
//! - **A failure** is dropped and fetched again from any holder (its hash says which copy is right). Until then the
//!   part is not held, which every reader handles, and never are the bad bytes read. It is said as an alert, cleared
//!   once a good copy is held.

use std::collections::HashMap;
use std::time::Duration;

use crate::node::Node;

/// Hashed bytes a second, by default.
const MBPS: f64 = 4.0;
/// Between full passes, by default.
const EVERY: Duration = Duration::from_secs(24 * 3600);
/// The first pass waits for the node to have pinned what it holds.
const FIRST_AFTER: Duration = Duration::from_secs(120);

/// The content types of versioned sources' objects: each checked before its first use.
pub fn versioned_type(content_type: &str) -> bool {
    content_type == crate::weather::terrain::TERRAIN_TILE || content_type == crate::editions::EDITION_SHEET
}

fn mbps() -> f64 {
    std::env::var("C2_SCRUB_MBPS").ok().and_then(|s| s.parse().ok()).filter(|v: &f64| *v > 0.0).unwrap_or(MBPS)
}

fn every() -> Duration {
    std::env::var("C2_SCRUB_S").ok().and_then(|s| s.parse().ok()).map_or(EVERY, Duration::from_secs)
}

/// What the passes have found, per source entity: when the last full pass ended, and how many objects failed since
/// the node started. Read into `HeldSource`.
#[derive(Debug, Default, Clone)]
pub struct Tally {
    pub verified_ms: HashMap<String, i64>,
    pub failed: HashMap<String, u32>,
}

/// Passes for as long as the node runs.
pub async fn run(node: std::sync::Arc<Node>) {
    tokio::time::sleep(FIRST_AFTER.min(every())).await;
    loop {
        let (checked, failed) = pass(&node).await;
        tracing::info!(checked, failed, "held data checked");
        tokio::time::sleep(every()).await;
    }
}

/// The alert a failed object is said by.
pub fn alert_id(id: &str) -> String {
    format!("scrub-{}", &id[..id.len().min(16)])
}

/// One pass over every object pinned for a versioned source, then the store's raw files. Returns how many objects
/// were checked and how many failed.
pub async fn pass(node: &Node) -> (usize, usize) {
    let began = Node::now_ms();
    let (pinned, versioned) = {
        let st = node.state.lock().await;
        let pinned = st.db.pinned().unwrap_or_default();
        let versioned: Vec<String> = st
            .store
            .matching(|e| e.source.as_ref().is_some_and(|s| tier_versioned(s.tier)))
            .into_iter()
            .map(|e| e.entity_id)
            .collect();
        (pinned, versioned)
    };
    let pace = mbps() * 1e6;
    let (mut checked, mut failed) = (0, 0);
    let mut sources = std::collections::BTreeSet::new();
    for (id, source, bytes) in pinned.into_iter().filter(|(_, s, _)| versioned.contains(s)) {
        sources.insert(source.clone());
        let held = { node.state.lock().await.db.object(&id).ok().flatten() };
        let Some((content_type, data)) = held else { continue };
        let good = tokio::task::spawn_blocking(move || crate::objects::id_of(&data)).await.is_ok_and(|h| h == id);
        checked += 1;
        if !good {
            failed += 1;
            node.failed_check(&id, &content_type).await;
            // Fetched again at once from any holder; kept, and the alert cleared, if a good copy comes.
            let _ = node.object(&id).await;
        } else {
            node.verified.lock().expect("verified").insert(id);
        }
        tokio::time::sleep(Duration::from_secs_f64(bytes.max(1) as f64 / pace)).await;
    }
    failed += check_store(node, pace).await;
    let mut tally = node.scrub.lock().expect("scrub");
    for s in sources {
        tally.verified_ms.insert(s, began);
    }
    (checked, failed)
}

fn tier_versioned(tier: i32) -> bool {
    use crate::pb::SourceTier;
    [SourceTier::Static, SourceTier::Cycled, SourceTier::Updated].iter().any(|t| *t as i32 == tier)
}

#[cfg(not(feature = "fetch"))]
async fn check_store(_node: &Node, _pace: f64) -> usize {
    0
}

#[cfg(feature = "fetch")]
/// A terrain store's raw files against the MD5 kept when they were first read: one that differs is removed, so the
/// store downloads it again, and said. Returns how many failed.
async fn check_store(node: &Node, pace: f64) -> usize {
    let Some(store) = crate::weather::store::of(&node.node_id) else { return 0 };
    let mut failed = 0;
    for (tile, file, size) in store.kept_sums() {
        let s = store.clone();
        let (t, f) = (tile, file.clone());
        let bad = tokio::task::spawn_blocking(move || s.file_differs(t, &f)).await.unwrap_or(false);
        if bad {
            failed += 1;
            let name = crate::weather::glo30::name(tile.0, tile.1);
            tracing::warn!(tile = name, file, "a GLO-30 file failed its check; removed, to be downloaded again");
            store.forget_file(tile, &file);
            node.raise_alert(crate::pb::Alert {
                alert_id: format!("scrub-{name}-{file}"),
                level: crate::pb::AlertLevel::Caution as i32,
                subject_id: "src-terrain".into(),
                subject_name: "Terrain heights".into(),
                rule: "Held data failed its check".into(),
                detail: format!("{}: GLO-30 {name}/{file} failed its check; downloaded again", node.node_id),
                raised_time: Some(crate::tasks::timestamp(Node::now_ms())),
                ..Default::default()
            })
            .await;
        }
        tokio::time::sleep(Duration::from_secs_f64(size.max(1) as f64 / pace)).await;
    }
    failed
}
