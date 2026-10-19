//! Two nodes in one process, joined by Zenoh over localhost TCP.

use std::cmp::Ordering;
use std::sync::Arc;
use std::time::Duration;

use c2_node::hlc;
use c2_node::pb::ClientRole::Workload;
use c2_node::pb::{
    Aliases, DeleteEntity, Entity, Ontology, PublishEntity, Template, client_message::Body,
};

use c2_node::mesh::{Mesh, MeshConfig};
use c2_node::node::{Event, Node};

/// A node with a mesh. `port` is its Zenoh listen port; `connect` the ports it dials.
async fn node(id: &str, role: &str, port: u16, connect: &[u16]) -> (Arc<Node>, Arc<Mesh>) {
    let node = Node::new(id);
    let config = MeshConfig {
        group: "test".into(),
        role: role.into(),
        listen: vec![format!("tcp/127.0.0.1:{port}")],
        connect: connect
            .iter()
            .map(|p| format!("tcp/127.0.0.1:{p}"))
            .collect(),
    };
    let mesh = Mesh::start(node.clone(), config).await.unwrap();
    (node, mesh)
}

/// Waits up to `secs` for `check` to hold.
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

async fn peer_up(node: &Node, id: &str) -> bool {
    let st = node.state.lock().await;
    st.peers.get(id).is_some_and(|(_, up)| *up)
}

#[tokio::test(flavor = "multi_thread")]
async fn two_nodes_see_each_other_and_notice_one_going() {
    let (a, mesh_a) = node("asset-1", "asset", 17447, &[]).await;
    let (b, _mesh_b) = node("ops-1", "operator", 17448, &[17447]).await;
    let mut events = b.events.subscribe();

    assert!(eventually(6, async || peer_up(&b, "asset-1").await).await);
    assert!(eventually(6, async || peer_up(&a, "ops-1").await).await);
    let Event::Peer { role, up, .. } = &*events.recv().await.unwrap() else {
        panic!("expected a peer event");
    };
    assert_eq!((role.as_str(), *up), ("asset", true));

    mesh_a.close().await;
    assert!(eventually(10, async || !peer_up(&b, "asset-1").await).await);
}

fn asset(id: &str, name: &str) -> Entity {
    Entity {
        entity_id: id.into(),
        is_live: true,
        ontology: Some(Ontology {
            template: Template::Asset as i32,
            ..Default::default()
        }),
        aliases: Some(Aliases { name: name.into() }),
        ..Default::default()
    }
}

fn publish(e: Entity) -> Body {
    Body::PublishEntity(PublishEntity { entity: Some(e) })
}

async fn get(node: &Node, id: &str) -> Option<(String, Entity)> {
    let st = node.state.lock().await;
    st.store
        .published(id)
        .map(|(owner, e)| (owner.to_string(), e.clone()))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_picture_crosses_the_link_and_only_its_owner_writes_it() {
    let (a, _ma) = node("asset-1", "asset", 17457, &[]).await;
    let (b, _mb) = node("ops-1", "operator", 17458, &[17457]).await;
    assert!(eventually(6, async || peer_up(&b, "asset-1").await).await);

    a.apply(
        Workload,
        "asset-1/sim",
        publish(asset("alpha-1", "ALPHA-1")),
    )
    .await
    .unwrap();
    assert!(eventually(5, async || get(&b, "alpha-1").await.is_some()).await);
    let (owner, held) = get(&b, "alpha-1").await.unwrap();
    assert_eq!(owner, "asset-1/sim");

    // B's own clock now orders after the stamp A put on it.
    let stamp = held.provenance.unwrap().source_update_time.unwrap();
    let now = b.state.lock().await.clock.now();
    assert_eq!(hlc::compare(&now, &stamp), Ordering::Greater);

    // A client of B can't overwrite it, nor can B pretend to be its owner.
    let refused = b
        .apply(Workload, "ops-1/sim", publish(asset("alpha-1", "FAKE")))
        .await;
    assert!(refused.unwrap_err().contains("owned by asset-1/sim"));

    // An update and a delete follow.
    a.apply(
        Workload,
        "asset-1/sim",
        publish(asset("alpha-1", "ALPHA-1B")),
    )
    .await
    .unwrap();
    let renamed = async || {
        get(&b, "alpha-1")
            .await
            .is_some_and(|(_, e)| e.aliases.unwrap().name == "ALPHA-1B")
    };
    assert!(eventually(5, renamed).await);
    let delete = Body::DeleteEntity(DeleteEntity {
        entity_id: "alpha-1".into(),
    });
    a.apply(Workload, "asset-1/sim", delete).await.unwrap();
    assert!(eventually(5, async || get(&b, "alpha-1").await.is_none()).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_that_comes_up_late_is_sent_what_exists() {
    let (a, _ma) = node("asset-1", "asset", 17467, &[]).await;
    let zone = Entity {
        no_expiry: true,
        ..asset("z-1", "NO-GO")
    };
    a.apply(Workload, "asset-1/sim", publish(zone))
        .await
        .unwrap();

    let (b, _mb) = node("ops-1", "operator", 17468, &[17467]).await;
    assert!(eventually(8, async || get(&b, "z-1").await.is_some()).await);
}
