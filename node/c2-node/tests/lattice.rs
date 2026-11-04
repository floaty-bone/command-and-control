//! The Lattice adapter against the mock, over real HTTP: the picture both ways, overrides both
//! ways, a restart with and without the session token, and a refused token.

use std::sync::Arc;
use std::time::Duration;

use c2_node::lattice::{self, Config, mock::Mock};
use c2_node::node::{Event, Node};
use c2_node::pb::client_message::Body as Request;
use c2_node::pb::{
    Aliases, ClientRole, Disposition, Entity, Location, MilView, Ontology, OverrideEntity,
    PlatformType, Position, PublishEntity, Template,
};
use c2_node::store::ChangeKind;
use serde_json::json;

fn track(id: &str) -> Request {
    Request::PublishEntity(PublishEntity {
        entity: Some(Entity {
            entity_id: id.into(),
            is_live: true,
            ontology: Some(Ontology {
                template: Template::Track as i32,
                platform_type: PlatformType::Car as i32,
                ..Default::default()
            }),
            aliases: Some(Aliases {
                name: id.to_uppercase(),
                ..Default::default()
            }),
            mil_view: Some(MilView {
                disposition: Disposition::Unknown as i32,
                ..Default::default()
            }),
            location: Some(Location {
                position: Some(Position {
                    lat_deg: 31.05,
                    lon_deg: -7.92,
                    alt_hae_m: 900.0,
                }),
                ..Default::default()
            }),
            ..Default::default()
        }),
    })
}

/// A mock on a free port, with its own movers or not, and the adapter's settings for it.
async fn mock(movers: bool) -> (Mock, Config) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let mock = Mock::new("secret");
    tokio::spawn(mock.clone().serve(listener, movers));
    let cfg = Config {
        url,
        token: "secret".into(),
    };
    (mock, cfg)
}

/// Waits until `check` holds, or fails after ten seconds.
async fn until(what: &str, mut check: impl AsyncFnMut() -> bool) {
    for _ in 0..200 {
        if check().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("{what} never happened");
}

async fn disposition(node: &Node, id: &str) -> Option<Disposition> {
    let e = node.state.lock().await.store.get(id)?;
    Some(e.mil_view.unwrap_or_default().disposition())
}

#[tokio::test]
async fn the_picture_and_overrides_cross_both_ways() {
    let (mock, cfg) = mock(true).await;
    let node = Node::new("gw-1");
    node.apply_here(ClientRole::Workload, "gw-1/sim", track("trk-1"))
        .await
        .unwrap();
    tokio::spawn(lattice::run(node.clone(), cfg));

    // Ours is listed by Lattice, as ours; Lattice's arrive here as tracks the gateway owns.
    until("our track in Lattice", async || {
        mock.entity("trk-1").is_some()
    })
    .await;
    assert_eq!(
        mock.entity("trk-1").unwrap()["provenance"]["integrationName"],
        "c2/gw-1"
    );
    until("Lattice's tracks here", async || {
        node.state
            .lock()
            .await
            .store
            .get("lattice-mock-1")
            .is_some()
    })
    .await;
    let raven = node.state.lock().await.store.get("lattice-mock-1").unwrap();
    assert_eq!(raven.aliases.unwrap().name, "RAVEN-7");
    assert_eq!(raven.provenance.unwrap().integration_name, "gw-1/lattice");
    assert!(
        mock.entity("lattice-mock-1").is_none(),
        "nothing goes back where it came from"
    );

    // A Lattice operator calls our track hostile: ours turns hostile, credited to them.
    let by = json!({ "integrationName": "lattice-ui" });
    assert!(mock.override_disposition("trk-1", "DISPOSITION_HOSTILE", &by));
    until("our track turning hostile", async || {
        disposition(&node, "trk-1").await == Some(Disposition::Hostile)
    })
    .await;
    let trk = node.state.lock().await.store.get("trk-1").unwrap();
    let who = trk.overrides.unwrap().overrides[0]
        .provenance
        .clone()
        .unwrap();
    assert_eq!(who.integration_name, "gw-1/lattice:lattice-ui");

    // Our operator calls Lattice's drone friendly: Lattice takes it as an override from us.
    let correct = Request::OverrideEntity(OverrideEntity {
        entity_id: "lattice-mock-1".into(),
        field_path: "mil_view.disposition".into(),
        value: Some(Entity {
            mil_view: Some(MilView {
                disposition: Disposition::Friendly as i32,
                ..Default::default()
            }),
            ..Default::default()
        }),
        ..Default::default()
    });
    node.apply_here(ClientRole::Operator, "gw-1/browser", correct)
        .await
        .unwrap();
    until("Lattice's drone turning friendly there", async || {
        mock.entity("mock-1").unwrap()["milView"]["disposition"] == "DISPOSITION_FRIENDLY"
    })
    .await;
    // It comes back to us as ours, and stays as it is.
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(
        disposition(&node, "lattice-mock-1").await,
        Some(Disposition::Friendly)
    );
    assert_eq!(
        disposition(&node, "trk-1").await,
        Some(Disposition::Hostile)
    );
}

/// Counts the Lattice entities created on `node` while `run` goes, which a resent snapshot must
/// not add to.
fn count_created(node: &Arc<Node>) -> Arc<std::sync::atomic::AtomicU32> {
    let created = Arc::new(std::sync::atomic::AtomicU32::new(0));
    let mut events = node.events.subscribe();
    let n = created.clone();
    tokio::spawn(async move {
        while let Ok(event) = events.recv().await {
            if let Event::Entity(c) = &*event
                && c.kind == ChangeKind::Created
                && c.entity.entity_id.starts_with(lattice::PREFIX)
            {
                n.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
    });
    created
}

#[tokio::test]
async fn a_restart_resumes_and_a_lost_token_duplicates_nothing() {
    use std::sync::atomic::Ordering;
    let (mock, cfg) = mock(false).await;
    for (id, name) in [("a", "ALPHA"), ("b", "BRAVO")] {
        mock.publish(json!({
            "entityId": id,
            "isLive": true,
            "aliases": { "name": name },
            "ontology": { "template": "TEMPLATE_TRACK" },
            "milView": { "disposition": "DISPOSITION_UNKNOWN" },
            "location": { "position": { "latitudeDegrees": 31.0, "longitudeDegrees": -7.9 } },
            "expiryTime": "2099-01-01T00:00:00Z",
            "provenance": { "integrationName": "radar", "sourceUpdateTime": "2026-10-28T14:00:00Z" },
        }));
    }
    let dir = tempfile::tempdir().unwrap();
    let node = Node::open("gw-1", dir.path().join("gw-1.db")).unwrap();
    let created = count_created(&node);
    let held = async || {
        let st = node.state.lock().await;
        ["lattice-a", "lattice-b"]
            .iter()
            .filter(|id| st.store.get(id).is_some())
            .count()
    };

    let run = tokio::spawn(lattice::run(node.clone(), cfg.clone()));
    until("Lattice's two tracks", async || held().await == 2).await;
    assert_eq!(mock.snapshots(), 1);
    run.abort();

    // A restart with the token kept carries on: no snapshot.
    let run = tokio::spawn(lattice::run(node.clone(), cfg.clone()));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(mock.snapshots(), 1, "resumed from the stored session token");
    run.abort();

    // A cold one, with the token gone, is sent everything again, and nothing is doubled.
    node.state
        .lock()
        .await
        .db
        .set_meta("lattice.session", b"")
        .unwrap();
    let run = tokio::spawn(lattice::run(node.clone(), cfg));
    until("a second snapshot", async || mock.snapshots() == 2).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    run.abort();
    assert_eq!(held().await, 2);
    assert_eq!(created.load(Ordering::Relaxed), 2, "each created once");
}

#[tokio::test]
async fn a_refused_token_stops_the_adapter_at_once() {
    let (mock, mut cfg) = mock(true).await;
    cfg.token = "wrong".into();
    let node = Node::new("gw-1");
    node.apply_here(ClientRole::Workload, "gw-1/sim", track("trk-1"))
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), lattice::run(node, cfg))
        .await
        .expect("the adapter stops on a 401");
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(
        mock.refused() <= 2,
        "no retry storm: {} refused",
        mock.refused()
    );
    assert!(mock.entity("trk-1").is_none());
}
