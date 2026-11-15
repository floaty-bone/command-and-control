//! The mesh: this node's Zenoh session and its peers (ARCHITECTURE.md §5).
//!
//! Every node is a Zenoh peer. It announces itself on `c2/<group>/node/<id>` every two seconds and
//! keeps a table of the peers it hears; one silent for six seconds is down. Everything a node sends
//! is a `PeerMessage` stamped with its id and clock.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use base64::prelude::{BASE64_STANDARD, Engine as _};
use ed25519_dalek::{Signature, Signer, VerifyingKey};
use prost::Message as _;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Mutex, Notify};

use crate::impair::{Outbox, Popped, Tier};
use crate::pb::ObjectManifest;
use crate::node::{Event, NO_HISTORY, Node, PeerInfo};
use crate::pb::client_message::Body as Request;
use crate::pb::{
    Accepted, AgentRelay, ClientMessage, ClientRole, Digest, DigestEntry, HistoryReply, LinkClass,
    NodePresence, PeerCommand, PeerMessage, PutObject, QueryHistory, RecordKind, Rejected, Sealed,
    ServerMessage, SignedCertificate, SignedRevocations, Want, agent_relay,
    peer_message::Body as PeerBody, server_message,
};
use crate::pki::{self, Identity};

/// The most airtime spent at once on what is below commands, so a command waits at most this long behind it.
const SLICE: Duration = Duration::from_millis(100);

/// How often a node announces itself.
pub const PRESENCE_EVERY: Duration = Duration::from_secs(2);
/// How long a command waits for the owning node's answer.
pub const COMMAND_TIMEOUT: Duration = Duration::from_secs(5);
/// How long a new order is waited for: its asset's node plans its route before answering (ROUTE_PLANNING_PLAN step
/// 4.2), within the plan's budget (120 s by default) and its options after, each with that budget too.
pub const ORDER_TIMEOUT: Duration = Duration::from_secs(300);
/// How often each node offers its peers a digest of what it holds.
pub const SYNC_EVERY: Duration = Duration::from_secs(30);
/// How long a record asked for may take to arrive before it stops counting as syncing.
const WANT_TIMEOUT: Duration = Duration::from_secs(15);
/// How long a peer may be silent before it is down.
pub const PEER_TIMEOUT: Duration = Duration::from_secs(6);
/// The largest peer message a node will look at. Anything bigger is dropped unread (§10).
pub const MAX_MESSAGE: usize = 1 << 20;
/// How long a command may take to arrive before it is refused. Covers the wait for an answer.
pub const DELIVER_WITHIN: Duration = Duration::from_secs(10);
/// How far apart two nodes' clocks may be for a command's deadline to still be read fairly.
const CLOCK_SKEW_MS: i64 = 30_000;
/// The most of an agent's words kept for one operator node out of reach; past it the rest are on the job's log.
const KEPT_FOR_A_NODE: usize = 500;

#[derive(Clone)]
pub struct MeshConfig {
    /// One mesh may carry several groups; a node only hears its own.
    pub group: String,
    /// This node's key and certificate, and the CA whose certificates it accepts. Its role comes
    /// from the certificate.
    pub identity: Identity,
    /// Zenoh endpoints to listen on, such as `tcp/127.0.0.1:7447`.
    pub listen: Vec<String>,
    /// Peers to connect to. Scouting is off: links are configured, as on a tactical radio.
    pub connect: Vec<String>,
}

struct Peer {
    role: String,
    last_heard: Instant,
    up: bool,
    /// Its Zenoh id and the nodes it links to directly, from its presence.
    zid: String,
    links: Vec<String>,
    via: String,
    /// How far apart it is spacing positions out.
    interval_ms: u32,
    /// The CA has revoked it.
    revoked: bool,
    /// Events from outside it has dropped, if it is a gateway.
    bridge_rejected: u32,
    /// The kind of link it is on now, as its presence says (MESH_DATA_PLAN.md step 3).
    link_class: i32,
    /// The key its certificate vouches for; every message from it must be signed by this.
    key: VerifyingKey,
    /// The rights its certificate carries (`data`, `data/<source>`).
    rights: Vec<String>,
}

impl Peer {
    fn info(&self) -> PeerInfo {
        PeerInfo {
            role: self.role.clone(),
            up: self.up,
            via: self.via.clone(),
            revoked: self.revoked,
            bridge_rejected: self.bridge_rejected,
            link_class: self.link_class,
        }
    }
}

/// An object served in pieces: its bytes and the manifest it is split by.
struct Served {
    data: Vec<u8>,
    manifest: ObjectManifest,
}

/// How many objects a node keeps ready to serve pieces of.
const SERVING: usize = 4;

/// How a load of pieces ended.
enum Loaded {
    Whole(Vec<u8>),
    /// Every piece in, and the whole not its id: the manifest lied.
    Wrong,
    /// Cut off, out of time, or no holder answering: what came is kept.
    Stopped,
}

/// Who asked a query, as it says (`?from=`): for the harness's cuts only, as it isn't signed.
fn reply_from(query: &zenoh::query::Query) -> String {
    query.parameters().get("from").unwrap_or_default().to_string()
}

/// Whether the asker of a query says it is on a link that carries bulk (`?class=`, MESH_DATA_PLAN.md step 3). An asker
/// that says nothing predates link classes, and is taken at its word as a cable. Unsigned: a liar only spends its own
/// airtime.
fn asker_carries_bulk(query: &zenoh::query::Query) -> bool {
    match query.parameters().get("class") {
        None => true,
        Some(c) => crate::links::parse(&format!("x#{c}")).is_ok_and(|(_, c)| crate::links::carries_bulk(c)),
    }
}

pub struct Mesh {
    node: Arc<Node>,
    session: zenoh::Session,
    config: MeshConfig,
    peers: Mutex<HashMap<String, Peer>>,
    closed: AtomicBool,
    /// What waits to be sent, and the link's impairment.
    outbox: Outbox,
    /// Objects lately served in pieces, with their manifests, newest first (MESH_DATA_PLAN.md step 2).
    serving: std::sync::Mutex<VecDeque<(String, Arc<Served>)>>,
    /// Each holder's rate, measured from the pieces it sent, bytes a second (MESH_DATA_PLAN.md step 4).
    holder_rates: std::sync::Mutex<HashMap<String, f64>>,
    /// Each configured endpoint with its class, as `--connect` and `--listen` say it (MESH_DATA_PLAN.md step 3).
    connect_classes: Vec<(String, LinkClass)>,
    listen_classes: Vec<(String, LinkClass)>,
    /// The class of this node's best live connection, as the last announcement read Zenoh's links.
    live_class: std::sync::atomic::AtomicI32,
    /// Wakes the sender when something is queued.
    wake: Notify,
    /// The Zenoh ids this node has a direct session with, as of the last announcement.
    direct: Mutex<HashSet<String>>,
    /// Nodes the harness has cut off on their own: nothing from them is taken.
    cut_nodes: Mutex<HashSet<String>>,
    /// Records asked of peers and not yet arrived, by kind and id, with when they were asked.
    wanted: Mutex<HashMap<(i32, String), Instant>>,
    /// Records sent because a peer asked for them: what anti-entropy actually cost.
    pub sent_on_request: AtomicU64,
    /// Nodes whose certificate didn't check out, so each is logged once.
    refused: Mutex<HashSet<String>>,
    /// Messages dropped because they were malformed, oversized, not signed by their origin, or
    /// from a node whose role doesn't allow them.
    pub rejected: AtomicU64,
    /// Commands carried out, by nonce, kept until their deadline has passed for every clock.
    seen: Mutex<HashMap<u64, i64>>,
    /// Nodes the CA has revoked, from the newest list taken up: nothing from them is taken.
    revoked: Mutex<HashSet<String>>,
}

/// A queue where a newer item replaces the one waiting under the same key, which keeps its place in line. What
/// waits is bounded by the number of keys, not by how far behind the reader is.
struct Latest<T = zenoh::sample::Sample> {
    waiting: std::sync::Mutex<(HashMap<String, T>, VecDeque<String>)>,
    wake: Notify,
}

impl<T> Default for Latest<T> {
    fn default() -> Self {
        Latest {
            waiting: std::sync::Mutex::new((HashMap::new(), VecDeque::new())),
            wake: Notify::new(),
        }
    }
}

impl<T> Latest<T> {
    fn push(&self, key: String, item: T) {
        let mut w = self.waiting.lock().unwrap();
        let (items, order) = &mut *w;
        if items.insert(key.clone(), item).is_none() {
            order.push_back(key);
        }
        drop(w);
        self.wake.notify_one();
    }

    fn try_pop(&self) -> Option<T> {
        let mut w = self.waiting.lock().unwrap();
        let (items, order) = &mut *w;
        let key = order.pop_front()?;
        items.remove(&key)
    }

    async fn pop(&self) -> T {
        loop {
            if let Some(item) = self.try_pop() {
                return item;
            }
            self.wake.notified().await;
        }
    }
}

fn json_list(items: &[String]) -> String {
    let quoted: Vec<String> = items.iter().map(|e| format!("\"{e}\"")).collect();
    format!("[{}]", quoted.join(","))
}

impl Mesh {
    /// Opens the session, declares the subscriber and starts announcing.
    pub async fn start(node: Arc<Node>, config: MeshConfig) -> zenoh::Result<Arc<Mesh>> {
        let mut z = zenoh::Config::default();
        // Every node is a Zenoh router: routers run link-state routing among themselves, so data
        // and commands find a path over several hops, and any node relays for the rest.
        z.insert_json5("mode", "\"router\"")?;
        // Each endpoint's class taken off before Zenoh sees it (MESH_DATA_PLAN.md step 3).
        let classes = |list: &[String]| -> zenoh::Result<Vec<(String, LinkClass)>> {
            list.iter().map(|e| crate::links::parse(e).map_err(zenoh::Error::from)).collect()
        };
        let (listen_classes, connect_classes) = (classes(&config.listen)?, classes(&config.connect)?);
        let endpoints = |l: &[(String, LinkClass)]| l.iter().map(|(e, _)| e.clone()).collect::<Vec<_>>();
        z.insert_json5("listen/endpoints", &json_list(&endpoints(&listen_classes)))?;
        z.insert_json5("connect/endpoints", &json_list(&endpoints(&connect_classes)))?;
        z.insert_json5("scouting/multicast/enabled", "false")?;
        // No gossip either: a node links only to the nodes it is configured with, as over radio,
        // and reaches the rest through them.
        z.insert_json5("scouting/gossip/enabled", "false")?;
        if let Some(tls) = &config.identity.tls {
            // Mutual TLS on every tls/ link: both ends show a certificate from the group's link
            // CA, so a stranger can't open a session, and nothing crosses in the clear.
            let b64 = |pem: &str| format!("\"{}\"", BASE64_STANDARD.encode(pem));
            let set = |key: &str| format!("transport/link/tls/{key}");
            z.insert_json5(&set("root_ca_certificate_base64"), &b64(&tls.ca))?;
            z.insert_json5(&set("listen_certificate_base64"), &b64(&tls.cert))?;
            z.insert_json5(&set("listen_private_key_base64"), &b64(&tls.key))?;
            z.insert_json5(&set("connect_certificate_base64"), &b64(&tls.cert))?;
            z.insert_json5(&set("connect_private_key_base64"), &b64(&tls.key))?;
            z.insert_json5(&set("enable_mtls"), "true")?;
            // Who a node is, is settled by its Ed25519 certificate; a radio address says nothing.
            z.insert_json5(&set("verify_name_on_connect"), "false")?;
            z.insert_json5(&set("close_link_on_expiration"), "true")?;
        }
        let session = zenoh::open(z).await?;
        // Everything from peers lands in a queue that never blocks: Zenoh calls this on its own receive
        // thread, and its default channel blocks that thread once 256 messages wait, which stalls the link
        // (keep-alives included) until its lease runs out. A new node syncing the whole picture is that many.
        // Presence has a lane of its own: behind a new node's sync it would wait long enough for its peers
        // to count it down.
        // Entities (positions, tracks, points) have a lane where a newer one replaces the one still waiting: only
        // the latest of each matters, and a node that falls behind would otherwise work through minutes of stale
        // positions in order, every one arriving older than the link timeout.
        let (inbox, received) = tokio::sync::mpsc::unbounded_channel();
        let (heartbeats, heard) = tokio::sync::mpsc::unbounded_channel();
        let latest = Arc::new(Latest::default());
        let presence = format!("c2/{}/node/", config.group);
        let entities = format!("c2/{}/eph/", config.group);
        let lanes = latest.clone();
        let sub = session
            .declare_subscriber(format!("c2/{}/**", config.group))
            .callback(move |sample| {
                let key = sample.key_expr().as_str();
                if key.starts_with(&entities) {
                    lanes.push(key.to_string(), sample);
                    return;
                }
                let lane = match key.starts_with(&presence) {
                    true => &heartbeats,
                    false => &inbox,
                };
                let _ = lane.send(sample);
            })
            .await?;
        let commands = session
            .declare_queryable(format!("c2/{}/cmd/{}", config.group, node.node_id))
            .await?;
        // Objects any node may ask for by id. Not signed: an object's id is its hash, so the asker checks the bytes.
        let objects = session
            .declare_queryable(format!("c2/{}/obj/*", config.group))
            .await?;
        // The same, in pieces (MESH_DATA_PLAN.md step 2): a manifest asked of every holder, then each piece of one.
        let manifests = session
            .declare_queryable(format!("c2/{}/man/*/{}", config.group, node.node_id))
            .await?;
        let pieces = session
            .declare_queryable(format!("c2/{}/piece/{}/*/*", config.group, node.node_id))
            .await?;
        let revoked = {
            let st = node.state.lock().await;
            st.revocations
                .as_ref()
                .and_then(|s| pki::verify_revocations(&config.identity.ca, s, &config.group).ok())
                .map(|l| l.revoked.into_iter().collect())
                .unwrap_or_default()
        };
        let _ = node.role.set(config.identity.role());
        let _ = node.identity.set(config.identity.clone());
        let mesh = Arc::new(Mesh {
            node,
            session,
            config,
            peers: Mutex::new(HashMap::new()),
            closed: AtomicBool::new(false),
            outbox: Outbox::new(),
            serving: Default::default(),
            holder_rates: Default::default(),
            connect_classes,
            listen_classes,
            live_class: Default::default(),
            wake: Notify::new(),
            direct: Mutex::new(HashSet::new()),
            cut_nodes: Mutex::new(HashSet::new()),
            wanted: Mutex::new(HashMap::new()),
            sent_on_request: AtomicU64::new(0),
            refused: Mutex::new(HashSet::new()),
            rejected: AtomicU64::new(0),
            seen: Mutex::new(HashMap::new()),
            revoked: Mutex::new(revoked),
        });

        tokio::spawn(mesh.clone().read(received, Some(sub)));
        tokio::spawn(mesh.clone().read(heard, None));
        tokio::spawn(mesh.clone().read_latest(latest));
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
        tokio::spawn(async move {
            while let Ok(query) = objects.recv_async().await {
                let m = m.clone();
                tokio::spawn(async move {
                    let id = query
                        .key_expr()
                        .as_str()
                        .rsplit('/')
                        .next()
                        .unwrap_or_default();
                    // Only what this node holds: a miss here is no answer, never a fetch of its own.
                    let Some((content_type, data)) = m.node.local_object(id).await else {
                        return;
                    };
                    // A large one is bulk: sent whole only when both ends are on a cable (step 3).
                    if data.len() > crate::pieces::over() && !m.bulk_with(&query) {
                        return;
                    }
                    let reply = PutObject { data, content_type }.encode_to_vec();
                    if !m.bulk_out(&reply_from(&query), reply.len()).await {
                        return;
                    }
                    let key = query.key_expr().clone();
                    if let Err(e) = query.reply(key, reply).await {
                        tracing::warn!(error = %e, "could not answer an object query");
                    }
                });
            }
        });
        let m = mesh.clone();
        tokio::spawn(async move {
            while let Ok(query) = manifests.recv_async().await {
                let m = m.clone();
                tokio::spawn(async move {
                    let mut parts = query.key_expr().as_str().rsplit('/');
                    let (_, id) = (parts.next(), parts.next().unwrap_or_default());
                    let Some(served) = m.served(id).await else { return };
                    let reply = served.manifest.encode_to_vec();
                    if !m.bulk_out(&reply_from(&query), reply.len()).await {
                        return;
                    }
                    // On its own key, not the query's: the asker reads the holder from it, and a `*` there would
                    // send every piece to whichever holder answers (MESH_DATA_PLAN.md step 4).
                    let key = m.key(&format!("man/{id}/{}", m.node.node_id));
                    if let Err(e) = query.reply(key, reply).await {
                        tracing::warn!(error = %e, "could not answer a manifest query");
                    }
                });
            }
        });
        let m = mesh.clone();
        tokio::spawn(async move {
            while let Ok(query) = pieces.recv_async().await {
                let m = m.clone();
                tokio::spawn(async move {
                    let mut parts = query.key_expr().as_str().rsplit('/');
                    let n: Option<usize> = parts.next().and_then(|n| n.parse().ok());
                    let id = parts.next().unwrap_or_default();
                    let Some(n) = n else { return };
                    // A piece is bulk: only when both ends are on a cable (MESH_DATA_PLAN.md step 3).
                    if !m.bulk_with(&query) {
                        return;
                    }
                    let Some(served) = m.served(id).await else { return };
                    let Some(piece) = crate::pieces::piece(&served.data, &served.manifest, n) else { return };
                    let piece = piece.to_vec();
                    if !m.bulk_out(&reply_from(&query), piece.len()).await {
                        return;
                    }
                    let key = query.key_expr().clone();
                    if let Err(e) = query.reply(key, piece).await {
                        tracing::warn!(error = %e, "could not answer a piece query");
                    }
                });
            }
        });
        let m = mesh.clone();
        // What this node's agent says to an operator of another node goes to that node (NODE_AGENT_PLAN step 2).
        // Said while that node is out of reach, it is kept and sent in order when it is heard again (step 5).
        let mut said = m.node.events.subscribe();
        tokio::spawn(async move {
            let mut kept: HashMap<String, Vec<AgentRelay>> = HashMap::new();
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            loop {
                let event = tokio::select! {
                    r = said.recv() => match r {
                        Ok(event) => event,
                        Err(RecvError::Lagged(_)) => continue,
                        Err(RecvError::Closed) => break,
                    },
                    _ = tick.tick() => {
                        if kept.is_empty() {
                            continue;
                        }
                        let up: Vec<String> = {
                            let st = m.node.state.lock().await;
                            kept.keys().filter(|n| reachable(&st, n)).cloned().collect()
                        };
                        for node in up {
                            for relay in kept.remove(&node).unwrap_or_default() {
                                m.send(&format!("agent/{node}"), PeerBody::Agent(relay)).await;
                            }
                        }
                        continue;
                    }
                };
                let me = m.node.node_id.as_str();
                let (asker, body) = match &*event {
                    Event::AgentEvent(e) if e.node_id == me => {
                        (e.asker.as_str(), agent_relay::Body::Event(e.clone()))
                    }
                    Event::AgentJobs(j) if j.node_id == me => {
                        (j.asker.as_str(), agent_relay::Body::Jobs(j.clone()))
                    }
                    _ => continue,
                };
                let to = crate::node::node_of(asker);
                if to == me || !asker.contains('/') {
                    continue;
                }
                let relay = AgentRelay {
                    to_node: to.to_string(),
                    body: Some(body),
                };
                let heard = reachable(&*m.node.state.lock().await, to);
                if !heard || kept.contains_key(to) {
                    let list = kept.entry(to.to_string()).or_default();
                    if list.len() < KEPT_FOR_A_NODE {
                        list.push(relay);
                    }
                    continue;
                }
                m.send(&format!("agent/{to}"), PeerBody::Agent(relay)).await;
            }
        });
        let m = mesh.clone();
        let mut own = m.node.replicate.subscribe();
        tokio::spawn(async move {
            loop {
                match own.recv().await {
                    Ok(body) => m.share((*body).clone()).await,
                    // Fell behind: peers will ask for what they missed.
                    Err(RecvError::Lagged(_)) => m.sync_with_all().await,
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
                m.outbox.adapt();
                // Positions are only as fresh as the slowest sender makes them: show the widest
                // spacing anywhere in the mesh.
                let widest = {
                    let peers = m.peers.lock().await;
                    peers
                        .values()
                        .filter(|p| p.up)
                        .map(|p| p.interval_ms)
                        .max()
                        .unwrap_or(0)
                };
                let interval = (m.outbox.interval().as_millis() as u32).max(widest);
                m.node
                    .set_queue(
                        m.outbox.len() as u32,
                        interval,
                        m.outbox.oldest().as_millis() as u32,
                    )
                    .await;
                let waiting = {
                    let mut wanted = m.wanted.lock().await;
                    wanted.retain(|_, asked| asked.elapsed() < WANT_TIMEOUT);
                    wanted.len() as u32
                };
                m.node.set_syncing(waiting).await;
                m.node
                    .set_rejected(m.rejected.load(Ordering::Relaxed) as u32)
                    .await;
            }
        });
        let m = mesh.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(PRESENCE_EVERY);
            let mut last_sync = Instant::now();
            while !m.closed.load(Ordering::Relaxed) {
                tick.tick().await;
                m.announce().await;
                m.check_peers().await;
                if last_sync.elapsed() >= SYNC_EVERY {
                    last_sync = Instant::now();
                    m.sync_with_all().await;
                }
            }
        });
        tracing::info!(group = %mesh.config.group, role = %mesh.config.identity.role(), "mesh up");
        Ok(mesh)
    }

    /// Takes in what peers send, from one lane, in order. `sub` is held as long as the lane is read.
    async fn read(
        self: Arc<Self>,
        mut lane: tokio::sync::mpsc::UnboundedReceiver<zenoh::sample::Sample>,
        sub: Option<zenoh::pubsub::Subscriber<()>>,
    ) {
        let _sub = sub;
        while let Some(sample) = lane.recv().await {
            self.take(sample).await;
        }
    }

    /// Reads the entity lane: the newest message for each key, oldest key first.
    async fn read_latest(self: Arc<Self>, lane: Arc<Latest>) {
        while !self.closed.load(Ordering::Relaxed) {
            let sample = lane.pop().await;
            self.take(sample).await;
        }
    }

    async fn take(&self, sample: zenoh::sample::Sample) {
        if sample.payload().len() > MAX_MESSAGE {
            self.reject("oversized");
            return;
        }
        let bytes = sample.payload().to_bytes();
        if let Some((msg, role, rights)) = self.unseal(&bytes).await {
            self.receive(msg, &role, &rights, &bytes).await;
        }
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

    /// Wraps `body` with this node's id and clock and queues it for `key`.
    async fn send(&self, rest: &str, body: PeerBody) {
        if self.closed.load(Ordering::Relaxed) {
            return;
        }
        let tier = tier_of(&body);
        let time = self.node.state.lock().await.clock.now();
        let msg = PeerMessage {
            origin_node: self.node.node_id.clone(),
            time: Some(time),
            body: Some(body),
            record_owner: String::new(),
        };
        // Positions go without the certificate: they are most of the traffic, and a receiver
        // that can't check one yet just waits for the next.
        let certified = tier != Some(Tier::Ephemeral);
        self.send_sealed(rest, tier, self.seal(&msg, certified))
            .await;
    }

    /// Queues sealed bytes for `rest` in `tier`. The harness's link setting (no tier) skips the
    /// queue and the impairment, or a cut link could never be healed.
    async fn send_sealed(&self, rest: &str, tier: Option<Tier>, bytes: Vec<u8>) {
        if self.closed.load(Ordering::Relaxed) {
            return;
        }
        let key = self.key(rest);
        match tier {
            Some(tier) => {
                self.outbox.push(tier, key, bytes);
                self.wake.notify_one();
            }
            None => self.put(key, bytes).await,
        }
    }

    /// Encodes `msg` and signs it with this node's key, with its certificate if `certified`.
    fn seal(&self, msg: &PeerMessage, certified: bool) -> Vec<u8> {
        let message = msg.encode_to_vec();
        let signature = self.config.identity.key.sign(&message).to_bytes().to_vec();
        let certificate = certified.then(|| self.config.identity.certificate.clone());
        Sealed {
            message,
            signature,
            certificate,
        }
        .encode_to_vec()
    }

    /// Opens a sealed message, if the node it names as its origin signed it: checked against the
    /// key of a peer already heard, or else against the certificate the message carries. A
    /// position from a node not yet heard has none and is dropped quietly; the next replaces it.
    /// Returns the message with its origin's role and rights, as its certificate gives them.
    async fn unseal(&self, bytes: &[u8]) -> Option<(PeerMessage, String, Vec<String>)> {
        let Ok(sealed) = Sealed::decode(bytes) else {
            self.reject("malformed");
            return None;
        };
        let Ok(msg) = PeerMessage::decode(&sealed.message[..]) else {
            self.reject("malformed");
            return None;
        };
        let origin = msg.origin_node.as_str();
        if origin == self.node.node_id {
            return None;
        }
        // Not counted as rejected: a revoked node is expected to keep trying.
        if self.revoked.lock().await.contains(origin) {
            return None;
        }
        let (role, rights, key) = match &msg.body {
            // A presence may bring a renewed certificate: always check the one it carries.
            Some(PeerBody::Presence(p)) => self.certified(origin, p.certificate.as_ref()).await?,
            _ => self.identify(origin, sealed.certificate.as_ref()).await?,
        };
        if !signed_by(&key, &sealed) {
            self.reject("not signed by its origin");
            return None;
        }
        Some((msg, role, rights))
    }

    /// The role and key a presence's certificate vouches for, if it checks out. A node whose
    /// certificate doesn't is logged once rather than counted as rejected every two seconds.
    async fn certified(
        &self,
        origin: &str,
        certificate: Option<&SignedCertificate>,
    ) -> Option<(String, Vec<String>, VerifyingKey)> {
        let checked = match certificate {
            Some(c) => pki::verify(&self.config.identity.ca, c, origin, &self.config.group)
                .and_then(|cert| Ok((cert.role.clone(), cert.rights.clone(), pki::public_key(&cert)?))),
            None => Err("no certificate".to_string()),
        };
        match checked {
            Ok(certified) => {
                self.refused.lock().await.remove(origin);
                Some(certified)
            }
            Err(why) => {
                if self.refused.lock().await.insert(origin.to_string()) {
                    tracing::warn!(peer = %origin, why, "ignoring a node whose certificate doesn't check out");
                }
                None
            }
        }
    }

    /// Why a record's editions don't check out, if they don't.
    async fn bad_edition(&self, body: &PeerBody) -> Option<String> {
        let PeerBody::Entity(e) = body else { return None };
        let source = e.entity.as_ref()?.source.as_ref()?;
        let editions = &source.editions;
        if editions.is_empty() {
            // Terrain is static data every node decides with: its squares come in an edition or not at all.
            let squares = source.terrain.as_ref().is_some_and(|t| !t.tiles.is_empty());
            return squares.then(|| "terrain squares without a signed edition".to_string());
        }
        let entity_id = e.entity.as_ref()?.entity_id.clone();
        let revoked = self.revoked.lock().await.clone();
        editions.iter().find_map(|signed| {
            match crate::editions::check(signed, &self.config.identity.ca, &self.config.group, |n| revoked.contains(n)) {
                Err(why) => Some(why),
                // An edition is good only for the source it names: a terrain edition can't vouch for another.
                Ok(ed) if ed.source_id != entity_id => Some(format!("an edition of {} in {entity_id}", ed.source_id)),
                Ok(_) => None,
            }
        })
    }

    /// A source's record merged with the one held (MESH_DATA_PLAN.md step 6): its editions with those held, the newest
    /// revision per version and maker, so a second maker's record doesn't drop the first's; and, for the same run from
    /// another fetcher, refused when a tile differs, the run held first staying in use.
    async fn merge_source(&self, body: &mut PeerBody) -> Result<(), String> {
        let PeerBody::Entity(e) = body else { return Ok(()) };
        let Some(entity) = e.entity.as_mut() else { return Ok(()) };
        let id = entity.entity_id.clone();
        let Some(came) = entity.source.as_mut() else { return Ok(()) };
        let held = {
            let st = self.node.state.lock().await;
            st.store.get(&id).and_then(|e| e.source)
        };
        let Some(held) = held else { return Ok(()) };
        if let (Some(a), Some(b)) = (held.weather.as_ref(), came.weather.as_ref())
            && held.fetcher != came.fetcher
            && a.run_time.is_some()
            && a.run_time == b.run_time
            && let Some(at) = tile_differs(&a.tiles, &b.tiles)
        {
            return Err(format!("{} and {} made different data for one run ({at})", held.fetcher, came.fetcher));
        }
        // Runs only go forward: a record with an older run than the one held (a store back from a cut renewing what it
        // had, while a laptop fetched a newer) keeps the newer run, whoever now holds the lease (step 6).
        let run = |w: Option<&crate::pb::WeatherRun>| w.and_then(|w| w.run_time.as_ref()).map_or(0, crate::sources::ms);
        if run(held.weather.as_ref()) > run(came.weather.as_ref()) && came.weather.is_some() {
            came.weather = held.weather.clone();
        }
        if !held.editions.is_empty() {
            came.editions = crate::editions::merge(&held.editions, &came.editions);
        }
        Ok(())
    }

    /// Why a source record may not come from a node with these rights, if it may not: a source is published only by
    /// a node whose certificate carries `data` or `data/<that source>`.
    fn unauthorised_source(rights: &[String], body: &PeerBody) -> Option<String> {
        let PeerBody::Entity(e) = body else { return None };
        let entity = e.entity.as_ref()?;
        entity.source.as_ref()?;
        let id = entity.entity_id.strip_prefix("src-").unwrap_or(&entity.entity_id);
        (!pki::may_publish(rights, id)).then(|| format!("published by a node without the data right for {id}"))
    }

    /// Refuses a source's record, for its edition (`Edition refused`) or for who sent it (`Source refused`), and
    /// raises it once per source until a good one comes. What this node held is kept.
    async fn refuse_source(&self, rule: &str, origin: &str, body: &PeerBody, why: &str) {
        self.reject(why);
        let PeerBody::Entity(e) = body else { return };
        let Some(entity) = e.entity.as_ref() else { return };
        let name = entity.source.as_ref().map(|s| s.name.clone()).filter(|n| !n.is_empty()).unwrap_or(entity.entity_id.clone());
        tracing::warn!(peer = %origin, source = entity.entity_id, why, rule, "a source's record was refused");
        self.node
            .raise_alert(crate::pb::Alert {
                alert_id: format!("edition-{}", entity.entity_id),
                level: crate::pb::AlertLevel::Warning as i32,
                subject_id: entity.entity_id.clone(),
                subject_name: name.clone(),
                rule: rule.into(),
                detail: format!("{name} from {origin} refused: {why}. What this node held is kept."),
                raised_time: Some(crate::tasks::timestamp(Node::now_ms())),
                ..Default::default()
            })
            .await;
    }

    fn reject(&self, why: &str) {
        self.rejected.fetch_add(1, Ordering::Relaxed);
        tracing::debug!(why, "peer message rejected");
    }

    async fn put(&self, key: String, bytes: Vec<u8>) {
        if let Err(e) = self.session.put(key, bytes).await {
            tracing::warn!(error = %e, "could not send to the mesh");
        }
    }

    /// Sends what is queued, highest priority first, through the link's impairment.
    async fn drain(self: Arc<Self>) {
        // Airtime owed for what was sent below commands, spent a tenth of a second at a time: a radio sends small
        // frames, so a command waiting goes between them, never behind a whole route check (MESH_DATA_PLAN.md step 3).
        let mut owed = Duration::ZERO;
        while !self.closed.load(Ordering::Relaxed) {
            if !owed.is_zero() && !self.outbox.command_waiting() {
                let step = owed.min(SLICE);
                tokio::time::sleep(step).await;
                owed -= step;
                continue;
            }
            let Some(popped) = self.outbox.pop() else {
                if self.outbox.is_empty() {
                    self.wake.notified().await;
                } else {
                    // Only positions waiting out their interval: look again shortly.
                    tokio::select! {
                        _ = self.wake.notified() => {}
                        _ = tokio::time::sleep(Duration::from_millis(100)) => {}
                    }
                }
                continue;
            };
            let (position, command, (key, bytes)) = match popped {
                Popped::Message(position, command, m) => (position, command, m),
                // A slice of a transfer's airtime: the bytes go as a query's reply, once it is all spent.
                Popped::Bulk(n) => {
                    owed += self.outbox.data_airtime(n);
                    continue;
                }
            };
            let link = self.outbox.impairment();
            // Commands at the link's rate; the rest within the class's budget too (MESH_DATA_PLAN.md step 3).
            let airtime = if command { self.outbox.airtime(bytes.len()) } else { self.outbox.data_airtime(bytes.len()) };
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
            if command {
                tokio::time::sleep(airtime).await;
            } else {
                owed += airtime;
            }
        }
    }

    /// Sends a request to the node that owns what it acts on, and waits for its answer.
    pub async fn command(&self, home: &str, owner: &str, body: Request) -> Result<String, String> {
        match self.ask(home, owner, body).await? {
            server_message::Body::Accepted(a) => Ok(a.id),
            server_message::Body::Rejected(r) => Err(r.reason),
            _ => Err("garbled answer".into()),
        }
    }

    /// Asks `home` a question only it can answer (a bid for its asset, FLEET_PLAN step 1), as `owner`.
    pub async fn query(&self, home: &str, owner: &str, q: crate::pb::Query) -> Result<crate::pb::QueryReply, String> {
        match self.ask(home, owner, Request::Query(q)).await? {
            server_message::Body::QueryReply(r) => Ok(r),
            server_message::Body::Rejected(r) => Err(r.reason),
            _ => Err("garbled answer".into()),
        }
    }

    /// Asks a gateway this node can reach where an entity has been, as `owner`. A gateway it
    /// links to directly is asked first.
    pub async fn query_history(
        &self,
        owner: &str,
        q: QueryHistory,
    ) -> Result<HistoryReply, String> {
        let gateways: Vec<String> = {
            let peers = self.peers.lock().await;
            let mut up: Vec<(&String, &Peer)> = peers
                .iter()
                .filter(|(_, p)| p.up && p.role == "gateway")
                .collect();
            up.sort_by_key(|(id, p)| (!p.via.is_empty(), id.to_string()));
            up.into_iter().map(|(id, _)| id.clone()).collect()
        };
        let Some(gateway) = gateways.first() else {
            return Err(NO_HISTORY.into());
        };
        let why = match self.ask(gateway, owner, Request::QueryHistory(q)).await {
            Ok(server_message::Body::HistoryReply(reply)) => return Ok(reply),
            Ok(server_message::Body::Rejected(r)) => r.reason,
            Ok(_) => "garbled answer".into(),
            Err(why) => why,
        };
        // The client only hears that there is no history; the log says which gateway and why.
        tracing::warn!(%gateway, why, "history query failed");
        Err(NO_HISTORY.into())
    }

    /// Asks every node that can be reached for an object, and takes the first answer whose bytes hash to `id`.
    pub async fn fetch_object(&self, id: &str) -> Option<(String, Vec<u8>)> {
        if self.outbox.impairment().cut || self.closed.load(Ordering::Relaxed) {
            return None;
        }
        let replies = self
            .session
            .get(format!("{}?{}", self.key(&format!("obj/{id}")), self.asking()))
            .target(zenoh::query::QueryTarget::All)
            .consolidation(zenoh::query::ConsolidationMode::None)
            .timeout(COMMAND_TIMEOUT)
            .await
            .ok()?;
        while let Ok(reply) = replies.recv_async().await {
            let Ok(sample) = reply.result() else { continue };
            let Ok(o) = PutObject::decode(&sample.payload().to_bytes()[..]) else {
                continue;
            };
            if crate::objects::id_of(&o.data) == id
                && crate::objects::check(&o.data, &o.content_type).is_ok()
            {
                return Some((o.content_type, o.data));
            }
            // Not the bytes asked for: a peer that is broken, or lying.
            self.reject("object not matching its id");
        }
        None
    }

    /// The peers heard now and not revoked, each with its certificate's role (MESH_DATA_PLAN.md step 5: copies are
    /// counted only on nodes heard now).
    pub async fn up_peers(&self) -> Vec<(String, String)> {
        self.peers.lock().await.iter().filter(|(_, p)| p.up && !p.revoked).map(|(id, p)| (id.clone(), p.role.clone())).collect()
    }

    /// The node this mesh carries.
    pub fn node(&self) -> &Arc<Node> {
        &self.node
    }

    /// The kind of link this node is on now (MESH_DATA_PLAN.md step 3): the harness's, when it sets one, else that of
    /// its best live connection.
    pub fn link_class(&self) -> LinkClass {
        let set = self.outbox.impairment().link_class;
        let class = if set != 0 { set } else { self.live_class.load(Ordering::Relaxed) };
        LinkClass::try_from(class).unwrap_or(LinkClass::Unspecified)
    }

    /// Whether this node may move bulk now: only on a cable.
    pub fn carries_bulk(&self) -> bool {
        crate::links::carries_bulk(self.link_class())
    }

    /// Whether bulk may go to the asker of a query: this node and it both on a cable.
    fn bulk_with(&self, query: &zenoh::query::Query) -> bool {
        self.carries_bulk() && asker_carries_bulk(query)
    }

    /// What a query says of the asker: who it is and its class.
    fn asking(&self) -> String {
        format!("from={}&class={}", self.node.node_id, crate::links::name(self.link_class()))
    }

    /// Takes up a change of class: its budget for everything below commands, said once, and the loader woken.
    async fn class_changed(&self, was: LinkClass) {
        let now = self.link_class();
        self.outbox.set_budget(crate::links::budget(now));
        // "No class yet" reads as cable: only a real change is said.
        if crate::links::name(now) != crate::links::name(was) {
            tracing::info!(class = crate::links::name(now), was = crate::links::name(was), "link class");
            self.node.load_wake.notify_one();
            self.node.link_class_changed().await;
        }
    }

    /// Spends a reply's airtime on this node's link at bulk priority, behind everything else waiting
    /// (MESH_DATA_PLAN.md step 2), then its one-way latency. False when this node, or the asker, is cut off: then
    /// nothing is sent.
    async fn bulk_out(&self, asker: &str, bytes: usize) -> bool {
        if self.cut_from(asker).await {
            return false;
        }
        let spent = self.outbox.reserve(bytes);
        self.wake.notify_one();
        let _ = spent.await;
        let latency = self.outbox.impairment().latency_ms;
        if latency > 0 {
            tokio::time::sleep(Duration::from_millis(u64::from(latency))).await;
        }
        !self.cut_from(asker).await
    }

    /// Spends the airtime of what this node takes in: a radio carries both ways.
    async fn bulk_in(&self, bytes: usize) {
        let spent = self.outbox.reserve(bytes);
        self.wake.notify_one();
        let _ = spent.await;
    }

    /// As `bulk_in`, for a piece: gives up, false, as soon as this node is off a cable, rather than wait out the
    /// piece's airtime at a radio's budget (MESH_DATA_PLAN.md step 3).
    async fn piece_in(&self, bytes: usize) -> bool {
        let mut spent = self.outbox.reserve(bytes);
        self.wake.notify_one();
        loop {
            tokio::select! {
                _ = &mut spent => return self.carries_bulk(),
                _ = tokio::time::sleep(Duration::from_millis(250)) => {
                    if !self.carries_bulk() {
                        return false;
                    }
                }
            }
        }
    }

    /// Whether nothing passes between this node and `peer` now, by the harness's link settings.
    async fn cut_from(&self, peer: &str) -> bool {
        self.outbox.impairment().cut
            || self.closed.load(Ordering::Relaxed)
            || (!peer.is_empty() && self.cut_nodes.lock().await.contains(peer))
    }

    /// An object this node holds, with the manifest it serves it with, kept for the next pieces asked.
    async fn served(&self, id: &str) -> Option<Arc<Served>> {
        if let Some((_, s)) = self.serving.lock().expect("serving").iter().find(|(i, _)| i == id) {
            return Some(s.clone());
        }
        let (content_type, data) = self.node.local_object(id).await?;
        let served = tokio::task::spawn_blocking(move || {
            let manifest = crate::pieces::manifest(&data, &content_type);
            Served { data, manifest }
        })
        .await
        .ok()?;
        let served = Arc::new(served);
        let mut serving = self.serving.lock().expect("serving");
        serving.push_front((id.to_string(), served.clone()));
        serving.truncate(SERVING);
        Some(served)
    }

    /// Gets an object from the nodes holding it (MESH_DATA_PLAN.md step 2): whole if it is small, else in pieces,
    /// several in flight, each checked, kept until the whole is in and checked against `id`. Stops when no holder
    /// answers for a piece, with what came kept for the next try. Falls back to asking for it whole when no holder
    /// answers in pieces (a node from before them).
    pub async fn load_object(self: &Arc<Self>, id: &str) -> Option<(String, Vec<u8>)> {
        if self.cut_from("").await {
            return None;
        }
        let manifests = self.manifests(id).await;
        if manifests.is_empty() {
            let got = self.fetch_object(id).await;
            if let Some((_, data)) = &got {
                self.node.received.add(id, "", data.len());
            }
            return got;
        }
        // The same manifest from most holders first.
        let mut groups: Vec<(ObjectManifest, Vec<String>)> = Vec::new();
        for (holder, m) in manifests {
            if !m.whole.is_empty() {
                if crate::objects::id_of(&m.whole) == id && crate::objects::check(&m.whole, &m.content_type).is_ok() {
                    self.bulk_in(m.whole.len()).await;
                    self.node.received.add(id, &holder, m.whole.len());
                    return Some((m.content_type, m.whole));
                }
                self.reject("object not matching its id");
                continue;
            }
            if !crate::pieces::sane(&m) || !crate::objects::CONTENT_TYPES.contains(&m.content_type.as_str()) {
                self.reject("a manifest not adding up");
                continue;
            }
            match groups.iter_mut().find(|(g, _)| crate::pieces::same(g, &m)) {
                Some((_, holders)) => holders.push(holder),
                None => groups.push((m, vec![holder])),
            }
        }
        groups.sort_by_key(|(_, h)| std::cmp::Reverse(h.len()));
        // In pieces is bulk: only over a cable (MESH_DATA_PLAN.md step 3). It waits for one.
        if !groups.is_empty() && !self.carries_bulk() {
            tracing::debug!(id, "bulk waits for a cable");
            return None;
        }
        for (m, holders) in groups {
            match self.load_pieces(id, &m, &holders).await {
                Loaded::Whole(data) => return Some((m.content_type, data)),
                Loaded::Stopped => return None,
                Loaded::Wrong => {
                    // Every piece matched its manifest and the whole didn't match its id: the manifest lied.
                    for _ in &holders {
                        self.reject("a manifest not matching its object");
                    }
                    let st = self.node.state.lock().await;
                    let _ = st.db.drop_pieces(id);
                }
            }
        }
        None
    }

    /// Every manifest of `id` its holders answer with, by holder.
    async fn manifests(&self, id: &str) -> Vec<(String, ObjectManifest)> {
        let Ok(replies) = self
            .session
            .get(format!("{}?{}", self.key(&format!("man/{id}/*")), self.asking()))
            .target(zenoh::query::QueryTarget::All)
            .consolidation(zenoh::query::ConsolidationMode::None)
            .timeout(COMMAND_TIMEOUT)
            .await
        else {
            return Vec::new();
        };
        let cut = self.cut_nodes.lock().await.clone();
        let mut out = Vec::new();
        while let Ok(reply) = replies.recv_async().await {
            let Ok(sample) = reply.result() else { continue };
            let holder = sample.key_expr().as_str().rsplit('/').next().unwrap_or_default().to_string();
            if holder == self.node.node_id || cut.contains(&holder) {
                continue;
            }
            match ObjectManifest::decode(&sample.payload().to_bytes()[..]) {
                Ok(m) => out.push((holder, m)),
                Err(_) => self.reject("garbled manifest"),
            }
        }
        out
    }

    /// Takes the pieces of `id` that `m` lists from `holders`, resuming from those already held.
    async fn load_pieces(self: &Arc<Self>, id: &str, m: &ObjectManifest, holders: &[String]) -> Loaded {
        let count = m.pieces.len();
        let mut have: Vec<Option<Vec<u8>>> = vec![None; count];
        {
            let st = self.node.state.lock().await;
            for (n, bytes) in st.db.pieces(id).unwrap_or_default() {
                if crate::pieces::piece_ok(m, n, &bytes) {
                    have[n] = Some(bytes);
                }
            }
        }
        let mut missing: VecDeque<usize> = (0..count).filter(|&n| have[n].is_none()).collect();
        let (started, resumed) = (Instant::now(), count - missing.len());
        // The holders each piece was asked of and didn't come from; and how many each sent (for the log).
        let mut tried: Vec<Vec<String>> = vec![Vec::new(); count];
        let mut tries = vec![0usize; count];
        let mut sent: BTreeMap<String, usize> = BTreeMap::new();
        let mut asked = tokio::task::JoinSet::new();
        loop {
            // Off a cable mid-load: stop at the next piece, the ones held kept for when one returns (step 3).
            if !self.carries_bulk() {
                let held = have.iter().filter(|p| p.is_some()).count();
                tracing::info!(id, held, of = count, "off a cable: the load stops");
                return Loaded::Stopped;
            }
            // The nearest holder first (MESH_DATA_PLAN.md step 4), ranked again as their rates are measured.
            let known = self.holders(holders).await;
            let ranked = crate::pieces::rank(&known);
            while asked.len() < crate::pieces::IN_FLIGHT
                && let Some(n) = missing.pop_front()
            {
                let Some(holder) = crate::pieces::pick(n, &ranked, &tried[n]) else {
                    // Every holder tried for it: the next pass tries again, from what is held.
                    return Loaded::Stopped;
                };
                let holder = holder.id.clone();
                let size = (m.size as usize - n * m.piece_size as usize).min(m.piece_size as usize);
                let me = self.clone();
                let id = id.to_string();
                asked.spawn(async move {
                    let got = me.ask_piece(&holder, &id, n, size).await;
                    (n, holder, got)
                });
            }
            let Some(Ok((n, holder, got))) = asked.join_next().await else { break };
            match got {
                Some(bytes) if crate::pieces::piece_ok(m, n, &bytes) => {
                    self.node.received.add(id, &holder, bytes.len());
                    *sent.entry(holder).or_default() += 1;
                    // Still coming after longer than a read on demand may wait: reads on demand take what is held
                    // meanwhile, rather than each finding that out by waiting.
                    if started.elapsed() > crate::pieces::ON_DEMAND {
                        *self.node.too_slow.lock().expect("too slow") = Some(Instant::now());
                    }
                    let st = self.node.state.lock().await;
                    if let Err(e) = st.db.put_piece(id, n, &bytes) {
                        tracing::warn!(error = %e, "couldn't keep a piece");
                    }
                    have[n] = Some(bytes);
                }
                None if !self.carries_bulk() => {
                    // Off a cable: the load stops here, the pieces held kept for when one returns (step 3).
                    let held = have.iter().filter(|p| p.is_some()).count();
                    tracing::info!(id, held, of = count, "off a cable: the load stops");
                    return Loaded::Stopped;
                }
                got => {
                    if got.is_some() {
                        self.reject("a piece not matching its hash");
                    }
                    tracing::debug!(id, n, holder, "a piece didn't come; asking the next holder");
                    tried[n].push(holder);
                    tries[n] += 1;
                    if tries[n] >= holders.len().max(2) || self.cut_from("").await {
                        // No holder answers for it now: the next pass tries again, from what is held.
                        return Loaded::Stopped;
                    }
                    if tried[n].len() >= holders.len() {
                        // A lone holder is asked once more.
                        tried[n].clear();
                    }
                    missing.push_back(n);
                }
            }
        }
        let pieces: Option<Vec<Vec<u8>>> = have.into_iter().collect();
        let Some(pieces) = pieces else { return Loaded::Stopped };
        let whole = {
            let id = id.to_string();
            tokio::task::spawn_blocking(move || crate::pieces::assemble(&id, &pieces)).await.ok().flatten()
        };
        match whole {
            Some(data) => {
                let from = sent.iter().map(|(h, n)| format!("{h}:{n}")).collect::<Vec<_>>().join(",");
                tracing::info!(id, pieces = count, resumed, from, secs = started.elapsed().as_secs(), "object loaded in pieces");
                let st = self.node.state.lock().await;
                let _ = st.db.drop_pieces(id);
                Loaded::Whole(data)
            }
            None => Loaded::Wrong,
        }
    }

    /// The holders of an object as this node sees them: an asset's node or not by its certificate's role, direct or
    /// via another node by its presence, its rate as measured (MESH_DATA_PLAN.md step 4).
    async fn holders(&self, ids: &[String]) -> Vec<crate::pieces::Holder> {
        let peers = self.peers.lock().await;
        let rates = self.holder_rates.lock().expect("holder rates");
        ids.iter()
            .map(|id| {
                let p = peers.get(id);
                crate::pieces::Holder {
                    id: id.clone(),
                    asset: p.is_some_and(|p| p.role == "asset"),
                    via: p.is_some_and(|p| !p.via.is_empty()),
                    rate: rates.get(id).copied(),
                }
            })
            .collect()
    }

    /// Asks `holder` for piece `n` of `id`, after spending its airtime on this node's link, and waits for it as long
    /// as the slower of the two links needs. The holder's rate is measured from the asking to the answer.
    async fn ask_piece(&self, holder: &str, id: &str, n: usize, size: usize) -> Option<Vec<u8>> {
        if !self.piece_in(size).await || self.cut_from(holder).await {
            return None;
        }
        let (rate, latency) = {
            let st = self.node.state.lock().await;
            let (mine, theirs) = (st.link_for(&self.node.node_id), st.link_for(holder));
            let rate = [mine.rate_bytes_per_s, theirs.rate_bytes_per_s].into_iter().filter(|&r| r > 0).min().unwrap_or(0);
            (rate, mine.latency_ms + theirs.latency_ms)
        };
        let asked = Instant::now();
        let replies = self
            .session
            .get(format!("{}?{}", self.key(&format!("piece/{holder}/{id}/{n}")), self.asking()))
            .timeout(crate::pieces::piece_timeout(size, rate, latency))
            .await
            .ok()?;
        let reply = replies.recv_async().await.ok()?;
        let sample = reply.result().ok()?;
        let bytes = sample.payload().to_bytes().to_vec();
        let secs = asked.elapsed().as_secs_f64().max(1e-3);
        let mut rates = self.holder_rates.lock().expect("holder rates");
        let was = rates.get(holder).copied();
        rates.insert(holder.to_string(), crate::pieces::blend(was, bytes.len() as f64 / secs));
        Some(bytes)
    }

    /// Sends a request to `home` as a signed command and returns its answer.
    async fn ask(
        &self,
        home: &str,
        owner: &str,
        body: Request,
    ) -> Result<server_message::Body, String> {
        let unreachable = || crate::node::unreachable(home);
        let known_down = {
            let peers = self.peers.lock().await;
            peers.get(home).is_none_or(|p| !p.up)
        };
        let link = self.outbox.impairment();
        let home_cut = self.cut_nodes.lock().await.contains(home);
        if known_down || link.cut || home_cut || self.closed.load(Ordering::Relaxed) {
            return Err(unreachable());
        }
        // There and back. Commands are never dropped, only delayed.
        tokio::time::sleep(Duration::from_millis(2 * u64::from(link.latency_ms))).await;
        let timeout = if matches!(body, Request::CreateTask(_)) { ORDER_TIMEOUT } else { COMMAND_TIMEOUT };
        let mut nonce = [0u8; 8];
        getrandom::fill(&mut nonce).map_err(|_| "no random source".to_string())?;
        let cmd = PeerCommand {
            owner: owner.to_string(),
            request: Some(ClientMessage {
                request_id: String::new(),
                body: Some(body),
                on_behalf_of: String::new(),
            }),
            deliver_before_ms: Node::now_ms() + DELIVER_WITHIN.as_millis() as i64,
            nonce: u64::from_le_bytes(nonce),
        };
        let message = cmd.encode_to_vec();
        let signature = self.config.identity.key.sign(&message).to_bytes().to_vec();
        let sealed = Sealed {
            message,
            signature,
            certificate: Some(self.config.identity.certificate.clone()),
        };
        let replies = self
            .session
            .get(self.key(&format!("cmd/{home}")))
            .payload(sealed.encode_to_vec())
            .timeout(timeout)
            .await
            .map_err(|_| unreachable())?;
        let Ok(reply) = replies.recv_async().await else {
            return Err(unreachable());
        };
        let sample = reply.result().map_err(|_| unreachable())?;
        let answer = ServerMessage::decode(&sample.payload().to_bytes()[..])
            .map_err(|_| "garbled answer".to_string())?;
        answer.body.ok_or_else(|| "garbled answer".into())
    }

    /// Carries out a command a peer routed here, as its operator's request: if an operator node
    /// signed it, it arrived in time, and it hasn't been carried out already.
    async fn carry_out(&self, bytes: &[u8]) -> ServerMessage {
        let result = match self.open_command(bytes).await {
            // A read, not a change: answered here with the trail rather than an id.
            Ok((_, Request::QueryHistory(q))) => {
                let body = match self.node.local_history(q).await {
                    Ok(reply) => server_message::Body::HistoryReply(reply),
                    Err(reason) => server_message::Body::Rejected(Rejected {
                        request_id: String::new(),
                        reason,
                    }),
                };
                return ServerMessage { body: Some(body) };
            }
            // A bid for one of this node's assets (FLEET_PLAN step 1): a read, answered with the bid.
            Ok((_, Request::Query(q))) => {
                let body = match q.body {
                    Some(crate::pb::query::Body::PriceOrder(_)) => match self.node.query(q).await {
                        Ok(reply) => server_message::Body::QueryReply(reply),
                        Err(reason) => server_message::Body::Rejected(Rejected { request_id: String::new(), reason }),
                    },
                    _ => server_message::Body::Rejected(Rejected {
                        request_id: String::new(),
                        reason: "Only a bid is asked of a peer".into(),
                    }),
                };
                return ServerMessage { body: Some(body) };
            }
            // For this node's agent, from an operator of another node.
            Ok((owner, Request::AgentAsk(a))) => self.node.ask_agent(&owner, a),
            Ok((owner, Request::AgentDecide(d))) => self.node.decide_for_agent(&owner, d),
            Ok((owner, Request::AgentSteer(s))) => self.node.steer_agent(&owner, s),
            Ok((owner, body)) => {
                tracing::info!(by = %owner, "command from a peer");
                self.node
                    .apply_here(ClientRole::Operator, &owner, body)
                    .await
            }
            Err(why) => {
                self.reject(&why);
                Err(why)
            }
        };
        let body = match result {
            Ok(id) => server_message::Body::Accepted(Accepted {
                request_id: String::new(),
                id,
                left_out: Vec::new(),
            }),
            Err(reason) => server_message::Body::Rejected(Rejected {
                request_id: String::new(),
                reason,
            }),
        };
        ServerMessage { body: Some(body) }
    }

    /// Checks a sealed command and returns who asked and what.
    async fn open_command(&self, bytes: &[u8]) -> Result<(String, Request), String> {
        let garbled = || "garbled command".to_string();
        if bytes.len() > MAX_MESSAGE {
            return Err(garbled());
        }
        let sealed = Sealed::decode(bytes).map_err(|_| garbled())?;
        let cmd = PeerCommand::decode(&sealed.message[..]).map_err(|_| garbled())?;
        let issuer = crate::node::node_of(&cmd.owner);
        if self.revoked.lock().await.contains(issuer) {
            return Err(format!("{issuer} is revoked"));
        }
        let (role, _, key) = self
            .identify(issuer, sealed.certificate.as_ref())
            .await
            .ok_or_else(|| format!("{issuer} is not a known node"))?;
        if !signed_by(&key, &sealed) {
            return Err(format!("not signed by {issuer}"));
        }
        // An asset's node gives orders only as a team job's lead, which the node it lands on judges (NODE_AGENT_PLAN
        // step 6) once the command is known to be fresh.
        if role != "operator" && role != "asset" {
            return Err(format!("Not permitted: {role} nodes can't give orders"));
        }
        let now = Node::now_ms();
        if cmd.deliver_before_ms + CLOCK_SKEW_MS < now {
            return Err("Arrived too late".into());
        }
        if cmd.deliver_before_ms > now + DELIVER_WITHIN.as_millis() as i64 + CLOCK_SKEW_MS {
            return Err("Deadline too far ahead".into());
        }
        {
            let mut seen = self.seen.lock().await;
            seen.retain(|_, until| *until >= now);
            if seen
                .insert(cmd.nonce, cmd.deliver_before_ms + CLOCK_SKEW_MS)
                .is_some()
            {
                return Err("Already carried out".into());
            }
        }
        let mut body = cmd.request.and_then(|r| r.body).ok_or_else(garbled)?;
        if role == "asset" {
            self.node.from_lead(issuer, &body).await?;
        }
        // Only a person gives an order short of its data anyway (MESH_DATA_PLAN.md step 1): from an operator's
        // node, never from an asset's (a team's lead).
        if role != "operator"
            && let crate::pb::client_message::Body::CreateTask(c) = &mut body
        {
            c.confirm_not_ready = false;
        }
        Ok((cmd.owner, body))
    }

    /// Takes up a revocation list if the CA signed it and it is newer than the one held, and
    /// passes it on. From then on nothing from a node it names is taken. Returns the serial now
    /// held.
    pub async fn adopt(&self, signed: SignedRevocations) -> Result<u64, String> {
        let list = pki::verify_revocations(&self.config.identity.ca, &signed, &self.config.group)?;
        let held = {
            let st = self.node.state.lock().await;
            st.revocations.as_ref().map_or(0, pki::serial)
        };
        if list.serial <= held {
            return Ok(held);
        }
        self.node.set_revocations(&signed).await;
        let revoked: HashSet<String> = list.revoked.iter().cloned().collect();
        tracing::warn!(serial = list.serial, revoked = ?list.revoked, "revocation list taken up");
        let changed: Vec<(String, PeerInfo)> = {
            let mut peers = self.peers.lock().await;
            peers
                .iter_mut()
                .filter(|(id, p)| p.revoked != revoked.contains(*id))
                .map(|(id, p)| {
                    p.revoked = !p.revoked;
                    if p.revoked {
                        p.up = false;
                    }
                    (id.clone(), p.info())
                })
                .collect()
        };
        *self.revoked.lock().await = revoked;
        for (id, info) in changed {
            self.node.peer_changed(&id, info).await;
        }
        self.share(PeerBody::Revocations(signed)).await;
        Ok(list.serial)
    }

    /// The role and key of `node`: a peer already heard, or else the certificate given.
    async fn identify(
        &self,
        node: &str,
        certificate: Option<&SignedCertificate>,
    ) -> Option<(String, Vec<String>, VerifyingKey)> {
        if let Some(p) = self.peers.lock().await.get(node) {
            return Some((p.role.clone(), p.rights.clone(), p.key));
        }
        self.certified(node, Some(certificate?)).await
    }

    /// Whether a record may come from a node whose role is `role`. It is always the record's
    /// owner, since a record passed on travels in its owner's seal. Corrections are operators'
    /// to make, and a gateway's, which brings in edits from its bridges. The link settings are
    /// operators'. Zones are any operator's to edit, so a zone is taken only from an operator.
    /// Who owns an entity, task or alert is checked when it is applied.
    fn permitted(role: &str, body: &PeerBody) -> bool {
        match body {
            PeerBody::Correction(_) => role == "operator" || role == "gateway",
            PeerBody::Zone(_)
            | PeerBody::Team(_)
            | PeerBody::Rule(_)
            | PeerBody::Preset(_)
            | PeerBody::Impairment(_)
            | PeerBody::NodeLink(_) => role == "operator",
            _ => true,
        }
    }

    /// Sends one of this node's own records on the key for its kind.
    async fn share(&self, body: PeerBody) {
        if matches!(body, PeerBody::Impairment(_) | PeerBody::NodeLink(_)) {
            self.refresh_link().await;
        }
        if let Some(rest) = rest_of(&body) {
            self.send(&rest, body).await;
        }
    }

    /// What this node can offer its peers: its own records, every zone, and other nodes' records
    /// it holds its owner's seal for, with that seal. A record it can't prove is its owner's
    /// isn't passed on.
    async fn offered(&self) -> Vec<(crate::node::Record, Option<Vec<u8>>)> {
        let records = self.node.records().await;
        let st = self.node.state.lock().await;
        let me = self.node.node_id.as_str();
        records
            .into_iter()
            .filter_map(|r| {
                // Zones and the revocation list are anyone's to pass on.
                if r.home.is_empty() || r.home == me {
                    return Some((r, None));
                }
                let seal = st.seals.get(&(r.kind as i32, r.id.clone()))?.clone();
                Some((r, Some(seal)))
            })
            .collect()
    }

    /// Takes up the harness's link settings as the node now holds them: this node's own for what
    /// it sends, and which nodes are cut off. A cut that heals starts anti-entropy at once: it may
    /// have been too short for the peers to see each other go down.
    async fn refresh_link(&self) {
        let (mine, cut) = {
            let st = self.node.state.lock().await;
            (st.link_for(&self.node.node_id), st.cut_nodes())
        };
        let healed = self.outbox.impairment().cut && !mine.cut;
        let was = self.link_class();
        self.outbox.set_impairment(mine);
        self.class_changed(was).await;
        *self.cut_nodes.lock().await = cut.into_iter().collect();
        if healed {
            // Boxed: digests go out through `share`, which takes up link settings.
            Box::pin(self.sync_with_all()).await;
        }
    }

    /// Offers every peer that is up a digest of what this node holds.
    async fn sync_with_all(&self) {
        let up: Vec<String> = {
            let peers = self.peers.lock().await;
            peers
                .iter()
                .filter(|(_, p)| p.up)
                .map(|(id, _)| id.clone())
                .collect()
        };
        for peer in up {
            self.sync_with(&peer).await;
        }
    }

    /// Offers one peer a digest per kind of durable record. It asks for what it lacks.
    async fn sync_with(&self, peer: &str) {
        let records: Vec<_> = self.offered().await.into_iter().map(|(r, _)| r).collect();
        for kind in [
            RecordKind::Entity,
            RecordKind::Correction,
            RecordKind::Task,
            RecordKind::Alert,
            RecordKind::Zone,
            RecordKind::Team,
            RecordKind::Rule,
            RecordKind::Preset,
            RecordKind::Revocations,
        ] {
            let entries = records
                .iter()
                .filter(|r| r.kind == kind)
                .map(|r| DigestEntry {
                    id: r.id.clone(),
                    stamp: Some(r.stamp.clone()),
                    owner_node: r.home.clone(),
                })
                .collect();
            let digest = Digest {
                to_node: peer.to_string(),
                kind: kind as i32,
                entries,
            };
            self.share(PeerBody::Digest(digest)).await;
        }
    }

    /// A peer's digest: ask it for whatever this node lacks or holds older, except this node's
    /// own records, which only this node writes.
    async fn on_digest(&self, from: &str, role: &str, digest: Digest) {
        let mine: HashMap<String, crate::pb::Hlc> = self
            .node
            .records()
            .await
            .into_iter()
            .filter(|r| r.kind as i32 == digest.kind)
            .map(|r| (r.id, r.stamp))
            .collect();
        let me = self.node.node_id.as_str();
        // A zone is anyone's to edit: two copies may each hold an edit the other lacks, so any
        // difference is worth a merge, not only a newer stamp. Zones are only taken from
        // operators, so there's no asking anyone else for them.
        let collaborative = is_collaborative(digest.kind);
        if collaborative && role != "operator" {
            return;
        }
        let ids: Vec<String> = digest
            .entries
            .into_iter()
            .filter(|e| e.owner_node != me)
            .filter(|e| match (mine.get(&e.id), &e.stamp) {
                (None, _) => true,
                (Some(held), Some(theirs)) => match crate::hlc::compare(theirs, held) {
                    std::cmp::Ordering::Greater => true,
                    std::cmp::Ordering::Less => collaborative,
                    std::cmp::Ordering::Equal => false,
                },
                (Some(_), None) => false,
            })
            .map(|e| e.id)
            .collect();
        if ids.is_empty() {
            return;
        }
        tracing::info!(peer = %from, kind = digest.kind, records = ids.len(), "asking for what is missing");
        {
            let mut wanted = self.wanted.lock().await;
            for id in &ids {
                wanted.insert((digest.kind, id.clone()), Instant::now());
            }
        }
        let want = Want {
            to_node: from.to_string(),
            kind: digest.kind,
            ids,
        };
        self.share(PeerBody::Want(want)).await;
    }

    /// A peer asked for records: send each, this node's own freshly signed, another node's in
    /// the sealed message its owner sent it in.
    async fn on_want(&self, want: Want) {
        let ids: std::collections::HashSet<String> = want.ids.into_iter().collect();
        for (r, seal) in self.offered().await {
            if r.kind as i32 != want.kind || !ids.contains(&r.id) {
                continue;
            }
            self.sent_on_request.fetch_add(1, Ordering::Relaxed);
            match (seal, rest_of(&r.body)) {
                (Some(bytes), Some(rest)) => self.send_sealed(&rest, tier_of(&r.body), bytes).await,
                _ => self.share(r.body).await,
            }
        }
    }

    async fn announce(&self) {
        let info = self.session.info();
        // The class of the best live connection (MESH_DATA_PLAN.md step 3): a cable unplugged drops its link.
        let live = crate::links::best(info.links().await.map(|l| {
            crate::links::class_of_link(&l.src().to_string(), &l.dst().to_string(), &self.connect_classes, &self.listen_classes)
        }));
        let was = self.link_class();
        self.live_class.store(live as i32, Ordering::Relaxed);
        self.class_changed(was).await;
        let mut direct: HashSet<String> = info.peers_zid().await.map(|z| z.to_string()).collect();
        direct.extend(info.routers_zid().await.map(|z| z.to_string()));
        let links = {
            let peers = self.peers.lock().await;
            peers
                .iter()
                .filter(|(_, p)| direct.contains(&p.zid))
                .map(|(id, _)| id.clone())
                .collect()
        };
        *self.direct.lock().await = direct;
        let entity_count = self.node.state.lock().await.store.len() as u32;
        let presence = NodePresence {
            role: self.config.identity.role(),
            certificate: Some(self.config.identity.certificate.clone()),
            entity_count,
            zid: self.session.zid().to_string(),
            links,
            position_interval_ms: self.outbox.interval().as_millis() as u32,
            bridge_rejected: self.node.bridge_rejected.load(Ordering::Relaxed),
            agent: Some(self.node.agent_presence()).filter(|a| a.up),
            link_class: self.link_class() as i32,
        };
        let rest = format!("node/{}", self.node.node_id);
        self.send(&rest, PeerBody::Presence(presence)).await;
    }

    /// Takes in a message from a peer whose role is `role` and rights `rights`, as `sealed`, the bytes it came in.
    async fn receive(&self, msg: PeerMessage, role: &str, rights: &[String], sealed: &[u8]) {
        let origin = msg.origin_node;
        if origin == self.node.node_id {
            return;
        }
        // Link settings always get through, or a cut could never be healed. Nothing else does
        // while this node, or the sender, is cut off.
        let setting = matches!(
            msg.body,
            Some(PeerBody::Impairment(_) | PeerBody::NodeLink(_))
        );
        if !setting
            && (self.outbox.impairment().cut || self.cut_nodes.lock().await.contains(&origin))
        {
            return;
        }
        if let Some(t) = &msg.time {
            self.node.state.lock().await.clock.observe(t);
        }
        let me = self.node.node_id.as_str();
        match msg.body {
            Some(PeerBody::Presence(p)) => self.heard(&origin, p).await,
            Some(PeerBody::Digest(d)) if d.to_node == me => self.on_digest(&origin, role, d).await,
            Some(PeerBody::Want(w)) if w.to_node == me => self.on_want(w).await,
            Some(PeerBody::Digest(_) | PeerBody::Want(_)) => {}
            Some(PeerBody::Agent(r)) if r.to_node == me => self.node.relayed(&origin, r),
            Some(PeerBody::Agent(_)) => {}
            Some(PeerBody::Revocations(signed)) => {
                let key = (RecordKind::Revocations as i32, "revocations".to_string());
                self.wanted.lock().await.remove(&key);
                if let Err(why) = self.adopt(signed).await {
                    self.reject(&why);
                }
            }
            Some(mut body) => {
                if let Some(key) = record_key(&body) {
                    self.wanted.lock().await.remove(&key);
                }
                // A relay passes a record on in its owner's seal; one that only says whose it is
                // could have written it itself.
                if !msg.record_owner.is_empty() {
                    self.reject("passed on without its owner's seal");
                    return;
                }
                if !Self::permitted(role, &body) {
                    self.reject("not permitted for its role");
                    return;
                }
                // Outside data comes only from a node with the right for it (DATA_STRATEGY.md 4.3): any source,
                // weather included, not only those with editions. A drone, hijacked or not, can't publish one.
                if let Some(why) = Self::unauthorised_source(rights, &body) {
                    self.refuse_source("Source refused", &origin, &body, &why).await;
                    return;
                }
                // Data every node decides with comes signed (CRITICAL_DATA_PLAN.md step 2): a source whose
                // editions don't all check out is refused whole, keeping what this node held, and said.
                if let Some(why) = self.bad_edition(&body).await {
                    self.refuse_source("Edition refused", &origin, &body, &why).await;
                    return;
                }
                if let PeerBody::Entity(e) = &body
                    && let Some(entity) = e.entity.as_ref().filter(|e| e.source.is_some())
                {
                    self.node.clear_raised_alert(&format!("edition-{}", entity.entity_id)).await;
                }
                // Kept with what this node held of it (MESH_DATA_PLAN.md step 6): every maker's editions, and a run from
                // a second fetcher only if it says what the run held says.
                if let Err(why) = self.merge_source(&mut body).await {
                    self.refuse_source("Different data", &origin, &body, &why).await;
                    return;
                }
                // Keep the owner's seal to pass the record on. Zones are anyone's, so they go
                // out signed by whoever passes them on.
                let seal = record_key(&body)
                    .filter(|(kind, _)| !is_collaborative(*kind))
                    .map(|key| (key, sealed.to_vec()));
                self.node.apply_peer(&origin, body, seal).await;
                if setting {
                    self.refresh_link().await;
                }
            }
            None => {}
        }
    }

    /// Notes a peer as heard now; one that was unknown or down comes up. A peer counts only once
    /// its certificate checks out, and its role is the one the certificate gives it.
    async fn heard(&self, origin: &str, presence: NodePresence) {
        let Some((role, rights, key)) = self.certified(origin, presence.certificate.as_ref()).await else {
            return;
        };
        self.node.peer_agent(origin, presence.agent.clone());
        let (came_up, counted) = {
            let mut peers = self.peers.lock().await;
            let peer = peers.entry(origin.to_string()).or_insert_with(|| Peer {
                role: role.clone(),
                last_heard: Instant::now(),
                up: false,
                zid: String::new(),
                links: Vec::new(),
                via: String::new(),
                interval_ms: 0,
                revoked: false,
                bridge_rejected: 0,
                link_class: 0,
                key,
                rights: rights.clone(),
            });
            peer.last_heard = Instant::now();
            peer.role = role;
            peer.key = key;
            peer.rights = rights;
            peer.zid = presence.zid;
            peer.links = presence.links;
            peer.interval_ms = presence.position_interval_ms;
            let counted = peer.bridge_rejected != presence.bridge_rejected || peer.link_class != presence.link_class;
            peer.bridge_rejected = presence.bridge_rejected;
            peer.link_class = presence.link_class;
            let came_up = !peer.up;
            peer.up = true;
            if came_up {
                tracing::info!(peer = %origin, role = %peer.role, "peer up");
            }
            (came_up, counted)
        };
        let changed = self.route().await;
        if came_up || counted {
            let info = self.peers.lock().await[origin].info();
            self.node.peer_changed(origin, info).await;
        }
        for (id, info) in changed {
            if !((came_up || counted) && id == origin) {
                self.node.peer_changed(&id, info).await;
            }
        }
        if came_up {
            self.sync_with(origin).await;
        }
    }

    /// Works out which peers are reached through another, from the direct sessions and each
    /// peer's announced links. Returns the up peers whose route changed.
    async fn route(&self) -> Vec<(String, PeerInfo)> {
        let direct = self.direct.lock().await.clone();
        let mut peers = self.peers.lock().await;
        let relays: Vec<(String, Vec<String>)> = peers
            .iter()
            .filter(|(_, p)| p.up && direct.contains(&p.zid))
            .map(|(id, p)| (id.clone(), p.links.clone()))
            .collect();
        let mut changed = Vec::new();
        for (id, peer) in peers.iter_mut() {
            // Until the first announcement has listed sessions, count everyone as direct.
            let via = if direct.is_empty() || direct.contains(&peer.zid) {
                String::new()
            } else {
                relays
                    .iter()
                    .find(|(_, links)| links.contains(id))
                    .map(|(relay, _)| relay.clone())
                    .unwrap_or_default()
            };
            if via != peer.via {
                peer.via = via;
                if peer.up {
                    changed.push((id.clone(), peer.info()));
                }
            }
        }
        changed
    }

    async fn check_peers(&self) {
        let mut peers = self.peers.lock().await;
        for (id, peer) in peers.iter_mut() {
            if peer.up && peer.last_heard.elapsed() > PEER_TIMEOUT {
                peer.up = false;
                self.node.peer_agent(id, None);
                tracing::warn!(peer = %id, "peer down");
                self.node.peer_changed(id, peer.info()).await;
            }
        }
    }
}

/// Whether what is sent to `node` now can reach it: it is heard, and this node's link to it isn't cut. A node can
/// hear a peer again a moment before it learns its own cut is lifted, and what it sent meanwhile would be lost.
fn reachable(st: &crate::node::State, node: &str) -> bool {
    st.peers.get(node).is_some_and(|p| p.up) && !st.link.cut && !st.link_for(node).cut
}

/// How urgently `body` goes out; `None` for the harness's link settings, which skip the queue.
fn tier_of(body: &PeerBody) -> Option<Tier> {
    match body {
        PeerBody::Impairment(_) | PeerBody::NodeLink(_) => None,
        PeerBody::Presence(_)
        | PeerBody::Task(_)
        | PeerBody::Revocations(_)
        | PeerBody::Agent(_) => Some(Tier::Command),
        PeerBody::Alert(_) => Some(Tier::Alert),
        PeerBody::Zone(_) | PeerBody::Team(_) | PeerBody::Rule(_) | PeerBody::Preset(_) => {
            Some(Tier::Durable)
        }
        PeerBody::Entity(e) if !e.entity.as_ref().is_some_and(|e| e.no_expiry) => {
            Some(Tier::Ephemeral)
        }
        _ => Some(Tier::Durable),
    }
}

/// The key, under the group, that `body` goes out on. Presence has its own.
fn rest_of(body: &PeerBody) -> Option<String> {
    Some(match body {
        PeerBody::Entity(e) => {
            let id = e.entity.as_ref().map(|e| e.entity_id.as_str());
            format!("eph/{}", id.unwrap_or_default())
        }
        PeerBody::Delete(d) => format!("eph/{}", d.entity_id),
        PeerBody::Correction(c) => format!("dur/correction/{}", c.entity_id),
        PeerBody::Task(t) => format!("dur/task/{}", t.task_id),
        PeerBody::Alert(a) => format!("dur/alert/{}", a.alert_id),
        PeerBody::Impairment(_) | PeerBody::NodeLink(_) => "link".to_string(),
        PeerBody::Zone(z) => format!("crdt/{}", z.id),
        PeerBody::Team(t) => format!("crdt/team/{}", t.id),
        PeerBody::Rule(r) => format!("crdt/rule/{}", r.id),
        PeerBody::Preset(p) => format!("crdt/preset/{}", p.id),
        PeerBody::Revocations(_) => "dur/revocations".to_string(),
        PeerBody::Digest(d) => format!("sync/{}", d.to_node),
        PeerBody::Want(w) => format!("sync/{}", w.to_node),
        PeerBody::Agent(a) => format!("agent/{}", a.to_node),
        PeerBody::Presence(_) => return None,
    })
}

/// Whether `sealed` carries `key`'s signature over its message.
fn signed_by(key: &VerifyingKey, sealed: &Sealed) -> bool {
    Signature::from_slice(&sealed.signature)
        .is_ok_and(|s| key.verify_strict(&sealed.message, &s).is_ok())
}

/// Whether records of `kind` are anyone's to edit, merged rather than replaced: zones and teams.
fn is_collaborative(kind: i32) -> bool {
    kind == RecordKind::Zone as i32
        || kind == RecordKind::Team as i32
        || kind == RecordKind::Rule as i32
        || kind == RecordKind::Preset as i32
}

/// The kind and id anti-entropy knows a record by.
fn record_key(body: &PeerBody) -> Option<(i32, String)> {
    let key = match body {
        PeerBody::Entity(e) => (RecordKind::Entity, e.entity.as_ref()?.entity_id.clone()),
        PeerBody::Correction(c) => (
            RecordKind::Correction,
            format!("{}|{}", c.entity_id, c.field_path),
        ),
        PeerBody::Task(t) => (RecordKind::Task, t.task_id.clone()),
        PeerBody::Alert(a) => (RecordKind::Alert, a.alert_id.clone()),
        PeerBody::Zone(z) => (RecordKind::Zone, z.id.clone()),
        PeerBody::Team(t) => (RecordKind::Team, t.id.clone()),
        PeerBody::Rule(r) => (RecordKind::Rule, r.id.clone()),
        PeerBody::Preset(p) => (RecordKind::Preset, p.id.clone()),
        _ => return None,
    };
    Some((key.0 as i32, key.1))
}

/// The first tile two lists of one run hold under different objects, said by its corner and hours: the same tile of
/// the same run is the same bytes whoever decoded it (MESH_DATA_PLAN.md step 6), so a difference is wrong data.
fn tile_differs(a: &[crate::pb::WeatherTile], b: &[crate::pb::WeatherTile]) -> Option<String> {
    let key = |t: &crate::pb::WeatherTile| {
        ((t.lat0 * 1e4).round() as i64, (t.lon0 * 1e4).round() as i64, (t.size_deg * 1e4).round() as i64, t.first_hour, t.last_hour, t.overview)
    };
    let held: std::collections::HashMap<_, &str> = a.iter().map(|t| (key(t), t.object_id.as_str())).collect();
    b.iter()
        .find(|t| held.get(&key(t)).is_some_and(|o| !o.is_empty() && !t.object_id.is_empty() && *o != t.object_id))
        .map(|t| format!("{}, {} hours {}-{}", t.lat0, t.lon0, t.first_hour, t.last_hour))
}

#[cfg(test)]
mod tests {
    use super::Latest;

    #[test]
    fn the_same_tile_of_one_run_must_be_the_same_object() {
        use super::tile_differs;
        let t = |lat0: f64, first_hour: u32, object_id: &str| crate::pb::WeatherTile { lat0, lon0: -10.0, size_deg: 5.0, first_hour, last_hour: first_hour + 5, object_id: object_id.into(), ..Default::default() };
        let held = [t(30.0, 0, "a"), t(30.0, 6, "b")];
        // The same, or other tiles only: alike.
        assert_eq!(tile_differs(&held, &[t(30.0, 0, "a"), t(35.0, 0, "z")]), None);
        // Another block of hours is another tile.
        assert_eq!(tile_differs(&held, &[t(30.0, 1, "q")]), None);
        // One tile under another object: different data.
        assert_eq!(tile_differs(&held, &[t(30.0, 6, "c")]).as_deref(), Some("30, -10 hours 6-11"));
    }

    #[tokio::test]
    async fn a_newer_item_replaces_the_one_waiting_and_keeps_its_place() {
        let lane: Latest<u32> = Latest::default();
        lane.push("a".into(), 1);
        lane.push("b".into(), 2);
        lane.push("a".into(), 3);
        assert_eq!(lane.pop().await, 3);
        assert_eq!(lane.pop().await, 2);
        assert!(lane.try_pop().is_none());
        lane.push("a".into(), 4);
        assert_eq!(lane.pop().await, 4);
    }
}
