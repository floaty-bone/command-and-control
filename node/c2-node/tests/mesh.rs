//! Two nodes in one process, joined by Zenoh over localhost TCP.

use std::cmp::Ordering;
use std::sync::Arc;
use std::time::Duration;

use c2_node::hlc;
use c2_node::pb::ClientRole::{Operator, Workload};
use c2_node::pb::{AcknowledgeAlert, Alert, Disposition, MilView, OverrideEntity, PublishAlert};
use c2_node::pb::{
    Aliases, CancelTask, CreateTask, DeleteEntity, DeliveryState, Entity, Hold, Ontology,
    PublishEntity, Task, TaskLogKind, TaskSpec, TaskStatus, Template, UpdateTask,
    client_message::Body, task_spec,
};
use c2_node::pb::{ClientMessage, PeerCommand, PublishRevocations, ServerMessage, server_message};
use c2_node::pb::{GeoDetails, LinkImpairment, Location, Position, SetLinkImpairment, ZoneKind};
use c2_node::pb::{Hlc, PeerEntity, PeerMessage, Provenance, QueryHistory, Sealed, peer_message};

use c2_node::mesh::{Mesh, MeshConfig};
use c2_node::node::{Event, Node, Scope};
use c2_node::pki::Ca;
use ed25519_dalek::{Signer, SigningKey};
use prost::Message as _;

/// The CA every test node's certificate comes from.
fn test_ca() -> Ca {
    Ca::new(SigningKey::from_bytes(&[7; 32]))
}

/// What a node needs to join the test mesh, with a certificate from the test CA.
fn config(id: &str, role: &str, port: u16, connect: &[u16]) -> MeshConfig {
    MeshConfig {
        group: "test".into(),
        identity: test_ca().identity(id, role, "test"),
        listen: vec![format!("tcp/127.0.0.1:{port}")],
        connect: connect
            .iter()
            .map(|p| format!("tcp/127.0.0.1:{p}"))
            .collect(),
    }
}

/// A mesh for an existing node, so a test can take a node off the mesh and bring it back with
/// its store intact.
async fn mesh_for(node: &Arc<Node>, role: &str, port: u16, connect: &[u16]) -> Arc<Mesh> {
    let config = config(&node.node_id, role, port, connect);
    Mesh::start(node.clone(), config).await.unwrap()
}

/// A node with a mesh. `port` is its Zenoh listen port; `connect` the ports it dials.
async fn node(id: &str, role: &str, port: u16, connect: &[u16]) -> (Arc<Node>, Arc<Mesh>) {
    let node = Node::new(id);
    let mesh = mesh_for(&node, role, port, connect).await;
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
    st.peers.get(id).is_some_and(|p| p.up)
}

#[tokio::test(flavor = "multi_thread")]
async fn two_nodes_see_each_other_and_notice_one_going() {
    let (a, mesh_a) = node("asset-1", "asset", 17447, &[]).await;
    let (b, _mesh_b) = node("ops-1", "operator", 17448, &[17447]).await;
    let mut events = b.events.subscribe();

    assert!(eventually(6, async || peer_up(&b, "asset-1").await).await);
    assert!(eventually(6, async || peer_up(&a, "ops-1").await).await);
    // The first peer event; link status events may come before it.
    let first = loop {
        if let Event::Peer { info, .. } = &*events.recv().await.unwrap() {
            break (info.role.clone(), info.up);
        }
    };
    assert_eq!((first.0.as_str(), first.1), ("asset", true));

    mesh_a.close().await;
    assert!(eventually(10, async || !peer_up(&b, "asset-1").await).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_whose_certificate_does_not_check_out_never_comes_up() {
    let (ops, _m) = node("ops-1", "operator", 17531, &[]).await;
    // Signed by another CA, for a real node's id.
    let mut forged = config("asset-1", "operator", 17532, &[17531]);
    forged.identity =
        Ca::new(SigningKey::from_bytes(&[9; 32])).identity("asset-1", "operator", "test");
    let rogue = Node::new("asset-1");
    let _mr = Mesh::start(rogue.clone(), forged).await.unwrap();
    // An honest node with an asset certificate, claiming nothing: comes up as an asset.
    let (_a, _ma) = node("asset-2", "asset", 17533, &[17531]).await;

    assert!(eventually(6, async || peer_up(&ops, "asset-2").await).await);
    let st = ops.state.lock().await;
    assert_eq!(st.peers["asset-2"].role, "asset");
    assert!(!st.peers.contains_key("asset-1"));
}

fn asset(id: &str, name: &str) -> Entity {
    Entity {
        entity_id: id.into(),
        is_live: true,
        ontology: Some(Ontology {
            template: Template::Asset as i32,
            ..Default::default()
        }),
        aliases: Some(Aliases {
            name: name.into(),
            ..Default::default()
        }),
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

/// A message from `origin` renaming `id`, stamped ahead of anything the owner has sent, and sealed
/// with `key`, which may or may not be the origin's.
fn sealed_rename(origin: &str, id: &str, name: &str, key: &SigningKey) -> Vec<u8> {
    let stamp = Hlc {
        physical_ms: Node::now_ms() as u64 + 60_000,
        logical: 0,
        node_id: origin.into(),
    };
    let mut entity = asset(id, name);
    entity.provenance = Some(Provenance {
        source_node_id: origin.into(),
        integration_name: "sim".into(),
        source_update_time: Some(stamp.clone()),
        ..Default::default()
    });
    let msg = PeerMessage {
        origin_node: origin.into(),
        time: Some(stamp),
        body: Some(peer_message::Body::Entity(PeerEntity {
            owner: format!("{origin}/sim"),
            entity: Some(entity),
        })),
        record_owner: String::new(),
    };
    let message = msg.encode_to_vec();
    let signature = key.sign(&message).to_bytes().to_vec();
    Sealed {
        message,
        signature,
        certificate: None,
    }
    .encode_to_vec()
}

#[tokio::test(flavor = "multi_thread")]
async fn forged_altered_and_oversized_messages_are_dropped() {
    let config_a = config("asset-1", "asset", 17541, &[]);
    let key_a = config_a.identity.key.clone();
    let a = Node::new("asset-1");
    let _ma = Mesh::start(a.clone(), config_a).await.unwrap();
    let (b, mesh_b) = node("ops-1", "operator", 17542, &[17541]).await;
    assert!(eventually(6, async || peer_up(&b, "asset-1").await).await);
    a.apply(
        Workload,
        "asset-1/sim",
        publish(asset("alpha-1", "ALPHA-1")),
    )
    .await
    .unwrap();
    assert!(eventually(5, async || get(&b, "alpha-1").await.is_some()).await);

    // Anyone who can reach the mesh, holding no certificate.
    let mut z = zenoh::Config::default();
    z.insert_json5("connect/endpoints", "[\"tcp/127.0.0.1:17542\"]")
        .unwrap();
    z.insert_json5("scouting/multicast/enabled", "false")
        .unwrap();
    let rogue = zenoh::open(z).await.unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    let key = "c2/test/eph/alpha-1";

    // Claiming to be asset-1, signed with another key.
    let forged = sealed_rename(
        "asset-1",
        "alpha-1",
        "FORGED",
        &SigningKey::from_bytes(&[3; 32]),
    );
    // Entities on one key replace each other while they wait, so each is let through before the next.
    let rejected = async |n: u64| {
        eventually(5, async || mesh_b.rejected.load(std::sync::atomic::Ordering::Relaxed) == n).await
    };
    rogue.put(key, forged).await.unwrap();
    assert!(rejected(1).await);
    // asset-1's own signature, on bytes changed after signing.
    let mut altered =
        Sealed::decode(&sealed_rename("asset-1", "alpha-1", "ALTERE", &key_a)[..]).unwrap();
    let at = altered
        .message
        .windows(6)
        .position(|w| w == b"ALTERE")
        .unwrap();
    altered.message[at] = b'X';
    rogue.put(key, altered.encode_to_vec()).await.unwrap();
    assert!(rejected(2).await);
    // Too big to look at.
    rogue.put(key, vec![0u8; 2 << 20]).await.unwrap();
    assert!(rejected(3).await);
    assert_eq!(
        get(&b, "alpha-1").await.unwrap().1.aliases.unwrap().name,
        "ALPHA-1"
    );

    // The same message, signed by asset-1's key, gets through: only the signature was wrong.
    let honest = sealed_rename("asset-1", "alpha-1", "SIGNED", &key_a);
    rogue.put(key, honest).await.unwrap();
    let signed = async || {
        get(&b, "alpha-1")
            .await
            .is_some_and(|(_, e)| e.aliases.unwrap().name == "SIGNED")
    };
    assert!(eventually(5, signed).await);
    let reported = async || b.link_status(&*b.state.lock().await).rejected == 3;
    assert!(eventually(3, reported).await);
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

fn hold() -> Body {
    Body::CreateTask(CreateTask {
        task_id: String::new(),
        deliver_before: None,
        parent_task_id: String::new(),
        team_id: String::new(),
        start_time: None,
        complete_before: None,
        leave_out: Vec::new(),
        plan: None,
        assignee_id: "alpha-1".into(),
        spec: Some(TaskSpec {
            spec: Some(task_spec::Spec::Hold(Hold {})),
        }),
        route: None,
        confirm_not_ready: false,
    })
}

async fn task(node: &Node, id: &str) -> Option<Task> {
    node.state.lock().await.tasks.get(id).cloned()
}

/// A Hold for alpha-1 from `identity`'s node, due by `deliver_before_ms`, sealed by it.
fn sealed_hold(identity: &c2_node::pki::Identity, deliver_before_ms: i64, nonce: u64) -> Vec<u8> {
    let cmd = PeerCommand {
        owner: "ops-9/browser".into(),
        request: Some(ClientMessage {
            request_id: String::new(),
            body: Some(hold()),
            on_behalf_of: String::new(),
        }),
        deliver_before_ms,
        nonce,
    };
    let message = cmd.encode_to_vec();
    let signature = identity.key.sign(&message).to_bytes().to_vec();
    Sealed {
        message,
        signature,
        certificate: Some(identity.certificate.clone()),
    }
    .encode_to_vec()
}

/// Sends a raw command to `node` and returns its answer: the new id, or the reason refused.
async fn ask(z: &zenoh::Session, node: &str, payload: Vec<u8>) -> Result<String, String> {
    let replies = z
        .get(format!("c2/test/cmd/{node}"))
        .payload(payload)
        .await
        .unwrap();
    let reply = replies.recv_async().await.unwrap();
    let bytes = reply.result().unwrap().payload().to_bytes();
    match ServerMessage::decode(&bytes[..]).unwrap().body {
        Some(server_message::Body::Accepted(a)) => Ok(a.id),
        Some(server_message::Body::Rejected(r)) => Err(r.reason),
        other => panic!("unexpected answer {other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_operators_give_orders_and_each_is_carried_out_once_and_in_time() {
    let (a, _ma) = node("asset-1", "asset", 17551, &[]).await;
    let (other, mesh_other) = node("asset-2", "asset", 17552, &[17551]).await;
    assert!(eventually(6, async || peer_up(&other, "asset-1").await).await);
    a.apply(
        Workload,
        "asset-1/sim",
        publish(asset("alpha-1", "ALPHA-1")),
    )
    .await
    .unwrap();

    // An asset node, even with a good certificate, can't order another node's asset about: only as a team job's lead.
    let refused = mesh_other.command("asset-1", "asset-2/x", hold()).await;
    assert_eq!(
        refused.unwrap_err(),
        "Not permitted: asset-2 gives orders only as the lead of a team's job"
    );

    // An operator's signed order is carried out once; a copy of it is refused.
    let mut z = zenoh::Config::default();
    z.insert_json5("mode", "\"client\"").unwrap();
    z.insert_json5("connect/endpoints", "[\"tcp/127.0.0.1:17551\"]")
        .unwrap();
    z.insert_json5("scouting/multicast/enabled", "false")
        .unwrap();
    let z = zenoh::open(z).await.unwrap();
    let ops = test_ca().identity("ops-9", "operator", "test");
    let order = sealed_hold(&ops, Node::now_ms() + 5_000, 1);
    let id = ask(&z, "asset-1", order.clone()).await.unwrap();
    assert!(task(&a, &id).await.is_some());
    assert_eq!(
        ask(&z, "asset-1", order).await.unwrap_err(),
        "Already carried out"
    );

    // One past its deadline is refused, however well signed.
    let late = sealed_hold(&ops, Node::now_ms() - 60_000, 2);
    assert_eq!(
        ask(&z, "asset-1", late).await.unwrap_err(),
        "Arrived too late"
    );
    // As is one signed by a key its certificate isn't for.
    let mut forged = Sealed::decode(&sealed_hold(&ops, Node::now_ms() + 5_000, 3)[..]).unwrap();
    forged.signature = SigningKey::from_bytes(&[3; 32])
        .sign(&forged.message)
        .to_bytes()
        .to_vec();
    let err = ask(&z, "asset-1", forged.encode_to_vec())
        .await
        .unwrap_err();
    assert_eq!(err, "not signed by ops-9");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_record_passed_on_keeps_its_owners_seal_and_a_relay_cant_write_for_another() {
    let (a, mesh_a) = node("asset-1", "asset", 17561, &[]).await;
    let (b, _mb) = node("ops-1", "operator", 17562, &[17561]).await;
    assert!(eventually(6, async || peer_up(&b, "asset-1").await).await);
    let note = Entity {
        no_expiry: true,
        ..asset("n-1", "NOTE")
    };
    a.apply(Workload, "asset-1/sim", publish(note))
        .await
        .unwrap();
    assert!(eventually(5, async || get(&b, "n-1").await.is_some()).await);

    // asset-1 leaves. ops-2 joins through ops-1 and gets the note, in asset-1's own seal, kept
    // across a restart.
    mesh_a.close().await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ops-2.db");
    let c = Node::open("ops-2", &path).unwrap();
    let _mc = mesh_for(&c, "operator", 17563, &[17562]).await;
    assert!(eventually(10, async || get(&c, "n-1").await.is_some()).await);
    assert_eq!(get(&c, "n-1").await.unwrap().0, "asset-1/sim");
    let key = (c2_node::pb::RecordKind::Entity as i32, "n-1".to_string());
    assert!(c.state.lock().await.seals.contains_key(&key));
    assert!(
        Node::open("ops-2", &path)
            .unwrap()
            .state
            .lock()
            .await
            .seals
            .contains_key(&key)
    );

    // An operator node with a good certificate passes the note on, changed, saying it is
    // asset-1's. It isn't in asset-1's seal, so it is refused.
    let ops = test_ca().identity("ops-3", "operator", "test");
    let mut renamed = asset("n-1", "FORGED");
    renamed.no_expiry = true;
    renamed.provenance = Some(Provenance {
        source_node_id: "asset-1".into(),
        integration_name: "sim".into(),
        source_update_time: Some(Hlc {
            physical_ms: Node::now_ms() as u64 + 60_000,
            logical: 0,
            node_id: "asset-1".into(),
        }),
        ..Default::default()
    });
    let msg = PeerMessage {
        origin_node: "ops-3".into(),
        time: None,
        body: Some(peer_message::Body::Entity(PeerEntity {
            owner: "asset-1/sim".into(),
            entity: Some(renamed),
        })),
        record_owner: "asset-1".into(),
    };
    let message = msg.encode_to_vec();
    let signature = ops.key.sign(&message).to_bytes().to_vec();
    let sealed = Sealed {
        message,
        signature,
        certificate: Some(ops.certificate.clone()),
    };
    let mut z = zenoh::Config::default();
    z.insert_json5("mode", "\"client\"").unwrap();
    z.insert_json5("connect/endpoints", "[\"tcp/127.0.0.1:17563\"]")
        .unwrap();
    z.insert_json5("scouting/multicast/enabled", "false")
        .unwrap();
    let z = zenoh::open(z).await.unwrap();
    tokio::time::sleep(Duration::from_millis(1500)).await;
    z.put("c2/test/eph/n-1", sealed.encode_to_vec())
        .await
        .unwrap();
    let refused = async || c.link_status(&*c.state.lock().await).rejected > 0;
    assert!(eventually(5, refused).await);
    assert_eq!(
        get(&c, "n-1").await.unwrap().1.aliases.unwrap().name,
        "NOTE"
    );
}

fn publish_revocations(list: c2_node::pb::SignedRevocations) -> Body {
    Body::PublishRevocations(PublishRevocations {
        revocations: Some(list),
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_revocation_reaches_every_node_and_shuts_the_revoked_one_out() {
    let (a, _ma) = node("asset-1", "asset", 17571, &[]).await;
    let (b, _mb) = node("ops-1", "operator", 17572, &[17571]).await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ops-2.db");
    let c = Node::open("ops-2", &path).unwrap();
    let _mc = mesh_for(&c, "operator", 17573, &[17572]).await;
    assert!(eventually(10, async || peer_up(&c, "asset-1").await).await);
    a.apply(
        Workload,
        "asset-1/sim",
        publish(asset("alpha-1", "ALPHA-1")),
    )
    .await
    .unwrap();
    assert!(eventually(5, async || get(&b, "alpha-1").await.is_some()).await);

    // The CA revokes asset-1. The list is handed to ops-2, two hops from asset-1.
    let list = test_ca().revocations("test", 1, vec!["asset-1".into()]);
    let refused = c
        .apply(Workload, "ops-2/sim", publish_revocations(list.clone()))
        .await;
    assert!(refused.is_err());
    let serial = c
        .apply(Operator, "ops-2/browser", publish_revocations(list))
        .await;
    assert_eq!(serial.unwrap(), "1");
    let revoked = async |n: &Node| {
        let st = n.state.lock().await;
        st.peers.get("asset-1").is_some_and(|p| p.revoked && !p.up)
    };
    assert!(eventually(5, async || revoked(&b).await).await);
    assert!(eventually(5, async || revoked(&c).await).await);
    // It reached asset-1 too: everyone holds the newest list.
    assert!(eventually(5, async || a.state.lock().await.revocations.is_some()).await);

    // Nothing from asset-1 is taken now.
    a.apply(
        Workload,
        "asset-1/sim",
        publish(asset("alpha-1", "RENAMED")),
    )
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(
        get(&b, "alpha-1").await.unwrap().1.aliases.unwrap().name,
        "ALPHA-1"
    );
    assert!(!peer_up(&b, "asset-1").await);

    // An older list doesn't replace it, and the list outlives a restart.
    let older = test_ca().revocations("test", 0, vec![]);
    let held = c
        .apply(Operator, "ops-2/browser", publish_revocations(older))
        .await;
    assert_eq!(held.unwrap(), "1");
    assert!(
        Node::open("ops-2", &path)
            .unwrap()
            .state
            .lock()
            .await
            .revocations
            .is_some()
    );
}

/// Whether a Zenoh client set up by `setup` gets a session with the node at `endpoint`.
async fn admitted(endpoint: &str, setup: impl FnOnce(&mut zenoh::Config)) -> bool {
    let mut z = zenoh::Config::default();
    z.insert_json5("mode", "\"client\"").unwrap();
    z.insert_json5("connect/endpoints", &format!("[\"{endpoint}\"]"))
        .unwrap();
    z.insert_json5("scouting/multicast/enabled", "false")
        .unwrap();
    setup(&mut z);
    let opened = tokio::time::timeout(Duration::from_secs(5), zenoh::open(z)).await;
    let Ok(Ok(session)) = opened else {
        return false;
    };
    tokio::time::sleep(Duration::from_millis(500)).await;
    session.info().routers_zid().await.count() > 0
}

/// Sets a client's TLS from `tls`, with or without its certificate.
fn client_tls(z: &mut zenoh::Config, tls: &c2_node::pki::Tls, with_cert: bool) {
    use base64::prelude::{BASE64_STANDARD, Engine as _};
    let b64 = |pem: &str| format!("\"{}\"", BASE64_STANDARD.encode(pem));
    let set = |key: &str| format!("transport/link/tls/{key}");
    z.insert_json5(&set("root_ca_certificate_base64"), &b64(&tls.ca))
        .unwrap();
    z.insert_json5(&set("verify_name_on_connect"), "false")
        .unwrap();
    if with_cert {
        // A client presents its certificate only with mTLS on its side too.
        z.insert_json5(&set("enable_mtls"), "true").unwrap();
        z.insert_json5(&set("connect_certificate_base64"), &b64(&tls.cert))
            .unwrap();
        z.insert_json5(&set("connect_private_key_base64"), &b64(&tls.key))
            .unwrap();
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn links_run_mutual_tls_and_turn_away_anyone_without_the_groups_certificate() {
    let ca = Ca::with_tls(SigningKey::from_bytes(&[7; 32]), "test").unwrap();
    let tls_config = |id: &str, role: &str, port: u16, connect: &[u16]| MeshConfig {
        group: "test".into(),
        identity: ca.identity(id, role, "test"),
        listen: vec![format!("tls/127.0.0.1:{port}")],
        connect: connect
            .iter()
            .map(|p| format!("tls/127.0.0.1:{p}"))
            .collect(),
    };
    let a = Node::new("asset-1");
    let _ma = Mesh::start(a.clone(), tls_config("asset-1", "asset", 17581, &[]))
        .await
        .unwrap();
    let b = Node::new("ops-1");
    let _mb = Mesh::start(b.clone(), tls_config("ops-1", "operator", 17582, &[17581]))
        .await
        .unwrap();
    assert!(eventually(10, async || peer_up(&b, "asset-1").await).await);
    a.apply(
        Workload,
        "asset-1/sim",
        publish(asset("alpha-1", "ALPHA-1")),
    )
    .await
    .unwrap();
    assert!(eventually(5, async || get(&b, "alpha-1").await.is_some()).await);

    // A client with the group's link certificate is let in: the check below means something.
    let member = ca.identity("ops-9", "operator", "test").tls.unwrap();
    assert!(admitted("tls/127.0.0.1:17582", |z| client_tls(z, &member, true)).await);
    // Plain TCP to a TLS port, TLS without a certificate, and a certificate from another CA are
    // all turned away.
    assert!(!admitted("tcp/127.0.0.1:17582", |_| {}).await);
    assert!(!admitted("tls/127.0.0.1:17582", |z| client_tls(z, &member, false)).await);
    let stranger = Ca::with_tls(SigningKey::from_bytes(&[7; 32]), "test")
        .unwrap()
        .identity("ops-9", "operator", "test")
        .tls
        .unwrap();
    let mut posing = stranger.clone();
    // It even trusts the group's link CA; it just can't show a certificate from it.
    posing.ca = member.ca.clone();
    assert!(!admitted("tls/127.0.0.1:17582", |z| client_tls(z, &posing, true)).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn zones_from_an_asset_node_are_not_taken() {
    let (a, _ma) = node("asset-1", "asset", 17553, &[]).await;
    let (b, mesh_b) = node("ops-1", "operator", 17554, &[17553]).await;
    assert!(eventually(6, async || peer_up(&b, "asset-1").await).await);
    a.apply(Workload, "asset-1/sim", publish(zone("z-1", "NO-GO")))
        .await
        .unwrap();
    // A plain durable entity from the same node still crosses.
    let note = Entity {
        no_expiry: true,
        ..asset("n-1", "NOTE")
    };
    a.apply(Workload, "asset-1/sim", publish(note))
        .await
        .unwrap();
    assert!(eventually(5, async || get(&b, "n-1").await.is_some()).await);
    let refused = async || mesh_b.rejected.load(std::sync::atomic::Ordering::Relaxed) > 0;
    assert!(eventually(5, refused).await);
    assert!(get(&b, "z-1").await.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_gateway_may_correct_but_not_give_orders() {
    let (a, _ma) = node("asset-1", "asset", 17591, &[]).await;
    let (g, _mg) = node("gw-1", "gateway", 17592, &[17591]).await;
    assert!(eventually(6, async || peer_up(&g, "asset-1").await).await);
    a.apply(Workload, "asset-1/sim", publish(track("trk-1")))
        .await
        .unwrap();
    a.apply(
        Workload,
        "asset-1/sim",
        publish(asset("alpha-1", "ALPHA-1")),
    )
    .await
    .unwrap();
    assert!(eventually(5, async || get(&g, "alpha-1").await.is_some()).await);

    // An edit a bridge brings in stands on the owner's node.
    let hostile = Entity {
        mil_view: Some(MilView {
            disposition: Disposition::Hostile as i32,
            ..Default::default()
        }),
        ..Default::default()
    };
    let classify = Body::OverrideEntity(OverrideEntity {
        entity_id: "trk-1".into(),
        field_path: "mil_view.disposition".into(),
        value: Some(hostile),
        ..Default::default()
    });
    g.apply(Operator, "gw-1/cot", classify).await.unwrap();
    let on_a = async || {
        let view = a.state.lock().await.store.get("trk-1");
        disposition(view) == Disposition::Hostile as i32
    };
    assert!(eventually(5, on_a).await);

    // An order from it is refused by the asset's node.
    let refused = g.apply(Operator, "gw-1/cot", hold()).await;
    assert_eq!(
        refused.unwrap_err(),
        "Not permitted: gateway nodes can't give orders"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn orders_go_to_the_assets_node_and_come_back_as_mirrors() {
    let (a, ma) = node("asset-1", "asset", 17477, &[]).await;
    let (b, _mb) = node("ops-1", "operator", 17478, &[17477]).await;
    assert!(eventually(6, async || peer_up(&b, "asset-1").await).await);
    a.apply(
        Workload,
        "asset-1/sim",
        publish(asset("alpha-1", "ALPHA-1")),
    )
    .await
    .unwrap();
    assert!(eventually(5, async || get(&b, "alpha-1").await.is_some()).await);

    // The order is created on A, which owns the asset, and mirrored to B.
    let id = b.apply(Operator, "ops-1/browser", hold()).await.unwrap();
    assert_eq!(task(&a, &id).await.unwrap().status(), TaskStatus::Created);
    assert!(eventually(5, async || task(&b, &id).await.is_some()).await);

    // The agent's progress on A reaches B.
    let mut sent = task(&a, &id).await.unwrap();
    sent.status = TaskStatus::Sent as i32;
    sent.status_version = 2;
    let update = Body::UpdateTask(UpdateTask { task: Some(sent) });
    a.apply(Workload, "asset-1/sim", update).await.unwrap();
    let sent_on_b = async || task(&b, &id).await.unwrap().status() == TaskStatus::Sent;
    assert!(eventually(5, sent_on_b).await);

    // A stop from B is A's to carry out.
    let cancel = Body::CancelTask(CancelTask {
        task_id: id.clone(),
    });
    b.apply(Operator, "ops-1/browser", cancel).await.unwrap();
    assert!(task(&a, &id).await.unwrap().cancel_requested);
    let flagged = async || task(&b, &id).await.unwrap().cancel_requested;
    assert!(eventually(5, flagged).await);

    // Both nodes hold the same history: who gave it, the agent's step, who asked it to stop.
    let read = |t: Task| {
        t.history
            .iter()
            .map(|e| (e.kind(), e.by.clone()))
            .collect::<Vec<_>>()
    };
    let want = vec![
        (TaskLogKind::Created, "ops-1/browser".to_string()),
        (TaskLogKind::Status, "asset-1/sim".to_string()),
        (TaskLogKind::CancelRequested, "ops-1/browser".to_string()),
    ];
    assert_eq!(read(task(&a, &id).await.unwrap()), want);
    assert_eq!(read(task(&b, &id).await.unwrap()), want);

    // With A gone, an order is held on B as pending, under B's own id, rather than refused.
    ma.close().await;
    assert!(eventually(10, async || !peer_up(&b, "asset-1").await).await);
    let held = b.apply(Operator, "ops-1/browser", hold()).await.unwrap();
    assert!(held.starts_with("ops-1~"));
    let on_b = task(&b, &held).await.unwrap();
    assert_eq!(on_b.delivery_state(), DeliveryState::Pending);
    assert_eq!(on_b.status_version, 0);
    assert!(task(&a, &held).await.is_none());
}

fn track(id: &str) -> Entity {
    Entity {
        ontology: Some(Ontology {
            template: Template::Track as i32,
            ..Default::default()
        }),
        ..asset(id, "TRK-001")
    }
}

fn disposition(node_view: Option<Entity>) -> i32 {
    node_view
        .and_then(|e| e.mil_view)
        .map(|m| m.disposition)
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn what_operators_make_reaches_a_node_that_was_away() {
    let (b, _mb) = node("ops-1", "operator", 17488, &[]).await;
    let (a, ma) = node("asset-1", "asset", 17487, &[17488]).await;
    assert!(eventually(6, async || peer_up(&b, "asset-1").await).await);

    // A classification made on B stands on A, where the sim reads it.
    a.apply(Workload, "asset-1/sim", publish(track("trk-1")))
        .await
        .unwrap();
    assert!(eventually(5, async || get(&b, "trk-1").await.is_some()).await);
    let hostile = Entity {
        mil_view: Some(MilView {
            disposition: Disposition::Hostile as i32,
            ..Default::default()
        }),
        ..Default::default()
    };
    let classify = Body::OverrideEntity(OverrideEntity {
        entity_id: "trk-1".into(),
        field_path: "mil_view.disposition".into(),
        value: Some(hostile),
        ..Default::default()
    });
    b.apply(Operator, "ops-1/browser", classify).await.unwrap();
    let on_a = async || {
        let view = a.state.lock().await.store.get("trk-1");
        disposition(view) == Disposition::Hostile as i32
    };
    assert!(eventually(5, on_a).await);

    // An alert raised on A is acknowledged from B, through A.
    let alert = Alert {
        alert_id: "run-alert-1".into(),
        detail: "CHARLIE-3 in NO-GO".into(),
        ..Default::default()
    };
    let raise = Body::PublishAlert(PublishAlert { alert: Some(alert) });
    a.apply(Workload, "asset-1/sim", raise).await.unwrap();
    let alert_on_b = async || b.state.lock().await.alerts.all().len() == 1;
    assert!(eventually(5, alert_on_b).await);
    let ack = Body::AcknowledgeAlert(AcknowledgeAlert {
        alert_id: "run-alert-1".into(),
    });
    b.apply(Operator, "ops-1/browser", ack).await.unwrap();
    assert!(a.state.lock().await.alerts.all()[0].acknowledged);
    let acked_on_b = async || b.state.lock().await.alerts.all()[0].acknowledged;
    assert!(eventually(5, acked_on_b).await);

    // A goes away; a zone is drawn on B meanwhile; a fresh A is sent it, and the correction.
    ma.close().await;
    assert!(eventually(10, async || !peer_up(&b, "asset-1").await).await);
    let zone = Entity {
        no_expiry: true,
        ..asset("z-1", "NO-GO")
    };
    let zone = Entity {
        ontology: Some(Ontology {
            template: Template::Geo as i32,
            ..Default::default()
        }),
        ..zone
    };
    b.apply(Operator, "ops-1/browser", publish(zone))
        .await
        .unwrap();
    let (a2, _ma2) = node("asset-1", "asset", 17489, &[17488]).await;
    assert!(eventually(10, async || get(&a2, "z-1").await.is_some()).await);
    // Zones are anyone's to edit; who drew it travels in its provenance.
    let (_, z) = get(&a2, "z-1").await.unwrap();
    assert_eq!(z.provenance.unwrap().integration_name, "ops-1/browser");
    let kept = a2.state.lock().await.store.all_corrections();
    assert_eq!(kept.len(), 1);
}

fn set_link(link: LinkImpairment) -> Body {
    Body::SetLinkImpairment(SetLinkImpairment {
        impairment: Some(link),
        node: String::new(),
    })
}

fn set_node_link(node: &str, link: LinkImpairment) -> Body {
    Body::SetLinkImpairment(SetLinkImpairment {
        impairment: Some(link),
        node: node.into(),
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cut_link_heals_and_a_slow_one_still_carries_orders() {
    let (a, _ma) = node("asset-1", "asset", 17497, &[]).await;
    let (b, _mb) = node("ops-1", "operator", 17498, &[17497]).await;
    assert!(eventually(6, async || peer_up(&b, "asset-1").await).await);
    a.apply(
        Workload,
        "asset-1/sim",
        publish(asset("alpha-1", "ALPHA-1")),
    )
    .await
    .unwrap();
    assert!(eventually(5, async || get(&b, "alpha-1").await.is_some()).await);

    // The setting reaches the other node, and with it cut, each sees the other go down.
    let cut = LinkImpairment {
        cut: true,
        ..Default::default()
    };
    b.apply(Operator, "ops-1/browser", set_link(cut))
        .await
        .unwrap();
    assert!(eventually(3, async || a.state.lock().await.link.cut).await);
    assert!(eventually(10, async || !peer_up(&b, "asset-1").await).await);
    let held = b.apply(Operator, "ops-1/browser", hold()).await.unwrap();
    assert_eq!(
        task(&b, &held).await.unwrap().delivery_state(),
        DeliveryState::Pending
    );
    assert!(task(&a, &held).await.is_none());

    // Healed onto a 9.6 kbps radio: back up.
    let radio = LinkImpairment {
        rate_bytes_per_s: 1200,
        latency_ms: 150,
        ..Default::default()
    };
    b.apply(Operator, "ops-1/browser", set_link(radio))
        .await
        .unwrap();
    assert!(eventually(10, async || peer_up(&b, "asset-1").await).await);

    // The held order is resent and A takes it under the same id; its copy replaces B's.
    b.deliver_waiting().await;
    assert!(task(&a, &held).await.is_some());
    let mirrored = async || task(&b, &held).await.is_some_and(|t| t.status_version >= 1);
    assert!(eventually(10, mirrored).await);

    // And a new order still goes through at once.
    let started = tokio::time::Instant::now();
    b.apply(Operator, "ops-1/browser", hold()).await.unwrap();
    assert!(started.elapsed() < Duration::from_secs(2));
}

fn zone(id: &str, name: &str) -> Entity {
    Entity {
        no_expiry: true,
        ontology: Some(Ontology {
            template: Template::Geo as i32,
            ..Default::default()
        }),
        ..asset(id, name)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn digests_send_only_what_differs() {
    use std::sync::atomic::Ordering::Relaxed;
    let (a, ma) = node("ops-1", "operator", 17507, &[]).await;
    for i in 0..10 {
        let z = zone(&format!("z-{i}"), "SHARED");
        a.apply(Operator, "ops-1/browser", publish(z))
            .await
            .unwrap();
    }
    let b = Node::new("asset-1");
    let mb = mesh_for(&b, "asset", 17508, &[17507]).await;
    assert!(eventually(10, async || b.state.lock().await.store.len() == 10).await);
    assert_eq!(ma.sent_on_request.load(Relaxed), 10);

    // B drops off, keeping its store; A renames one zone and adds one. B rejoins and is sent
    // just those two.
    mb.close().await;
    assert!(eventually(10, async || !peer_up(&a, "asset-1").await).await);
    a.apply(Operator, "ops-1/browser", publish(zone("z-3", "RENAMED")))
        .await
        .unwrap();
    a.apply(Operator, "ops-1/browser", publish(zone("z-new", "NEW")))
        .await
        .unwrap();
    let _mb2 = mesh_for(&b, "asset", 17509, &[17507]).await;
    assert!(eventually(10, async || b.state.lock().await.store.len() == 11).await);
    let renamed = async || {
        get(&b, "z-3")
            .await
            .is_some_and(|(_, e)| e.aliases.unwrap().name == "RENAMED")
    };
    assert!(eventually(5, renamed).await);
    assert_eq!(ma.sent_on_request.load(Relaxed), 12);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_reaches_another_through_a_relay() {
    let (a, _ma) = node("asset-1", "asset", 17517, &[]).await;
    let relay = Node::new("ops-1");
    let _mr = mesh_for(&relay, "operator", 17518, &[17517]).await;
    let (c, _mc) = node("ops-2", "operator", 17519, &[17518]).await;

    assert!(eventually(10, async || peer_up(&c, "asset-1").await).await);
    let via = async || {
        let st = c.state.lock().await;
        st.peers.get("asset-1").is_some_and(|p| p.via == "ops-1")
    };
    assert!(eventually(10, via).await);
    let direct = async || {
        let st = c.state.lock().await;
        st.peers
            .get("ops-1")
            .is_some_and(|p| p.up && p.via.is_empty())
    };
    assert!(eventually(5, direct).await);

    // The picture and orders cross two hops.
    a.apply(
        Workload,
        "asset-1/sim",
        publish(asset("alpha-1", "ALPHA-1")),
    )
    .await
    .unwrap();
    assert!(eventually(5, async || get(&c, "alpha-1").await.is_some()).await);
    let id = c.apply(Operator, "ops-2/browser", hold()).await.unwrap();
    assert!(task(&a, &id).await.is_some());
}

fn kind_of(e: &Entity) -> i32 {
    e.geo_details
        .as_ref()
        .map(|g| g.zone_kind)
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn two_operators_edit_one_zone_across_a_cut_and_keep_both_edits() {
    let (a, _ma) = node("ops-1", "operator", 17527, &[]).await;
    let (b, _mb) = node("ops-2", "operator", 17528, &[17527]).await;
    assert!(eventually(6, async || peer_up(&b, "ops-1").await).await);
    a.apply(Operator, "ops-1/browser", publish(zone("z-1", "NO-GO")))
        .await
        .unwrap();
    assert!(eventually(5, async || get(&b, "z-1").await.is_some()).await);

    let cut = LinkImpairment {
        cut: true,
        ..Default::default()
    };
    a.apply(Operator, "ops-1/browser", set_link(cut))
        .await
        .unwrap();
    assert!(eventually(3, async || b.state.lock().await.link.cut).await);

    // ops-1 renames it; ops-2, unaware, changes its kind (publishing the old name with it).
    a.apply(
        Operator,
        "ops-1/browser",
        publish(zone("z-1", "NO-GO NORTH")),
    )
    .await
    .unwrap();
    let mut rekinded = zone("z-1", "NO-GO");
    rekinded.geo_details = Some(GeoDetails {
        zone_kind: ZoneKind::Watch as i32,
        ..Default::default()
    });
    b.apply(Operator, "ops-2/browser", publish(rekinded))
        .await
        .unwrap();

    b.apply(
        Operator,
        "ops-2/browser",
        set_link(LinkImpairment::default()),
    )
    .await
    .unwrap();
    for n in [&a, &b] {
        let both = async || {
            get(n, "z-1").await.is_some_and(|(_, e)| {
                e.aliases.as_ref().unwrap().name == "NO-GO NORTH"
                    && kind_of(&e) == ZoneKind::Watch as i32
            })
        };
        assert!(eventually(10, both).await, "{} lacks an edit", n.node_id);
    }

    // A delete on one side reaches the other, and anti-entropy doesn't bring it back.
    let delete = Body::DeleteEntity(DeleteEntity {
        entity_id: "z-1".into(),
    });
    b.apply(Operator, "ops-2/browser", delete).await.unwrap();
    assert!(eventually(5, async || get(&a, "z-1").await.is_none()).await);
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(get(&a, "z-1").await.is_none() && get(&b, "z-1").await.is_none());
}

fn at(e: Entity, lat: f64, lon: f64) -> Entity {
    Entity {
        location: Some(Location {
            position: Some(Position {
                lat_deg: lat,
                lon_deg: lon,
                ..Default::default()
            }),
            ..Default::default()
        }),
        ..e
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_keeps_only_what_is_in_its_scope() {
    let (a, _ma) = node("asset-1", "asset", 17537, &[]).await;
    let (b, _mb) = node("ops-2", "operator", 17538, &[17537]).await;
    b.state.lock().await.scope = Some(Scope {
        km: 1.0,
        center: Some((31.05, -7.91)),
    });
    assert!(eventually(6, async || peer_up(&b, "asset-1").await).await);

    // One track 500 m from the centre, one 5 km away; and a durable entity with no position.
    let near = at(track("trk-near"), 31.0545, -7.91);
    let far = at(track("trk-far"), 31.095, -7.91);
    let note = Entity {
        no_expiry: true,
        ..asset("n-1", "NOTE")
    };
    for e in [near, far, note] {
        a.apply(Workload, "asset-1/sim", publish(e)).await.unwrap();
    }
    assert!(eventually(5, async || get(&b, "trk-near").await.is_some()).await);
    assert!(eventually(5, async || get(&b, "n-1").await.is_some()).await);
    assert!(get(&b, "trk-far").await.is_none());

    // The near track moves away: B lets it go.
    let mut moved = at(track("trk-near"), 31.095, -7.91);
    moved.provenance = Some(c2_node::pb::Provenance {
        source_update_time: Some(a.state.lock().await.clock.now()),
        ..Default::default()
    });
    a.apply(Workload, "asset-1/sim", publish(moved))
        .await
        .unwrap();
    assert!(eventually(5, async || get(&b, "trk-near").await.is_none()).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_node_cut_off_in_a_mesh_of_three_rejoins_and_all_agree() {
    let (a, _ma) = node("asset-1", "asset", 17547, &[]).await;
    let (o1, _m1) = node("ops-1", "operator", 17548, &[17547]).await;
    let (o2, _m2) = node("ops-2", "operator", 17549, &[17548]).await;
    for (n, peer) in [(&o2, "asset-1"), (&a, "ops-2"), (&o1, "ops-2")] {
        assert!(eventually(10, async || peer_up(n, peer).await).await);
    }
    a.apply(Workload, "asset-1/sim", publish(track("trk-1")))
        .await
        .unwrap();
    o1.apply(Operator, "ops-1/browser", publish(zone("z-1", "NO-GO")))
        .await
        .unwrap();
    for n in [&a, &o2] {
        assert!(eventually(5, async || get(n, "z-1").await.is_some()).await);
    }
    assert!(eventually(5, async || get(&o2, "trk-1").await.is_some()).await);

    // ops-1 cuts ops-2 off. Both other nodes lose it; it loses both.
    let cut = LinkImpairment {
        cut: true,
        ..Default::default()
    };
    o1.apply(Operator, "ops-1/browser", set_node_link("ops-2", cut))
        .await
        .unwrap();
    for (n, peer) in [
        (&o1, "ops-2"),
        (&a, "ops-2"),
        (&o2, "ops-1"),
        (&o2, "asset-1"),
    ] {
        assert!(
            eventually(10, async || !peer_up(n, peer).await).await,
            "{} still sees {peer}",
            n.node_id
        );
    }
    // The asset node itself is still reachable from ops-1.
    assert!(peer_up(&o1, "asset-1").await);

    // Both sides edit the same zone and classify the same track.
    o1.apply(
        Operator,
        "ops-1/browser",
        publish(zone("z-1", "NO-GO NORTH")),
    )
    .await
    .unwrap();
    let mut rekinded = zone("z-1", "NO-GO");
    rekinded.geo_details = Some(GeoDetails {
        zone_kind: ZoneKind::Watch as i32,
        ..Default::default()
    });
    o2.apply(Operator, "ops-2/browser", publish(rekinded))
        .await
        .unwrap();
    let classify = |d: Disposition| {
        Body::OverrideEntity(OverrideEntity {
            entity_id: "trk-1".into(),
            field_path: "mil_view.disposition".into(),
            value: Some(Entity {
                mil_view: Some(MilView {
                    disposition: d as i32,
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ..Default::default()
        })
    };
    o1.apply(Operator, "ops-1/browser", classify(Disposition::Suspicious))
        .await
        .unwrap();
    o2.apply(Operator, "ops-2/browser", classify(Disposition::Hostile))
        .await
        .unwrap();
    // Nothing crossed.
    let on_a = get(&a, "z-1").await.unwrap().1;
    assert_eq!(kind_of(&on_a), 0);

    // Heal: all three agree, both zone edits kept, the later classification standing.
    o1.apply(
        Operator,
        "ops-1/browser",
        set_node_link("ops-2", LinkImpairment::default()),
    )
    .await
    .unwrap();
    for n in [&a, &o1, &o2] {
        let agreed = async || {
            let zone_ok = get(n, "z-1").await.is_some_and(|(_, e)| {
                e.aliases.as_ref().unwrap().name == "NO-GO NORTH"
                    && kind_of(&e) == ZoneKind::Watch as i32
            });
            let view = n.state.lock().await.store.get("trk-1");
            zone_ok && disposition(view) == Disposition::Hostile as i32
        };
        if !eventually(15, agreed).await {
            let z = get(n, "z-1")
                .await
                .map(|(_, e)| (kind_of(&e), e.aliases.unwrap().name));
            let d = disposition(n.state.lock().await.store.get("trk-1"));
            let st = n.state.lock().await;
            let peers: Vec<_> = st.peers.iter().map(|(k, p)| (k.clone(), p.up)).collect();
            panic!(
                "{} did not converge: zone {z:?}, disposition {d}, peers {peers:?}, links {:?}",
                n.node_id, st.node_links
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_trail_asked_through_a_relay_comes_from_the_gateway() {
    let (a, _ma) = node("asset-1", "asset", 17593, &[]).await;
    let (b, _mb) = node("ops-1", "operator", 17594, &[17593]).await;
    let (g, mg) = node("gw-1", "gateway", 17595, &[17594]).await;
    let (c, _mc) = node("ops-2", "operator", 17596, &[17594]).await;
    let dir = tempfile::tempdir().unwrap();
    c2_node::history::spawn(g.clone(), dir.path().to_path_buf()).unwrap();
    assert!(eventually(10, async || peer_up(&c, "gw-1").await).await);

    // Three positions a second apart, as the gateway hears them.
    for i in 0..3 {
        let e = at(
            asset("alpha-1", "ALPHA-1"),
            31.0 + f64::from(i) / 100.0,
            -7.9,
        );
        a.apply(Workload, "asset-1/sim", publish(e)).await.unwrap();
        tokio::time::sleep(Duration::from_millis(1_100)).await;
    }
    let held = async || {
        let q = QueryHistory {
            entity_id: "alpha-1".into(),
            ..Default::default()
        };
        g.query_history("gw-1/test", q)
            .await
            .is_ok_and(|r| r.points.len() == 3)
    };
    assert!(eventually(5, held).await);

    // ops-2 has no history and no link to gw-1: ops-1 carries the question and the answer.
    let q = QueryHistory {
        entity_id: "alpha-1".into(),
        ..Default::default()
    };
    let direct = g.query_history("gw-1/test", q.clone()).await.unwrap();
    let relayed = c.query_history("ops-2/browser", q.clone()).await.unwrap();
    assert_eq!(relayed.gateway, "gw-1");
    assert_eq!(relayed.points, direct.points);
    let lats: Vec<f64> = relayed
        .points
        .iter()
        .map(|p| p.position.unwrap().lat_deg)
        .collect();
    assert_eq!(lats, [31.0, 31.01, 31.02]);

    // Without a gateway there is no history, and the picture is untouched.
    mg.close().await;
    assert!(eventually(10, async || !peer_up(&b, "gw-1").await).await);
    let gone = b.query_history("ops-1/browser", q).await;
    assert_eq!(gone.unwrap_err(), "History unavailable");
    assert!(get(&b, "alpha-1").await.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_can_still_be_asked_after_the_peer_it_dials_restarts() {
    let (b, mb) = node("ops-1", "operator", 17598, &[]).await;
    let (g, _mg) = node("gw-1", "gateway", 17597, &[17598]).await;
    let dir = tempfile::tempdir().unwrap();
    c2_node::history::spawn(g.clone(), dir.path().to_path_buf()).unwrap();
    assert!(eventually(10, async || peer_up(&b, "gw-1").await).await);
    let q = QueryHistory {
        entity_id: "alpha-1".into(),
        ..Default::default()
    };
    assert!(b.query_history("ops-1/browser", q.clone()).await.is_ok());

    // ops-1 goes away and a new one comes up on the same port; the gateway dials it again.
    mb.close().await;
    drop(b);
    tokio::time::sleep(Duration::from_secs(2)).await;
    let (b2, _mb2) = node("ops-1", "operator", 17598, &[]).await;
    assert!(eventually(20, async || peer_up(&b2, "gw-1").await).await);
    let asked = async || b2.query_history("ops-1/browser", q.clone()).await.is_ok();
    assert!(
        eventually(10, asked).await,
        "the new ops-1 can't reach gw-1's queryable"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn an_object_is_fetched_through_a_relay_and_kept() {
    // asset-1 — ops-1 — ops-2: ops-2 has no link to the node holding the picture.
    let (a, _ma) = node("asset-1", "asset", 17631, &[]).await;
    let (b, _mb) = node("ops-1", "operator", 17632, &[17631]).await;
    let (c, _mc) = node("ops-2", "operator", 17633, &[17632]).await;
    assert!(
        eventually(6, async || peer_up(&b, "asset-1").await
            && peer_up(&c, "ops-1").await)
        .await
    );

    let jpeg = b"\xff\xd8\xff a picture".to_vec();
    let id = a.put_object(&jpeg, "image/jpeg").await.unwrap();
    assert_eq!(c.local_object(&id).await, None);
    assert!(eventually(10, async || c.object(&id).await.is_some()).await);
    assert_eq!(c.object(&id).await, Some(("image/jpeg".to_string(), jpeg)));
    // Kept: asked again, ops-2 answers from its own copy.
    assert!(c.local_object(&id).await.is_some());
    // Nobody holds this one: no answer, after the wait.
    assert_eq!(c.object(&"0".repeat(64)).await, None);
}

fn team(id: &str, name: &str, members: &[&str]) -> Entity {
    Entity {
        entity_id: id.into(),
        ontology: Some(Ontology {
            template: Template::Team as i32,
            ..Default::default()
        }),
        aliases: Some(Aliases {
            name: name.into(),
            ..Default::default()
        }),
        team: Some(c2_node::pb::Team {
            member_ids: members.iter().map(|m| m.to_string()).collect(),
        }),
        ..Default::default()
    }
}

fn members_of(e: &Entity) -> Vec<String> {
    e.team
        .as_ref()
        .map(|t| t.member_ids.clone())
        .unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_team_made_on_one_operator_reaches_the_other_and_both_keep_their_additions() {
    let (a, _ma) = node("ops-1", "operator", 17641, &[]).await;
    let (b, _mb) = node("ops-2", "operator", 17642, &[17641]).await;
    assert!(eventually(6, async || peer_up(&b, "ops-1").await).await);
    a.apply(
        Operator,
        "ops-1/browser",
        publish(team("t-1", "HAWK", &["a2", "a7"])),
    )
    .await
    .unwrap();
    assert!(eventually(5, async || get(&b, "t-1").await.is_some()).await);

    // A workload may not make teams.
    let refused = a
        .apply(Workload, "ops-1/sim", publish(team("t-2", "X", &["a1"])))
        .await;
    assert!(refused.is_err());

    let cut = LinkImpairment {
        cut: true,
        ..Default::default()
    };
    a.apply(Operator, "ops-1/browser", set_link(cut))
        .await
        .unwrap();
    assert!(eventually(3, async || b.state.lock().await.link.cut).await);
    // Each adds an asset of their own while apart, and ops-2 renames it.
    a.apply(
        Operator,
        "ops-1/browser",
        publish(team("t-1", "HAWK", &["a2", "a7", "a3"])),
    )
    .await
    .unwrap();
    b.apply(
        Operator,
        "ops-2/browser",
        publish(team("t-1", "FALCON", &["a2", "a7", "a4"])),
    )
    .await
    .unwrap();
    b.apply(
        Operator,
        "ops-2/browser",
        set_link(LinkImpairment::default()),
    )
    .await
    .unwrap();
    for n in [&a, &b] {
        let both = async || {
            get(n, "t-1").await.is_some_and(|(_, e)| {
                e.aliases.as_ref().unwrap().name == "FALCON"
                    && members_of(&e) == ["a2", "a3", "a4", "a7"]
            })
        };
        assert!(eventually(10, both).await, "{} lacks an edit", n.node_id);
    }

    // Disbanding it on one side takes it off the other.
    let delete = Body::DeleteEntity(DeleteEntity {
        entity_id: "t-1".into(),
    });
    a.apply(Operator, "ops-1/browser", delete).await.unwrap();
    assert!(eventually(5, async || get(&b, "t-1").await.is_none()).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_order_for_later_starts_on_time_on_the_assets_node_with_the_operator_cut_off() {
    let (a, _ma) = node("asset-1", "asset", 17643, &[]).await;
    let (b, _mb) = node("ops-1", "operator", 17644, &[17643]).await;
    assert!(eventually(6, async || peer_up(&b, "asset-1").await).await);
    a.apply(
        Workload,
        "asset-1/sim",
        publish(asset("alpha-1", "ALPHA-1")),
    )
    .await
    .unwrap();
    assert!(eventually(5, async || get(&b, "alpha-1").await.is_some()).await);

    let start = Node::now_ms() + 3_000;
    let Body::CreateTask(mut later) = hold() else {
        unreachable!()
    };
    later.start_time = Some(prost_types::Timestamp {
        seconds: start / 1000,
        nanos: (start % 1000) as i32 * 1_000_000,
    });
    let id = b
        .apply(Operator, "ops-1/browser", Body::CreateTask(later))
        .await
        .unwrap();
    let scheduled = async || {
        task(&a, &id)
            .await
            .is_some_and(|t| t.status() == TaskStatus::Scheduled)
    };
    assert!(
        eventually(5, scheduled).await,
        "kept on the asset's node as Scheduled"
    );

    // The operator's node goes off the air before it is due.
    let cut = LinkImpairment {
        cut: true,
        ..Default::default()
    };
    b.apply(Operator, "ops-1/browser", set_node_link("ops-1", cut))
        .await
        .unwrap();
    a.deliver_waiting().await;
    assert_eq!(
        task(&a, &id).await.unwrap().status(),
        TaskStatus::Scheduled,
        "not before its time"
    );

    tokio::time::sleep(Duration::from_millis(
        (start - Node::now_ms()).max(0) as u64 + 100,
    ))
    .await;
    a.apply(
        Workload,
        "asset-1/sim",
        publish(asset("alpha-1", "ALPHA-1")),
    )
    .await
    .unwrap();
    a.deliver_waiting().await;
    let started = task(&a, &id).await.unwrap();
    assert_eq!(started.status(), TaskStatus::Created);
    assert_eq!(started.delivery_state(), DeliveryState::Delivered);
    assert_eq!(
        started.history.last().map(|e| e.detail.as_str()),
        Some("Its start time")
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rule_made_by_an_operator_reaches_the_asset_node_that_runs_it() {
    let (a, _ma) = node("asset-1", "asset", 17645, &[]).await;
    let (b, _mb) = node("ops-1", "operator", 17646, &[17645]).await;
    assert!(eventually(6, async || peer_up(&b, "asset-1").await).await);
    let rule = Entity {
        entity_id: "r-1".into(),
        ontology: Some(Ontology {
            template: Template::Rule as i32,
            ..Default::default()
        }),
        rule: Some(c2_node::pb::Rule {
            zone_id: "z-1".into(),
            enabled: true,
            ..Default::default()
        }),
        ..Default::default()
    };
    b.apply(Operator, "ops-1/browser", publish(rule))
        .await
        .unwrap();
    let there = async || {
        a.state
            .lock()
            .await
            .rules
            .get("r-1")
            .is_some_and(|d| c2_node::rules::rule(d).enabled)
    };
    assert!(eventually(5, there).await);
}

#[tokio::test(flavor = "multi_thread")]
async fn an_order_for_later_is_moved_on_its_own_node_or_where_it_is_held_and_keeps_its_new_time() {
    use c2_node::pb::RescheduleTask;
    use c2_node::tasks::{ms, timestamp};
    let (a, _ma) = node("asset-1", "asset", 17661, &[]).await;
    let (b, _mb) = node("ops-1", "operator", 17662, &[17661]).await;
    assert!(eventually(6, async || peer_up(&b, "asset-1").await).await);
    a.apply(
        Workload,
        "asset-1/sim",
        publish(asset("alpha-1", "ALPHA-1")),
    )
    .await
    .unwrap();
    assert!(eventually(5, async || get(&b, "alpha-1").await.is_some()).await);
    let hour = 3_600_000;
    let later = |start: i64| {
        let Body::CreateTask(mut c) = hold() else {
            unreachable!()
        };
        c.start_time = Some(timestamp(start));
        Body::CreateTask(c)
    };
    let to = |id: &str, start: i64| RescheduleTask {
        task_id: id.into(),
        start_time: Some(timestamp(start)),
        complete_before: None,
    };
    let start_on = async |n: &Node, id: &str| {
        task(n, id)
            .await
            .and_then(|t| t.start_time.as_ref().map(ms))
            .unwrap_or(0)
    };

    // An order is named on the operator's node before it goes: sent again, as when its answer was lost
    // and it was held and resent, it is the same order, not a second one.
    let given = b.apply(Operator, "ops-1/browser", hold()).await.unwrap();
    assert!(
        given.starts_with("ops-1~"),
        "named where it was given: {given}"
    );
    let count = async || a.state.lock().await.tasks.all().len();
    let before = count().await;
    let Body::CreateTask(mut again) = hold() else {
        unreachable!()
    };
    again.task_id = given.clone();
    let resent = a
        .apply(Operator, "ops-1/browser", Body::CreateTask(again))
        .await
        .unwrap();
    assert_eq!(resent, given);
    assert_eq!(count().await, before, "given twice");

    // Given from the operator's node, it is kept on the asset's: moved from the operator's, it
    // moves there, and the operator's copy follows.
    let now = Node::now_ms();
    let id = b
        .apply(Operator, "ops-1/browser", later(now + hour))
        .await
        .unwrap();
    assert!(eventually(5, async || task(&a, &id).await.is_some()).await);
    // As an operator would: moving what their own node shows them.
    assert!(eventually(5, async || task(&b, &id).await.is_some()).await);
    b.reschedule(Operator, "ops-1/browser", to(&id, now + 2 * hour))
        .await
        .unwrap();
    assert_eq!(start_on(&a, &id).await, now + 2 * hour);
    assert!(eventually(5, async || start_on(&b, &id).await == now + 2 * hour).await);
    let moved = task(&a, &id).await.unwrap();
    assert_eq!(
        moved.history.last().unwrap().kind(),
        TaskLogKind::Rescheduled
    );
    assert_eq!(moved.history.last().unwrap().by, "ops-1/browser");

    // Cut off, an order for later is held on the operator's node; moved there, it reaches the
    // asset's node with its new time once the link is back.
    let cut = LinkImpairment {
        cut: true,
        ..Default::default()
    };
    b.apply(Operator, "ops-1/browser", set_link(cut))
        .await
        .unwrap();
    assert!(eventually(10, async || !peer_up(&b, "asset-1").await).await);
    let held = b
        .apply(Operator, "ops-1/browser", later(now + hour))
        .await
        .unwrap();
    assert!(held.starts_with("ops-1~"));
    b.reschedule(Operator, "ops-1/browser", to(&held, now + 3 * hour))
        .await
        .unwrap();
    assert_eq!(start_on(&b, &held).await, now + 3 * hour);
    b.apply(
        Operator,
        "ops-1/browser",
        set_link(LinkImpairment::default()),
    )
    .await
    .unwrap();
    assert!(eventually(10, async || peer_up(&b, "asset-1").await).await);
    b.deliver_waiting().await;
    assert!(eventually(5, async || start_on(&a, &held).await == now + 3 * hour).await);
    assert_eq!(
        task(&a, &held).await.unwrap().status(),
        TaskStatus::Scheduled
    );
}

/// Waits up to `secs` for an event `pick` takes.
async fn next_event<T>(
    rx: &mut tokio::sync::broadcast::Receiver<Arc<Event>>,
    secs: u64,
    pick: impl Fn(&Event) -> Option<T>,
) -> Option<T> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(left, rx.recv()).await {
            Ok(Ok(e)) => {
                if let Some(t) = pick(&e) {
                    return Some(t);
                }
            }
            Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => {}
            _ => return None,
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_operator_talks_to_another_nodes_agent_over_the_mesh() {
    use c2_node::pb::{AgentAsk, AgentAuthority, AgentEvent, AgentEventKind, AgentReport, Hello};
    let (a, ma) = node("asset-1", "asset", 17671, &[]).await;
    let (b, _mb) = node("ops-1", "operator", 17672, &[17671]).await;
    assert!(eventually(6, async || peer_up(&b, "asset-1").await).await);
    let hello = Hello {
        role: c2_node::pb::ClientRole::Agent as i32,
        name: "agent".into(),
        model: "script".into(),
        authority: AgentAuthority::Look as i32,
        qualification: "Not qualified: looks only".into(),
        score: 0,
        total: 0,
    };
    a.seat_agent("asset-1/agent", &hello).unwrap();

    // The operator's node hears of it, with its node and role.
    let seen = async || {
        b.agent_presences()
            .iter()
            .any(|p| p.up && p.node_id == "asset-1" && p.role == "asset" && p.model == "script")
    };
    assert!(eventually(6, seen).await, "{:?}", b.agent_presences());
    assert_eq!(b.agent_presences()[0].node_id, "ops-1");

    // An ask for it goes there, as the operator's.
    let mut on_a = a.events.subscribe();
    let mut on_b = b.events.subscribe();
    let ask = AgentAsk {
        text: "What is in your sensor's view?".into(),
        node_id: "asset-1".into(),
        ..Default::default()
    };
    let id = b.ask_agent_at("ops-1/browser", ask).await.unwrap();
    assert!(id.starts_with("conv-asset-1-"), "{id}");
    let asker = next_event(&mut on_a, 5, |e| match e {
        Event::AgentRequest(r) => Some(r.asker.clone()),
        _ => None,
    })
    .await;
    assert_eq!(asker.as_deref(), Some("ops-1/browser"));

    // What it says comes back to the asker's node, saying whose agent said it.
    let answer = AgentEvent {
        conversation_id: id.clone(),
        asker: "ops-1/browser".into(),
        kind: AgentEventKind::Answer as i32,
        text: "Nothing new.".into(),
        ..Default::default()
    };
    a.agent_report(
        "asset-1/agent",
        AgentReport {
            event: Some(answer),
            jobs: None,
        },
    )
    .await
    .unwrap();
    let heard = next_event(&mut on_b, 5, |e| match e {
        Event::AgentEvent(e) if e.kind == AgentEventKind::Answer as i32 => Some(e.clone()),
        _ => None,
    })
    .await
    .expect("the answer reached ops-1");
    assert_eq!(heard.node_id, "asset-1");
    assert_eq!(heard.text, "Nothing new.");

    // Its agent gone, the operator's node hears that too.
    a.unseat_agent("asset-1/agent");
    let gone = async || b.agent_presences().iter().all(|p| p.node_id != "asset-1");
    assert!(eventually(6, gone).await);

    // Out of reach, an ask is refused at once.
    a.seat_agent("asset-1/agent", &hello).unwrap();
    ma.close().await;
    assert!(eventually(10, async || !peer_up(&b, "asset-1").await).await);
    let ask = AgentAsk {
        text: "hello".into(),
        node_id: "asset-1".into(),
        ..Default::default()
    };
    assert_eq!(
        b.ask_agent_at("ops-1/browser", ask).await.unwrap_err(),
        "asset-1 is unreachable"
    );
    assert!(b.agent_presences().iter().all(|p| p.node_id != "asset-1"));
}

/// An order to hold for `asset`.
fn hold_for(asset: &str) -> Body {
    let Body::CreateTask(mut c) = hold() else {
        unreachable!()
    };
    c.assignee_id = asset.into();
    Body::CreateTask(c)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_assets_agent_orders_its_own_asset_and_nothing_else() {
    use c2_node::pb::{AgentAuthority, Hello};
    let (a, _ma) = node("asset-1", "asset", 17673, &[]).await;
    let (b, _mb) = node("asset-2", "asset", 17674, &[17673]).await;
    assert!(eventually(6, async || peer_up(&a, "asset-2").await).await);
    a.apply(
        Workload,
        "asset-1/sim",
        publish(asset("alpha-1", "ALPHA-1")),
    )
    .await
    .unwrap();
    b.apply(Workload, "asset-2/sim", publish(asset("golf-7", "GOLF-7")))
        .await
        .unwrap();
    let hello = Hello {
        role: c2_node::pb::ClientRole::Agent as i32,
        name: "agent".into(),
        model: "script".into(),
        authority: AgentAuthority::Act as i32,
        ..Default::default()
    };
    b.seat_agent("asset-2/agent", &hello).unwrap();
    let change = |body| b.agent_change("asset-2/agent", "ops-1/browser", body);

    // Its own vehicle: given, as the operator's, by the agent.
    let id = change(hold_for("golf-7")).await.unwrap().0;
    let by = task(&b, &id)
        .await
        .unwrap()
        .provenance
        .unwrap()
        .integration_name;
    assert_eq!(by, "asset-2/agent for ops-1/browser");
    // Another node's asset: refused, saying which is its own.
    assert_eq!(
        change(hold_for("alpha-1")).await.unwrap_err(),
        "This agent orders only its own: GOLF-7"
    );
    // The operators' picture: not its to change.
    let zone = publish(Entity {
        entity_id: "zone-x".into(),
        ontology: Some(Ontology {
            template: Template::Geo as i32,
            ..Default::default()
        }),
        ..Default::default()
    });
    assert!(
        change(zone)
            .await
            .unwrap_err()
            .contains("only gives and stops")
    );
    // Asked in words, it asks before each change, whatever mode the operator picked.
    let mut on_b = b.events.subscribe();
    let ask = c2_node::pb::AgentAsk {
        text: "hold".into(),
        mode: c2_node::pb::AgentMode::Own as i32,
        ..Default::default()
    };
    b.ask_agent("ops-1/browser", ask).unwrap();
    let mode = next_event(&mut on_b, 5, |e| match e {
        Event::AgentRequest(r) => Some(r.mode),
        _ => None,
    })
    .await;
    assert_eq!(mode, Some(c2_node::pb::AgentMode::Each as i32));
}

/// A job for `asset`: on its own, at most `max` orders.
fn job_for(asset: &str, max: u32) -> CreateTask {
    CreateTask {
        assignee_id: asset.into(),
        spec: Some(TaskSpec {
            spec: Some(task_spec::Spec::Job(c2_node::pb::Job {
                intent: "Watch AO".into(),
                asset_ids: vec![asset.into()],
                max_orders: max,
                on_its_own: true,
                ..Default::default()
            })),
        }),
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_goes_to_the_assets_agent_which_works_within_it() {
    use c2_node::pb::{AgentAuthority, AgentEvent, AgentEventKind, AgentReport, Hello};
    let (a, _ma) = node("asset-2", "asset", 17675, &[]).await;
    let (b, _mb) = node("ops-1", "operator", 17676, &[17675]).await;
    // What hands a job to the agent, every couple of seconds.
    c2_node::node::spawn_delivery(a.clone());
    assert!(
        eventually(6, async || peer_up(&b, "asset-2").await
            && peer_up(&a, "ops-1").await)
        .await
    );
    let seen = async || {
        a.apply(Workload, "asset-2/sim", publish(asset("golf-7", "GOLF-7")))
            .await
            .unwrap();
        b.apply(Workload, "ops-1/sim", publish(asset("other-1", "OTHER-1")))
            .await
            .unwrap();
        get(&b, "golf-7").await.is_some()
    };
    assert!(eventually(10, seen).await);

    // No agent there yet: refused, saying so.
    let give = |c: CreateTask| b.order(Operator, "ops-1/browser", c);
    assert_eq!(
        give(job_for("golf-7", 1)).await.unwrap_err(),
        "GOLF-7 has no agent"
    );
    let mut hello = Hello {
        role: c2_node::pb::ClientRole::Agent as i32,
        name: "agent".into(),
        model: "script".into(),
        authority: AgentAuthority::Look as i32,
        ..Default::default()
    };
    a.seat_agent("asset-2/agent", &hello).unwrap();
    let looks = async || {
        give(job_for("golf-7", 1)).await.err().as_deref() == Some("GOLF-7's agent may only look")
    };
    assert!(eventually(6, looks).await);
    a.unseat_agent("asset-2/agent");
    hello.authority = AgentAuthority::Act as i32;
    a.seat_agent("asset-2/agent", &hello).unwrap();
    let mut on_a = a.events.subscribe();
    let given = async || give(job_for("golf-7", 1)).await.ok().map(|(id, _)| id);
    let mut id = None;
    for _ in 0..30 {
        id = given().await;
        if id.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let id = id.expect("the job was taken");

    // It reaches the asset's agent, on its own, and is executing.
    let request = next_event(&mut on_a, 8, |e| match e {
        Event::AgentRequest(r) if r.job_id == id => Some(r.clone()),
        _ => None,
    })
    .await
    .expect("the agent was handed the job");
    assert_eq!(request.asker, "ops-1/browser");
    assert_eq!(request.mode, c2_node::pb::AgentMode::Own as i32);
    assert!(request.text.starts_with(
        "Watch AO

This is a job for you, GOLF-7's agent"
    ));
    let executing = async || {
        task(&b, &id)
            .await
            .is_some_and(|t| t.status() == TaskStatus::Executing)
    };
    assert!(eventually(6, executing).await);

    // Its orders are its children, held to its limits: one order, then no more (a hold is never counted).
    let child = |asset: &str| {
        Body::CreateTask(CreateTask {
            assignee_id: asset.into(),
            spec: Some(TaskSpec {
                spec: Some(task_spec::Spec::ReturnToBase(Default::default())),
            }),
            parent_task_id: id.clone(),
            ..Default::default()
        })
    };
    let change = |body| a.agent_change("asset-2/agent", "ops-1/browser", body);
    let first = change(child("golf-7")).await.unwrap().0;
    assert_eq!(
        change(child("golf-7")).await.unwrap_err(),
        "The job's 1 orders are given"
    );
    // A job is not the asset's live order: its own order didn't replace it.
    assert_eq!(task(&a, &id).await.unwrap().status(), TaskStatus::Executing);

    // What the agent says along the way is the job's report, which reaches the giver's node.
    let note = AgentEvent {
        conversation_id: id.clone(),
        asker: "ops-1/browser".into(),
        kind: AgentEventKind::Note as i32,
        text: "Orbiting AO; nothing new".into(),
        ..Default::default()
    };
    a.agent_report(
        "asset-2/agent",
        AgentReport {
            event: Some(note),
            jobs: None,
        },
    )
    .await
    .unwrap();
    let reported = async || {
        task(&b, &id).await.is_some_and(|t| {
            t.history
                .iter()
                .any(|h| h.kind() == TaskLogKind::Report && h.detail == "Orbiting AO; nothing new")
        })
    };
    assert!(eventually(6, reported).await);

    // Stopped by the giver: the job ends, its agent is told, and its order stops.
    let cancel = Body::CancelTask(CancelTask {
        task_id: id.clone(),
    });
    b.apply(Operator, "ops-1/browser", cancel).await.unwrap();
    let steer = next_event(&mut on_a, 8, |e| match e {
        Event::AgentSteer(s) if s.conversation_id == id && s.stop => Some(s.clone()),
        _ => None,
    })
    .await;
    assert!(steer.is_some(), "the agent was told to stop");
    let ended = task(&a, &id).await.unwrap();
    assert_eq!(ended.status(), TaskStatus::DoneNotOk);
    assert_eq!(ended.error.unwrap().message, "Stopped by ops-1/browser");
    assert!(
        task(&a, &first).await.unwrap().cancel_requested
            || c2_node::tasks::is_terminal(task(&a, &first).await.unwrap().status())
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_job_carries_on_through_a_cut_and_what_it_said_comes_back() {
    use c2_node::pb::{AgentAuthority, AgentEvent, AgentEventKind, AgentReport, Hello};
    let (a, _ma) = node("asset-2", "asset", 17677, &[]).await;
    let (b, _mb) = node("ops-1", "operator", 17678, &[17677]).await;
    c2_node::node::spawn_delivery(a.clone());
    c2_node::node::spawn_delivery(b.clone());
    assert!(
        eventually(6, async || peer_up(&b, "asset-2").await
            && peer_up(&a, "ops-1").await)
        .await
    );
    let seen = async || {
        a.apply(Workload, "asset-2/sim", publish(asset("golf-7", "GOLF-7")))
            .await
            .unwrap();
        get(&b, "golf-7").await.is_some()
    };
    assert!(eventually(10, seen).await);
    let hello = Hello {
        role: c2_node::pb::ClientRole::Agent as i32,
        name: "agent".into(),
        model: "script".into(),
        authority: AgentAuthority::Act as i32,
        ..Default::default()
    };
    a.seat_agent("asset-2/agent", &hello).unwrap();

    // A job of one order that ends in 20 s.
    let until = Node::now_ms() + 20_000;
    let mut job = job_for("golf-7", 1);
    if let Some(TaskSpec {
        spec: Some(task_spec::Spec::Job(j)),
    }) = job.spec.as_mut()
    {
        j.until_ms = until;
    }
    job.complete_before = Some(c2_node::tasks::timestamp(until));
    let mut id = None;
    for _ in 0..30 {
        id = b
            .order(Operator, "ops-1/browser", job.clone())
            .await
            .ok()
            .map(|(id, _)| id);
        if id.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let id = id.expect("the job was taken");
    let executing = async || {
        task(&a, &id)
            .await
            .is_some_and(|t| t.status() == TaskStatus::Executing)
    };
    assert!(eventually(6, executing).await);

    // Cut off: the asset's node hears no operator.
    let cut = LinkImpairment {
        cut: true,
        ..Default::default()
    };
    b.apply(Operator, "ops-1/browser", set_link(cut))
        .await
        .unwrap();
    assert!(eventually(10, async || !peer_up(&a, "ops-1").await).await);

    // A hold is always the agent's to give under its job, past its count.
    let child = |spec: task_spec::Spec| {
        Body::CreateTask(CreateTask {
            assignee_id: "golf-7".into(),
            spec: Some(TaskSpec { spec: Some(spec) }),
            parent_task_id: id.clone(),
            ..Default::default()
        })
    };
    let change = |body| a.agent_change("asset-2/agent", "ops-1/browser", body);
    change(child(task_spec::Spec::ReturnToBase(Default::default())))
        .await
        .unwrap();
    change(child(task_spec::Spec::Hold(Hold {}))).await.unwrap();
    change(child(task_spec::Spec::Hold(Hold {}))).await.unwrap();

    // What it says meanwhile is the job's report, marked as said cut off.
    let say = async |text: &str| {
        let e = AgentEvent {
            conversation_id: id.clone(),
            asker: "ops-1/browser".into(),
            kind: AgentEventKind::Note as i32,
            text: text.into(),
            ..Default::default()
        };
        let r = AgentReport {
            event: Some(e),
            jobs: None,
        };
        a.agent_report("asset-2/agent", r).await.unwrap();
    };
    say("Holding over AO").await;
    let marked = |t: &Task, text: &str| {
        t.history
            .iter()
            .any(|h| h.kind() == TaskLogKind::Report && h.detail == text && h.cut_off)
    };
    assert!(marked(&task(&a, &id).await.unwrap(), "Holding over AO"));

    // Its model not answering is a problem on the asset, until it says anything else.
    let problem = async || {
        let st = a.state.lock().await;
        st.store
            .snapshot()
            .into_iter()
            .find(|e| e.entity_id == "golf-7")
            .and_then(|e| e.problems)
            .is_some_and(|p| p.problems.iter().any(|p| p.id == "agent"))
    };
    say(&format!("{}: holding", c2_node::jobs::MODEL_DOWN)).await;
    assert!(eventually(6, problem).await);
    say("My model is answering again").await;
    assert!(eventually(6, async || !problem().await).await);

    // Healed: the reports reach the giver's node marked, and what the agent said comes in order.
    let mut on_b = b.events.subscribe();
    b.apply(
        Operator,
        "ops-1/browser",
        set_link(LinkImpairment::default()),
    )
    .await
    .unwrap();
    let relayed = next_event(&mut on_b, 15, |e| match e {
        Event::AgentEvent(e) if e.text == "Holding over AO" => Some(e.node_id.clone()),
        _ => None,
    })
    .await;
    assert_eq!(
        relayed.as_deref(),
        Some("asset-2"),
        "what it said while cut off came back"
    );
    let reported = async || {
        task(&b, &id)
            .await
            .is_some_and(|t| marked(&t, "Holding over AO"))
    };
    assert!(eventually(10, reported).await);

    // Its time up, the job ends on the asset's node and the asset goes home.
    let home = async || {
        let st = a.state.lock().await;
        st.tasks.all().into_iter().any(|t| {
            t.assignee_id == "golf-7"
                && matches!(
                    t.spec.as_ref().and_then(|s| s.spec.as_ref()),
                    Some(task_spec::Spec::ReturnToBase(_))
                )
                && t.provenance
                    .as_ref()
                    .is_some_and(|p| p.integration_name == "asset-2/node")
        })
    };
    assert!(eventually(30, home).await, "sent home at the job's end");
    assert_eq!(task(&a, &id).await.unwrap().status(), TaskStatus::DoneOk);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_teams_job_has_a_lead_and_another_takes_over_when_it_is_lost() {
    use c2_node::pb::{AgentAuthority, Hello};
    let (ops, _mo) = node("ops-1", "operator", 17681, &[]).await;
    let (a1, _m1) = node("asset-1", "asset", 17682, &[17681]).await;
    let (a2, _m2) = node("asset-2", "asset", 17683, &[17681]).await;
    let (a3, _m3) = node("asset-3", "asset", 17684, &[17681]).await;
    for n in [&ops, &a1, &a2, &a3] {
        c2_node::node::spawn_delivery(n.clone());
    }
    for (n, peer) in [
        (&ops, "asset-1"),
        (&ops, "asset-2"),
        (&ops, "asset-3"),
        (&a3, "asset-2"),
        (&a2, "asset-1"),
    ] {
        assert!(
            eventually(10, async || peer_up(n, peer).await).await,
            "{peer}"
        );
    }
    let hello = Hello {
        role: c2_node::pb::ClientRole::Agent as i32,
        name: "agent".into(),
        model: "script".into(),
        authority: AgentAuthority::Act as i32,
        ..Default::default()
    };
    a2.seat_agent("asset-2/agent", &hello).unwrap();
    a3.seat_agent("asset-3/agent", &hello).unwrap();
    let everywhere = async || {
        a1.apply(
            Workload,
            "asset-1/sim",
            publish(asset("hotel-8", "HOTEL-8")),
        )
        .await
        .unwrap();
        a1.apply(
            Workload,
            "asset-1/sim",
            publish(asset("india-9", "INDIA-9")),
        )
        .await
        .unwrap();
        a2.apply(Workload, "asset-2/sim", publish(asset("golf-7", "GOLF-7")))
            .await
            .unwrap();
        a3.apply(
            Workload,
            "asset-3/sim",
            publish(asset("alpha-1", "ALPHA-1")),
        )
        .await
        .unwrap();
        let mut all = true;
        for n in [&ops, &a1, &a2, &a3] {
            for id in ["hotel-8", "golf-7", "alpha-1"] {
                all &= get(n, id).await.is_some();
            }
        }
        all
    };
    assert!(eventually(15, everywhere).await);
    ops.apply(
        Operator,
        "ops-1/browser",
        publish(team("hawk", "HAWK", &["golf-7", "alpha-1", "hotel-8"])),
    )
    .await
    .unwrap();
    ops.apply(
        Operator,
        "ops-1/browser",
        publish(team("slow", "SLOW", &["hotel-8", "india-9"])),
    )
    .await
    .unwrap();
    let agents_heard = async || {
        let st = ops.peer_agents.lock().expect("peer agents");
        st.contains_key("asset-2") && st.contains_key("asset-3")
    };
    assert!(eventually(10, agents_heard).await);
    // Kept heard, so no link times out while the test runs.
    let beat = {
        let (a1, a2, a3) = (a1.clone(), a2.clone(), a3.clone());
        tokio::spawn(async move {
            loop {
                let _ = a1
                    .apply(
                        Workload,
                        "asset-1/sim",
                        publish(asset("hotel-8", "HOTEL-8")),
                    )
                    .await;
                let _ = a2
                    .apply(Workload, "asset-2/sim", publish(asset("golf-7", "GOLF-7")))
                    .await;
                let _ = a3
                    .apply(
                        Workload,
                        "asset-3/sim",
                        publish(asset("alpha-1", "ALPHA-1")),
                    )
                    .await;
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
        })
    };

    // A team with no agent anywhere: refused, saying what to do instead.
    let mut job = job_for("slow", 0);
    assert_eq!(
        ops.order(Operator, "ops-1/browser", job.clone())
            .await
            .unwrap_err(),
        "No one in SLOW has an agent that may take it: give the team an order"
    );
    // HAWK's job goes to ALPHA-1, first of the members with an agent; GOLF-7 is next.
    job.assignee_id = "hawk".into();
    let (lead, _) = ops.order(Operator, "ops-1/browser", job).await.unwrap();
    assert!(eventually(10, async || task(&ops, &lead).await.is_some()).await);
    let share = task(&ops, &lead).await.unwrap();
    assert_eq!(share.assignee_id, "alpha-1");
    assert_eq!(share.team_id, "hawk");
    let j = c2_node::jobs::of(&share).unwrap().clone();
    assert_eq!(j.succession, ["alpha-1", "golf-7"]);
    assert_eq!(j.asset_ids, ["alpha-1", "golf-7", "hotel-8"]);
    let group = share.parent_task_id.clone();
    assert!(
        eventually(10, async || task(&a3, &lead).await.is_some()
            && task(&a1, &lead).await.is_some())
        .await
    );

    // The lead orders a member on another node, which takes it as the job's; not the team as one, and no other agent.
    let order = |to: &str, parent: &str| {
        Body::CreateTask(CreateTask {
            assignee_id: to.into(),
            spec: Some(TaskSpec {
                spec: Some(task_spec::Spec::Hold(Hold {})),
            }),
            parent_task_id: parent.into(),
            ..Default::default()
        })
    };
    let given = a3
        .agent_change("asset-3/agent", "ops-1/browser", order("hotel-8", &lead))
        .await
        .unwrap()
        .0;
    assert!(eventually(10, async || task(&a1, &given).await.is_some()).await);
    assert_eq!(
        a3.agent_change("asset-3/agent", "ops-1/browser", order("hawk", &lead))
            .await
            .unwrap_err(),
        "Order the team's members one by one"
    );
    assert!(
        a2.agent_change("asset-2/agent", "ops-1/browser", order("hotel-8", &lead))
            .await
            .unwrap_err()
            .starts_with("This agent orders only its own")
    );

    // ALPHA-1's node cut off: after the wait, GOLF-7's node takes the lead, saying so.
    let cut = LinkImpairment {
        cut: true,
        ..Default::default()
    };
    ops.apply(Operator, "ops-1/browser", set_node_link("asset-3", cut))
        .await
        .unwrap();
    let stint = async |n: &Node, asset: &str| {
        let st = n.state.lock().await;
        st.tasks.all().into_iter().find(|t| {
            t.parent_task_id == group
                && t.assignee_id == asset
                && !c2_node::tasks::is_terminal(t.status())
        })
    };
    assert!(
        eventually(60, async || stint(&a2, "golf-7").await.is_some()).await,
        "GOLF-7 took over"
    );
    let took = stint(&a2, "golf-7").await.unwrap();
    assert!(
        took.note.starts_with("GOLF-7 leads: ALPHA-1 unheard since"),
        "{}",
        took.note
    );
    // Its orders to members are the job's now.
    let second = a2
        .agent_change(
            "asset-2/agent",
            "ops-1/browser",
            order("hotel-8", &took.task_id),
        )
        .await
        .unwrap()
        .0;
    assert!(eventually(10, async || task(&a1, &second).await.is_some()).await);

    // Healed: ALPHA-1 is earlier in the succession and leads again; GOLF-7 stands down.
    ops.apply(
        Operator,
        "ops-1/browser",
        set_node_link("asset-3", LinkImpairment::default()),
    )
    .await
    .unwrap();
    let stood = async || {
        task(&a2, &took.task_id).await.is_some_and(|t| {
            t.status() == TaskStatus::DoneOk && t.note == "Stood down: ALPHA-1 leads"
        })
    };
    assert!(eventually(30, stood).await, "GOLF-7 stood down");
    assert!(stint(&a3, "alpha-1").await.is_some(), "ALPHA-1 still leads");

    // Stopped by the operator: the lead's order to a member on another node stops there too.
    let third = a3
        .agent_change("asset-3/agent", "ops-1/browser", order("hotel-8", &lead))
        .await
        .unwrap()
        .0;
    assert!(eventually(10, async || task(&a1, &third).await.is_some()).await);
    ops.apply(
        Operator,
        "ops-1/browser",
        Body::CancelTask(CancelTask {
            task_id: lead.clone(),
        }),
    )
    .await
    .unwrap();
    let stopped = async || {
        task(&a1, &third)
            .await
            .is_some_and(|t| t.cancel_requested || c2_node::tasks::is_terminal(t.status()))
    };
    assert!(eventually(15, stopped).await, "the member's order stopped");
    // A new job, for the warning below.
    let mut again = job_for("hawk", 0);
    again.assignee_id = "hawk".into();
    let (lead, _) = ops.order(Operator, "ops-1/browser", again).await.unwrap();
    assert!(eventually(10, async || task(&ops, &lead).await.is_some()).await);
    let group = task(&ops, &lead).await.unwrap().parent_task_id;

    // Both agents gone: no one can lead, and ops-1, where the job was given, warns.
    a3.unseat_agent("asset-3/agent");
    a2.unseat_agent("asset-2/agent");
    let warned = async || {
        let st = ops.state.lock().await;
        st.alerts
            .get(&format!("nolead-{group}"))
            .is_some_and(|a| a.cleared_time.is_none() && a.detail == "HAWK's job has no lead")
    };
    assert!(eventually(60, warned).await, "no lead warned");
    beat.abort();
}
