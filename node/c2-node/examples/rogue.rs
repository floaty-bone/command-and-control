//! A rogue on the mesh: something that can reach a node's Zenoh port but holds no certificate,
//! trying to speak for a real node. Every message it sends should be rejected, and the link
//! popover's count of rejected messages should go up by as many.
//!
//! `cargo run --example rogue -- --connect tcp/127.0.0.1:7448 --as asset-1`

use std::time::Duration;

use c2_node::node::Node;
use c2_node::pb::{
    Aliases, Entity, Hlc, Ontology, PeerEntity, PeerMessage, Provenance, Sealed, Template,
    peer_message,
};
use clap::Parser;
use ed25519_dalek::{Signer, SigningKey};
use prost::Message as _;

#[derive(Parser)]
struct Args {
    /// The node's Zenoh endpoint to connect to.
    #[arg(long, default_value = "tcp/127.0.0.1:7448")]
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
    tokio::time::sleep(Duration::from_secs(2)).await;
    let routers: Vec<String> = session
        .info()
        .routers_zid()
        .await
        .map(|z| z.to_string())
        .collect();
    let peers: Vec<String> = session
        .info()
        .peers_zid()
        .await
        .map(|z| z.to_string())
        .collect();
    println!("connected to routers {routers:?}, peers {peers:?}");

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
    tokio::time::sleep(Duration::from_millis(500)).await;
    session.close().await?;
    Ok(())
}
