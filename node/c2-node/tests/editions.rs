//! Editions on the mesh (CRITICAL_DATA_PLAN.md step 2): a source's edition signed by a node with the data right is
//! taken; one from a node without it, one changed after signing, and terrain squares with no edition at all are
//! refused whole, keeping what was held, and raised as an alert.

use std::sync::Arc;
use std::time::Duration;

use c2_node::editions;
use c2_node::mesh::{Mesh, MeshConfig};
use c2_node::node::Node;
use c2_node::pb::ClientRole::Workload;
use c2_node::pb::client_message::Body;
use c2_node::pb::{Edition, Entity, Ontology, PublishEntity, SignedEdition, Source, Template, TerrainSet, WeatherTile};
use c2_node::pki::{self, Ca, Identity};
use ed25519_dalek::SigningKey;
use prost::Message as _;

fn ca() -> Ca {
    Ca::new(SigningKey::from_bytes(&[11; 32]))
}

fn identity(id: &str, role: &str, rights: &[&str]) -> Identity {
    let ca = ca();
    let mut i = ca.identity(id, role, "test");
    let rights: Vec<String> = rights.iter().map(|r| r.to_string()).collect();
    i.certificate = ca.issue_with(id, role, "test", &i.key.verifying_key(), &rights);
    i
}

async fn node(identity: Identity, port: u16, connect: &[u16]) -> (Arc<Node>, Arc<Mesh>) {
    let node = Node::new(&identity.certificate_node());
    let config = MeshConfig {
        group: "test".into(),
        identity,
        listen: vec![format!("tcp/127.0.0.1:{port}")],
        connect: connect.iter().map(|p| format!("tcp/127.0.0.1:{p}")).collect(),
    };
    let mesh = Mesh::start(node.clone(), config).await.unwrap();
    (node, mesh)
}

trait NodeId {
    fn certificate_node(&self) -> String;
}
impl NodeId for Identity {
    fn certificate_node(&self) -> String {
        c2_node::pb::NodeCertificate::decode(&self.certificate.certificate[..]).unwrap().node_id
    }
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

/// The terrain source entity with one square, carrying these editions.
fn terrain(editions: Vec<SignedEdition>) -> Entity {
    Entity {
        entity_id: "src-terrain".into(),
        is_live: true,
        no_expiry: true,
        ontology: Some(Ontology { template: Template::Source as i32, ..Default::default() }),
        source: Some(Source {
            name: "Terrain heights".into(),
            terrain: Some(TerrainSet {
                tiles: vec![WeatherTile { lat0: 31.0, lon0: -8.0, size_deg: 0.25, object_id: "a".repeat(64), ..Default::default() }],
                ..Default::default()
            }),
            editions,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn edition(revision: u32) -> Edition {
    Edition { source_id: "src-terrain".into(), version: "GLO-30 · EGM96 v1".into(), revision, ..Default::default() }
}

async fn publish(node: &Node, e: Entity) {
    let owner = format!("{}/sources", node.node_id);
    node.apply_here(Workload, &owner, Body::PublishEntity(PublishEntity { entity: Some(e) })).await.unwrap();
}

/// The revision of src-terrain's edition `node` holds, if any.
async fn held_revision(node: &Node) -> Option<u32> {
    let e = node.state.lock().await.store.get("src-terrain")?;
    editions::current(&e.source?.editions).map(|e| e.revision)
}

async fn alerted(node: &Node) -> Option<String> {
    // Raised and not cleared.
    node.state.lock().await.alerts.get("edition-src-terrain").filter(|a| a.cleared_time.is_none()).map(|a| a.detail.clone())
}

#[tokio::test(flavor = "multi_thread")]
async fn only_an_edition_signed_with_the_data_right_is_taken() {
    let gw_id = identity("gw", "gateway", &[pki::DATA]);
    let (ops, _m1) = node(identity("ops", "operator", &[]), 17701, &[]).await;
    let (gw, _m2) = node(gw_id.clone(), 17702, &[17701]).await;
    let drone_id = identity("drone", "asset", &[]);
    let (drone, _m3) = node(drone_id.clone(), 17703, &[17701]).await;

    // A real one: gw holds the right.
    publish(&gw, terrain(vec![editions::sign(&gw_id, "gw", edition(1))])).await;
    assert!(eventually(15, async || held_revision(&ops).await == Some(1)).await, "gw's edition reaches ops");
    // What a route planned on ops now records it was planned on.
    let used = editions::used(&ops).await;
    assert_eq!(used.len(), 1);
    assert_eq!((used[0].source_id.as_str(), used[0].version.as_str(), used[0].revision, used[0].made_by.as_str()), ("src-terrain", "GLO-30 · EGM96 v1", 1, "gw"));

    // A drone of the group signs terrain of its own: refused, said, and gw's is kept.
    publish(&drone, terrain(vec![editions::sign(&drone_id, "drone", edition(9))])).await;
    assert!(eventually(15, async || alerted(&ops).await.is_some_and(|d| d.contains("data right"))).await, "the drone's edition is said");
    assert_eq!(held_revision(&ops).await, Some(1));

    // Squares with no edition at all: refused too.
    publish(&drone, terrain(Vec::new())).await;
    assert!(eventually(15, async || alerted(&ops).await.is_some_and(|d| d.contains("without a signed edition"))).await);
    assert_eq!(held_revision(&ops).await, Some(1));

    // gw's own edition with a byte changed after signing (the revision raised by hand): refused.
    let mut forged = editions::sign(&gw_id, "gw", edition(2));
    let mut e = Edition::decode(&forged.edition[..]).unwrap();
    e.revision = 7;
    forged.edition = e.encode_to_vec();
    publish(&gw, terrain(vec![forged])).await;
    assert!(eventually(15, async || alerted(&ops).await.is_some_and(|d| d.contains("not as gw signed it"))).await);
    assert_eq!(held_revision(&ops).await, Some(1));

    // The next real revision is taken, and the alert goes.
    publish(&gw, terrain(vec![editions::sign(&gw_id, "gw", edition(3))])).await;
    assert!(eventually(15, async || held_revision(&ops).await == Some(3)).await, "gw's next edition is taken");
    assert!(eventually(5, async || alerted(&ops).await.is_none()).await, "the alert is cleared");
}
