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
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Mutex, Notify};

use crate::impair::{Outbox, Tier};
use crate::node::Node;
use crate::pb::client_message::Body as Request;
use crate::pb::{
    Accepted, ClientMessage, ClientRole, NodePresence, PeerCommand, PeerMessage, Rejected,
    ServerMessage, peer_message::Body as PeerBody, server_message,
};

/// How often a node announces itself.
pub const PRESENCE_EVERY: Duration = Duration::from_secs(2);
/// How long a command waits for the owning node's answer.
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);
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
    /// What waits to be sent, and the link's impairment.
    outbox: Outbox,
    /// Wakes the sender when something is queued.
    wake: Notify,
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
        let commands = session
            .declare_queryable(format!("c2/{}/cmd/{}", config.group, node.node_id))
            .await?;
        let mesh = Arc::new(Mesh {
            node,
            session,
            config,
            peers: Mutex::new(HashMap::new()),
            closed: AtomicBool::new(false),
            outbox: Outbox::new(),
            wake: Notify::new(),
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
        let _ = mesh.node.mesh.set(mesh.clone());
        let m = mesh.clone();
        tokio::spawn(async move {
            while let Ok(query) = commands.recv_async().await {
                let m = m.clone();
                tokio::spawn(async move {
                    let bytes = query.payload().map(|p| p.to_bytes().to_vec());
                    let reply = m.carry_out(bytes.as_deref().unwrap_or_default()).await;
                    let key = query.key_expr().clone();
                    if let Err(e) = query.reply(key, reply.encode_to_vec()).await {
                        tracing::warn!(error = %e, "could not answer a command");
                    }
                });
            }
        });
        let m = mesh.clone();
        let mut own = m.node.replicate.subscribe();
        tokio::spawn(async move {
            loop {
                match own.recv().await {
                    Ok(body) => m.share((*body).clone()).await,
                    // Fell behind: send everything current instead.
                    Err(RecvError::Lagged(_)) => m.resync().await,
                    Err(RecvError::Closed) => break,
                }
            }
        });
        let m = mesh.clone();
        tokio::spawn(async move { m.drain().await });
        let m = mesh.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            while !m.closed.load(Ordering::Relaxed) {
                tick.tick().await;
                m.node.set_queued(m.outbox.len() as u32).await;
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

    /// Wraps `body` with this node's id and clock and queues it for `key`. The harness's link
    /// setting skips the queue and the impairment, or a cut link could never be healed.
    async fn send(&self, rest: &str, body: PeerBody) {
        if self.closed.load(Ordering::Relaxed) {
            return;
        }
        let tier = match &body {
            PeerBody::Impairment(_) => None,
            PeerBody::Presence(_) | PeerBody::Task(_) => Some(Tier::Command),
            PeerBody::Alert(_) => Some(Tier::Alert),
            PeerBody::Entity(e) if !e.entity.as_ref().is_some_and(|e| e.no_expiry) => {
                Some(Tier::Ephemeral)
            }
            _ => Some(Tier::Durable),
        };
        let time = self.node.state.lock().await.clock.now();
        let msg = PeerMessage {
            origin_node: self.node.node_id.clone(),
            time: Some(time),
            body: Some(body),
        };
        let (key, bytes) = (self.key(rest), msg.encode_to_vec());
        match tier {
            Some(tier) => {
                self.outbox.push(tier, key, bytes);
                self.wake.notify_one();
            }
            None => self.put(key, bytes).await,
        }
    }

    async fn put(&self, key: String, bytes: Vec<u8>) {
        if let Err(e) = self.session.put(key, bytes).await {
            tracing::warn!(error = %e, "could not send to the mesh");
        }
    }

    /// Sends what is queued, highest priority first, through the link's impairment.
    async fn drain(self: Arc<Self>) {
        while !self.closed.load(Ordering::Relaxed) {
            let Some((position, (key, bytes))) = self.outbox.pop() else {
                self.wake.notified().await;
                continue;
            };
            let link = self.outbox.impairment();
            let airtime = self.outbox.airtime(bytes.len());
            if link.cut || (position && self.outbox.lost()) {
                // Lost in the air: it still took its airtime. Whatever else a cut drops is
                // sent again when it heals.
            } else if link.latency_ms > 0 {
                let m = self.clone();
                let delay = Duration::from_millis(u64::from(link.latency_ms));
                tokio::spawn(async move {
                    tokio::time::sleep(delay).await;
                    m.put(key, bytes).await;
                });
            } else {
                self.put(key, bytes).await;
            }
            if !airtime.is_zero() {
                tokio::time::sleep(airtime).await;
            }
        }
    }

    /// Sends a request to the node that owns what it acts on, and waits for its answer.
    pub async fn command(&self, home: &str, owner: &str, body: Request) -> Result<String, String> {
        let unreachable = || format!("{home} is unreachable");
        let known_down = {
            let peers = self.peers.lock().await;
            peers.get(home).is_none_or(|p| !p.up)
        };
        let link = self.outbox.impairment();
        if known_down || link.cut || self.closed.load(Ordering::Relaxed) {
            return Err(unreachable());
        }
        // There and back. Commands are never dropped, only delayed.
        tokio::time::sleep(Duration::from_millis(2 * u64::from(link.latency_ms))).await;
        let cmd = PeerCommand {
            owner: owner.to_string(),
            request: Some(ClientMessage {
                request_id: String::new(),
                body: Some(body),
            }),
        };
        let replies = self
            .session
            .get(self.key(&format!("cmd/{home}")))
            .payload(cmd.encode_to_vec())
            .timeout(COMMAND_TIMEOUT)
            .await
            .map_err(|_| unreachable())?;
        let Ok(reply) = replies.recv_async().await else {
            return Err(unreachable());
        };
        let sample = reply.result().map_err(|_| unreachable())?;
        let answer = ServerMessage::decode(&sample.payload().to_bytes()[..])
            .map_err(|_| "garbled answer".to_string())?;
        match answer.body {
            Some(server_message::Body::Accepted(a)) => Ok(a.id),
            Some(server_message::Body::Rejected(r)) => Err(r.reason),
            _ => Err("garbled answer".into()),
        }
    }

    /// Carries out a command a peer routed here, as its operator's request.
    async fn carry_out(&self, bytes: &[u8]) -> ServerMessage {
        let result = match PeerCommand::decode(bytes) {
            Ok(PeerCommand {
                owner,
                request:
                    Some(ClientMessage {
                        body: Some(body), ..
                    }),
            }) => {
                tracing::info!(by = %owner, "command from a peer");
                self.node
                    .apply_here(ClientRole::Operator, &owner, body)
                    .await
            }
            _ => Err("garbled command".to_string()),
        };
        let body = match result {
            Ok(id) => server_message::Body::Accepted(Accepted {
                request_id: String::new(),
                id,
            }),
            Err(reason) => server_message::Body::Rejected(Rejected {
                request_id: String::new(),
                reason,
            }),
        };
        ServerMessage { body: Some(body) }
    }

    /// Sends one of this node's own records on the key for its kind.
    async fn share(&self, body: PeerBody) {
        let rest = match &body {
            PeerBody::Entity(e) => {
                let id = e.entity.as_ref().map(|e| e.entity_id.as_str());
                format!("eph/{}", id.unwrap_or_default())
            }
            PeerBody::Delete(d) => format!("eph/{}", d.entity_id),
            PeerBody::Correction(c) => format!("dur/correction/{}", c.entity_id),
            PeerBody::Task(t) => format!("dur/task/{}", t.task_id),
            PeerBody::Alert(a) => format!("dur/alert/{}", a.alert_id),
            PeerBody::Impairment(link) => {
                self.set_link(*link).await;
                "link".to_string()
            }
            PeerBody::Presence(_) => return,
        };
        self.send(&rest, body).await;
    }

    /// Applies the harness's link setting. A cut that heals sends everything again: it may have
    /// been too short for the peers to see each other go down.
    async fn set_link(&self, link: crate::pb::LinkImpairment) {
        let healed = self.outbox.impairment().cut && !link.cut;
        self.outbox.set_impairment(link);
        if healed {
            // Boxed: resending passes through `share`, which sets the link.
            Box::pin(self.resync()).await;
        }
    }

    /// Sends everything this node owns, for a peer that has just come up.
    async fn resync(&self) {
        let all = self.node.owned().await;
        tracing::info!(records = all.len(), "sending what this node owns");
        for body in all {
            self.share(body).await;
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
        if let Some(PeerBody::Impairment(link)) = &msg.body {
            self.set_link(*link).await;
        } else if self.outbox.impairment().cut {
            return;
        }
        if let Some(t) = &msg.time {
            self.node.state.lock().await.clock.observe(t);
        }
        match msg.body {
            Some(PeerBody::Presence(p)) => self.heard(&origin, &p.role).await,
            Some(body) => self.node.apply_peer(&origin, body).await,
            None => {}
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
            drop(peers);
            self.node.peer_changed(origin, role, true).await;
            self.resync().await;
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
