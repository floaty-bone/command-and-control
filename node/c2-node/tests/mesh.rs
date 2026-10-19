//! Two nodes in one process, joined by Zenoh over localhost TCP.

use std::sync::Arc;
use std::time::Duration;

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
