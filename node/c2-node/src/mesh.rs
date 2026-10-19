//! The mesh: this node's Zenoh session and its peers (ARCHITECTURE.md §5).
//!
//! Every node is a Zenoh peer. It announces itself on `c2/<group>/node/<id>` every two seconds and
//! keeps a table of the peers it hears; one silent for six seconds is down. Everything a node sends
//! is a `PeerMessage` stamped with its id and clock.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use prost::Message as _;
use tokio::sync::Mutex;

use crate::node::Node;
use crate::pb::{NodePresence, PeerMessage, peer_message::Body as PeerBody};

/// How often a node announces itself.
pub const PRESENCE_EVERY: Duration = Duration::from_secs(2);
/// How long a peer may be silent before it is down.
pub const PEER_TIMEOUT: Duration = Duration::from_secs(6);

#[derive(Debug, Clone)]
pub struct MeshConfig {
    /// One mesh may carry several groups; a node only hears its own.
    pub group: String,
    /// "asset" or "operator". Only a label for now.
    pub role: String,
    /// Zenoh endpoints to listen on, such as `tcp/127.0.0.1:7447`.
    pub listen: Vec<String>,
    /// Peers to connect to. Scouting is off: links are configured, as on a tactical radio.
    pub connect: Vec<String>,
}

struct Peer {
    role: String,
    last_heard: Instant,
    up: bool,
}

pub struct Mesh {
    node: Arc<Node>,
    session: zenoh::Session,
    config: MeshConfig,
    peers: Mutex<HashMap<String, Peer>>,
    closed: AtomicBool,
}

fn json_list(items: &[String]) -> String {
    let quoted: Vec<String> = items.iter().map(|e| format!("\"{e}\"")).collect();
    format!("[{}]", quoted.join(","))
}

impl Mesh {
    /// Opens the session, declares the subscriber and starts announcing.
    pub async fn start(node: Arc<Node>, config: MeshConfig) -> zenoh::Result<Arc<Mesh>> {
        let mut z = zenoh::Config::default();
        z.insert_json5("mode", "\"peer\"")?;
        z.insert_json5("listen/endpoints", &json_list(&config.listen))?;
        z.insert_json5("connect/endpoints", &json_list(&config.connect))?;
        z.insert_json5("scouting/multicast/enabled", "false")?;
        let session = zenoh::open(z).await?;
        let sub = session
            .declare_subscriber(format!("c2/{}/**", config.group))
            .await?;
        let mesh = Arc::new(Mesh {
            node,
            session,
            config,
            peers: Mutex::new(HashMap::new()),
            closed: AtomicBool::new(false),
        });

        let m = mesh.clone();
        tokio::spawn(async move {
            while let Ok(sample) = sub.recv_async().await {
                let bytes = sample.payload().to_bytes();
                match PeerMessage::decode(&bytes[..]) {
                    Ok(msg) => m.receive(msg).await,
                    Err(e) => tracing::warn!(error = %e, "undecodable peer message"),
                }
            }
        });
        let m = mesh.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(PRESENCE_EVERY);
            while !m.closed.load(Ordering::Relaxed) {
                tick.tick().await;
                m.announce().await;
                m.check_peers().await;
            }
        });
        tracing::info!(group = %mesh.config.group, role = %mesh.config.role, "mesh up");
        Ok(mesh)
    }

    /// Leaves the mesh: peers see this node go down.
    pub async fn close(&self) {
        self.closed.store(true, Ordering::Relaxed);
        if let Err(e) = self.session.close().await {
            tracing::warn!(error = %e, "could not close the mesh session");
        }
    }

    fn key(&self, rest: &str) -> String {
        format!("c2/{}/{rest}", self.config.group)
    }

    /// Wraps `body` with this node's id and clock and puts it on `key`.
    async fn send(&self, rest: &str, body: PeerBody) {
        if self.closed.load(Ordering::Relaxed) {
            return;
        }
        let time = self.node.state.lock().await.clock.now();
        let msg = PeerMessage {
            origin_node: self.node.node_id.clone(),
            time: Some(time),
            body: Some(body),
        };
        if let Err(e) = self.session.put(self.key(rest), msg.encode_to_vec()).await {
            tracing::warn!(error = %e, "could not send to the mesh");
        }
    }

    async fn announce(&self) {
        let entity_count = self.node.state.lock().await.store.len() as u32;
        let presence = NodePresence {
            role: self.config.role.clone(),
            entity_count,
        };
        let rest = format!("node/{}", self.node.node_id);
        self.send(&rest, PeerBody::Presence(presence)).await;
    }

    async fn receive(&self, msg: PeerMessage) {
        let origin = msg.origin_node;
        if origin == self.node.node_id {
            return;
        }
        if let Some(t) = &msg.time {
            self.node.state.lock().await.clock.observe(t);
        }
        if let Some(PeerBody::Presence(p)) = msg.body {
            self.heard(&origin, &p.role).await;
        }
    }

    /// Notes a peer as heard now; one that was unknown or down comes up.
    async fn heard(&self, origin: &str, role: &str) {
        let mut peers = self.peers.lock().await;
        let peer = peers.entry(origin.to_string()).or_insert_with(|| Peer {
            role: role.to_string(),
            last_heard: Instant::now(),
            up: false,
        });
        peer.last_heard = Instant::now();
        peer.role = role.to_string();
        if !peer.up {
            peer.up = true;
            tracing::info!(peer = %origin, role, "peer up");
            self.node.peer_changed(origin, role, true).await;
        }
    }

    async fn check_peers(&self) {
        let mut peers = self.peers.lock().await;
        for (id, peer) in peers.iter_mut() {
            if peer.up && peer.last_heard.elapsed() > PEER_TIMEOUT {
                peer.up = false;
                tracing::warn!(peer = %id, "peer down");
                self.node.peer_changed(id, &peer.role, false).await;
            }
        }
    }
}
