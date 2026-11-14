//! A rogue on the mesh: something that can reach a node's Zenoh port but holds no certificate,
//! trying to speak for a real node. Every message it sends should be rejected, and the link
//! popover's count of rejected messages should go up by as many. Last, it gives asset-1 an order
//! in ops-1's name and prints the refusal.
//!
//! The demo's links run mutual TLS, so there it can't even open a session. To watch the signature
//! checks, give a node a plain listener too (`--listen tcp/127.0.0.1:7450`) and point it there:
//!
//! `cargo run --example rogue -- --connect tcp/127.0.0.1:7450 --as asset-1`

use std::time::Duration;

use c2_node::node::Node;
use c2_node::pb::{
    Aliases, ClientMessage, CreateTask, Entity, Hlc, Hold, Ontology, PeerCommand, PeerEntity,
    PeerMessage, Provenance, Sealed, ServerMessage, TaskSpec, Template, client_message,
    peer_message, server_message, task_spec,
};
use clap::Parser;
use ed25519_dalek::{Signer, SigningKey};
use prost::Message as _;

#[derive(Parser)]
struct Args {
    /// The node's Zenoh endpoint to connect to.
    #[arg(long, default_value = "tcp/127.0.0.1:7450")]
    connect: String,
    /// The node to pretend to be.
    #[arg(long = "as", default_value = "asset-1")]
    origin: String,
    #[arg(long, default_value = "demo")]
    group: String,
}

/// A new asset from `origin`, signed by a key that isn't its.
fn forged(origin: &str, n: u64) -> Vec<u8> {
    let stamp = Hlc {
        physical_ms: Node::now_ms() as u64,
        logical: 0,
        node_id: origin.into(),
    };
    let entity = Entity {
        entity_id: format!("rogue-{n}"),
        is_live: true,
        ontology: Some(Ontology {
            template: Template::Asset as i32,
            ..Default::default()
        }),
        aliases: Some(Aliases {
            name: format!("ROGUE-{n}"),
            ..Default::default()
        }),
        provenance: Some(Provenance {
            source_node_id: origin.into(),
            integration_name: "sim".into(),
            source_update_time: Some(stamp.clone()),
            ..Default::default()
        }),
        ..Default::default()
    };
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
    let signature = SigningKey::from_bytes(&[3; 32])
        .sign(&message)
        .to_bytes()
        .to_vec();
    Sealed {
        message,
        signature,
        certificate: None,
    }
    .encode_to_vec()
}

#[tokio::main]
async fn main() -> zenoh::Result<()> {
    let args = Args::parse();
    let mut z = zenoh::Config::default();
    z.insert_json5("connect/endpoints", &format!("[\"{}\"]", args.connect))?;
    z.insert_json5("mode", "\"client\"")?;
    z.insert_json5("scouting/multicast/enabled", "false")?;
    let session = zenoh::open(z).await?;
    // Let the node's subscriptions reach this session, or the first puts go nowhere.
    tokio::time::sleep(Duration::from_secs(2)).await;

    let key = |id: &str| format!("c2/{}/eph/{id}", args.group);
    for n in 1..=3 {
        session
            .put(key(&format!("rogue-{n}")), forged(&args.origin, n))
            .await?;
    }
    println!(
        "sent 3 messages signed with the wrong key, as {}",
        args.origin
    );
    session.put(key("rogue-big"), vec![0u8; 2 << 20]).await?;
    println!("sent 1 oversized message");

    let order = PeerCommand {
        owner: "ops-1/browser".into(),
        request: Some(ClientMessage {
            request_id: String::new(),
            body: Some(client_message::Body::CreateTask(CreateTask {
                task_id: String::new(),
                deliver_before: None,
                parent_task_id: String::new(),
                team_id: String::new(),
                start_time: None,
                complete_before: None,
                leave_out: Vec::new(),
                plan: None,
                route: None,
                confirm_not_ready: false,
                assignee_id: "any".into(),
                spec: Some(TaskSpec {
                    spec: Some(task_spec::Spec::Hold(Hold {})),
                }),
            })),
            on_behalf_of: String::new(),
        }),
        deliver_before_ms: Node::now_ms() + 10_000,
        nonce: 1,
    };
    let message = order.encode_to_vec();
    let signature = SigningKey::from_bytes(&[3; 32])
        .sign(&message)
        .to_bytes()
        .to_vec();
    let sealed = Sealed {
        message,
        signature,
        certificate: None,
    };
    let replies = session
        .get(format!("c2/{}/cmd/asset-1", args.group))
        .payload(sealed.encode_to_vec())
        .timeout(Duration::from_secs(5))
        .await?;
    let answer = match replies.recv_async().await.map(|r| r.into_result()) {
        Ok(Ok(sample)) => match ServerMessage::decode(&sample.payload().to_bytes()[..]) {
            Ok(ServerMessage {
                body: Some(server_message::Body::Rejected(r)),
            }) => format!("refused: {}", r.reason),
            other => format!("unexpected answer: {other:?}"),
        },
        _ => "no answer".into(),
    };
    println!("ordered asset-1 about as ops-1: {answer}");
    tokio::time::sleep(Duration::from_millis(500)).await;
    session.close().await?;
    Ok(())
}
