//! Data verified where it is held (CRITICAL_DATA_PLAN.md step 3), on two nodes in one process: a square whose bytes
//! go bad in a node's database is found (on its first read after start, or by a pass), dropped, said, and fetched
//! again from the other node; the bad bytes are never given out. Only squares the edition's sheets name are used.

use std::sync::Arc;
use std::time::Duration;

use c2_node::editions;
use c2_node::mesh::{Mesh, MeshConfig};
use c2_node::node::Node;
use c2_node::pb::ClientRole::Workload;
use c2_node::pb::client_message::Body;
use c2_node::pb::{
    Edition, Entity, NodeCertificate, Ontology, PublishEntity, SheetList, SheetPart, Source, SourceTier, Template,
    TerrainSet, WeatherTile,
};
use c2_node::pki::{self, Ca, Identity};
use c2_node::weather::terrain::TERRAIN_TILE;
use ed25519_dalek::SigningKey;
use prost::Message as _;

fn identity(id: &str, role: &str, rights: &[&str]) -> Identity {
    let ca = Ca::new(SigningKey::from_bytes(&[13; 32]));
    let mut i = ca.identity(id, role, "test");
    let rights: Vec<String> = rights.iter().map(|r| r.to_string()).collect();
    i.certificate = ca.issue_with(id, role, "test", &i.key.verifying_key(), &rights);
    i
}

async fn node(identity: Identity, port: u16, connect: &[u16]) -> (Arc<Node>, Arc<Mesh>) {
    let id = NodeCertificate::decode(&identity.certificate.certificate[..]).unwrap().node_id;
    let node = Node::new(&id);
    let config = MeshConfig {
        group: "test".into(),
        identity,
        listen: vec![format!("tcp/127.0.0.1:{port}")],
        connect: connect.iter().map(|p| format!("tcp/127.0.0.1:{p}")).collect(),
    };
    let mesh = Mesh::start(node.clone(), config).await.unwrap();
    (node, mesh)
}

async fn eventually<F: AsyncFn() -> bool>(secs: u64, check: F) -> bool {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    while tokio::time::Instant::now() < deadline {
        if check().await {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

fn tile(lat0: f64, lon0: f64, object_id: &str) -> WeatherTile {
    WeatherTile { lat0, lon0, size_deg: 0.25, object_id: object_id.into(), bytes: 4, ..Default::default() }
}

/// Whether a node's alert for an object is raised and not cleared.
async fn raised(node: &Node, id: &str) -> bool {
    node.state.lock().await.alerts.get(&c2_node::scrub::alert_id(id)).is_some_and(|a| a.cleared_time.is_none())
}

#[tokio::test(flavor = "multi_thread")]
async fn a_square_gone_bad_is_found_dropped_and_fetched_again() {
    let gw_id = identity("gw", "gateway", &[pki::DATA]);
    let (gw, gw_mesh) = node(gw_id.clone(), 17711, &[]).await;
    let (ops, _m2) = node(identity("ops", "operator", &[]), 17712, &[17711]).await;

    // gw holds two squares and an edition naming only the first; its source lists both.
    let good = b"square N31.00 W8.00 heights".to_vec();
    let named = gw.put_object(&good, TERRAIN_TILE).await.unwrap();
    let stray = gw.put_object(b"a square no edition names", TERRAIN_TILE).await.unwrap();
    let list = SheetList { parts: vec![SheetPart { lat0: 31.0, lon0: -8.0, size_deg: 0.25, object_id: named.clone() }] };
    let sheet_id = gw.put_object(&list.encode_to_vec(), editions::EDITION_SHEET).await.unwrap();
    let edition = Edition {
        source_id: "src-terrain".into(),
        version: "GLO-30 · EGM96 v1".into(),
        revision: 1,
        sheets: vec![editions::sheet((30.0, -10.0), &list, sheet_id)],
        ..Default::default()
    };
    let entity = Entity {
        entity_id: "src-terrain".into(),
        is_live: true,
        no_expiry: true,
        ontology: Some(Ontology { template: Template::Source as i32, ..Default::default() }),
        source: Some(Source {
            name: "Terrain heights".into(),
            tier: SourceTier::Static as i32,
            terrain: Some(TerrainSet { tiles: vec![tile(31.0, -8.0, &named), tile(31.25, -8.0, &stray)], ..Default::default() }),
            editions: vec![editions::sign(&gw_id, "gw", edition)],
            ..Default::default()
        }),
        ..Default::default()
    };
    gw.apply_here(Workload, "gw/sources", Body::PublishEntity(PublishEntity { entity: Some(entity) })).await.unwrap();
    assert!(eventually(15, async || ops.state.lock().await.store.get("src-terrain").is_some()).await);
    let source = ops.state.lock().await.store.get("src-terrain").unwrap().source.unwrap();

    // Only the square the edition names is used: its sheet is fetched from gw by its hash.
    let used = editions::named_tiles(&ops, "src-terrain", &source).await;
    assert_eq!(used.iter().map(|t| t.object_id.as_str()).collect::<Vec<_>>(), [named.as_str()]);

    // A copy gone bad before its first read (as a disk would leave it): never given out, said, fetched from gw.
    let bad = b"square N31.00 W8.00 heights, but rotten".to_vec();
    ops.state.lock().await.db.put_object(&named, TERRAIN_TILE, &bad, 100).unwrap();
    let (_, got) = ops.object(&named).await.expect("fetched again from gw");
    assert_eq!(got, good, "the bad bytes are never read");
    assert_eq!(ops.state.lock().await.db.object(&named).unwrap().unwrap().1, good, "the good copy is kept");
    assert!(!raised(&ops, &named).await, "said, then cleared once held good");
    let alert = ops.state.lock().await.alerts.get(&c2_node::scrub::alert_id(&named)).cloned().expect("it was said");
    assert!(alert.detail.contains("Terrain square N31.00 W8.00 failed its check"), "{}", alert.detail);

    // Held on board and read since, then spoiled: a pass finds it, drops it and fetches it again.
    ops.state.lock().await.db.pin(&named, "src-terrain", good.len() as u64).unwrap();
    ops.state.lock().await.db.spoil_object(&named, &bad).unwrap();
    let (checked, failed) = c2_node::scrub::pass(&ops).await;
    assert_eq!((checked, failed), (1, 1));
    assert_eq!(ops.state.lock().await.db.object(&named).unwrap().unwrap().1, good, "fetched again from gw");
    assert!(!raised(&ops, &named).await);
    let tally = ops.scrub.lock().unwrap().clone();
    assert_eq!(tally.failed.get("src-terrain"), Some(&1));
    assert!(tally.verified_ms.contains_key("src-terrain"), "the pass is recorded");

    // A clean pass finds nothing.
    assert_eq!(c2_node::scrub::pass(&ops).await, (1, 0));

    // With gw gone, a square that goes bad is dropped and stays said: not held is better than wrong.
    gw_mesh.close().await;
    ops.state.lock().await.db.spoil_object(&named, &bad).unwrap();
    let (_, failed) = c2_node::scrub::pass(&ops).await;
    assert_eq!(failed, 1);
    assert!(ops.local_object(&named).await.is_none(), "not held");
    assert!(raised(&ops, &named).await, "said until a good copy comes");
}
