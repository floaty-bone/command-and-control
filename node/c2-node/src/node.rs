//! The node's shared state and its event bus.
//!
//! Every mutation takes the lock, changes the state and sends its events while still holding the
//! lock. A subscriber takes the lock, reads the snapshot and subscribes to the bus before
//! releasing it, so between its snapshot and the live events there is no gap and no duplicate.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::sync::{Mutex, broadcast};

use crate::alerts::Alerts;
use crate::db::Db;
use crate::hlc::Clock;
use crate::mesh::Mesh;
use crate::pb::{
    Alert, ClientRole, ConnectionStatus, Entity, LinkImpairment, LinkStatus, PeerCorrection,
    PeerDelete, PeerEntity, Provenance, Template, client_message::Body as Request,
    peer_message::Body as PeerBody,
};
use crate::store::{self, ChangeKind, Store};
use crate::tasks::{self, Tasks};

/// How far a client may fall behind before it is cut off and must resubscribe.
pub const EVENT_CAPACITY: usize = 4096;

#[derive(Debug, Clone)]
pub enum Event {
    Entity(store::Change),
    Task(tasks::TaskChange),
    Alert {
        alert: Alert,
        created: bool,
    },
    /// Another node in the mesh came up or went down.
    Peer {
        node_id: String,
        role: String,
        up: bool,
    },
    /// The link's impairment or queue changed.
    Link(LinkStatus),
}

pub struct State {
    pub clock: Clock,
    pub store: Store,
    pub tasks: Tasks,
    pub alerts: Alerts,
    /// Where accepted changes are kept. `:memory:` for a node that forgets on restart.
    pub db: Db,
    /// Other nodes in the mesh by id: their role and whether they are up.
    pub peers: BTreeMap<String, (String, bool)>,
    /// What this node's own writes owe the mesh, drained after each one.
    outbound: Vec<PeerBody>,
    /// The node each task or alert received from a peer came from: where requests about it go.
    homes: HashMap<String, String>,
    /// The test harness's setting for the mesh link.
    pub link: LinkImpairment,
}

/// An operator's correction, as the database keeps it: entity, field path, value, who.
type Correction = (String, String, Entity, Provenance);

/// What an accepted request did.
struct Outcome {
    id: String,
    events: Vec<Event>,
    correction: Option<Correction>,
    /// Cleared alerts the history bound dropped, to delete from the database too.
    dropped_alerts: Vec<String>,
}

impl Outcome {
    fn new(id: impl Into<String>, events: Vec<Event>) -> Outcome {
        Outcome {
            id: id.into(),
            events,
            correction: None,
            dropped_alerts: Vec::new(),
        }
    }
}

pub struct Node {
    pub node_id: String,
    pub state: Mutex<State>,
    pub events: broadcast::Sender<Arc<Event>>,
    /// This node's own writes, for the mesh to send to its peers. Never what peers sent it.
    pub replicate: broadcast::Sender<Arc<PeerBody>>,
    /// Set once the mesh is up; requests about what other nodes own go through it.
    pub mesh: OnceLock<Arc<Mesh>>,
    /// Messages waiting to go out to the mesh, as the mesh last reported.
    pub queued: AtomicU32,
}

impl Node {
    /// A node that keeps nothing across restarts.
    pub fn new(node_id: impl Into<String>) -> Arc<Node> {
        Node::open(node_id, ":memory:").expect("an in-memory database opens")
    }

    /// A node backed by the database at `path`, restoring what it holds: zones, corrections,
    /// tasks, alerts, the task counter and the clock. `:memory:` gives a throwaway database.
    pub fn open(node_id: impl Into<String>, path: impl AsRef<Path>) -> rusqlite::Result<Arc<Node>> {
        let node_id = node_id.into();
        let mut db = Db::open(path)?;
        let kept = db.load()?;

        let mut clock = Clock::new(node_id.clone());
        if let Some(last) = &kept.clock {
            clock.restore(last);
        }
        tracing::info!(
            zones = kept.entities.len(),
            corrections = kept.corrections.len(),
            tasks = kept.tasks.len(),
            alerts = kept.alerts.len(),
            "restored from the database"
        );
        // Before the mesh, owners were the client's name alone; they are "<node>/<client>" now.
        let entities = kept
            .entities
            .into_iter()
            .map(|(owner, e)| match owner.contains('/') {
                true => (owner, e),
                false => (format!("{node_id}/{owner}"), e),
            })
            .collect();
        let state = State {
            clock,
            store: Store::restore(entities, kept.corrections),
            tasks: Tasks::restore(kept.tasks, kept.issued),
            alerts: Alerts::restore(kept.alerts),
            db,
            peers: BTreeMap::new(),
            outbound: Vec::new(),
            homes: HashMap::new(),
            link: LinkImpairment::default(),
        };
        Ok(Node::with_state(node_id, state))
    }

    fn with_state(node_id: String, state: State) -> Arc<Node> {
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let (replicate, _) = broadcast::channel(EVENT_CAPACITY);
        Arc::new(Node {
            node_id,
            state: Mutex::new(state),
            events,
            replicate,
            mesh: OnceLock::new(),
            queued: AtomicU32::new(0),
        })
    }

    /// Applies one request from a client. Returns the id of what it touched, or the reason it
    /// was refused. An accepted request is written to the database, then announced, all under
    /// the lock.
    ///
    /// An operator's request about something another node owns (an order for its asset, a stop,
    /// an acknowledgement of its alert) is sent to that node, and answered with its reply.
    pub async fn apply(
        &self,
        role: ClientRole,
        owner: &str,
        body: Request,
    ) -> Result<String, String> {
        if role == ClientRole::Operator {
            let home = self.state.lock().await.home_of(&self.node_id, &body);
            if let Some(home) = home {
                let Some(mesh) = self.mesh.get() else {
                    return Err(format!("{home} is unreachable"));
                };
                let owner = owner_key(&self.node_id, owner);
                return mesh.command(&home, &owner, body).await;
            }
        }
        self.apply_here(role, owner, body).await
    }

    /// Applies a request on this node, without routing it: for this node's clients, and for
    /// commands a peer routed here.
    pub async fn apply_here(
        &self,
        role: ClientRole,
        owner: &str,
        body: Request,
    ) -> Result<String, String> {
        let mut st = self.state.lock().await;
        let done = st.handle(role, owner, body)?;
        st.persist(&done.events, done.correction.as_ref(), &done.dropped_alerts);
        for mut event in done.events {
            if let Event::Link(status) = &mut event {
                status.queued = self.queued.load(Ordering::Relaxed);
            }
            // No receivers is fine.
            let _ = self.events.send(Arc::new(event));
        }
        for body in std::mem::take(&mut st.outbound) {
            let _ = self.replicate.send(Arc::new(body));
        }
        Ok(done.id)
    }

    /// Applies what a peer sent: something it owns. Refused quietly if it doesn't own it or it
    /// is older than what this node holds; peers resend everything current when they reconnect.
    pub async fn apply_peer(&self, origin: &str, body: PeerBody) {
        let mut st = self.state.lock().await;
        let done = match st.handle_peer(origin, body) {
            Ok(done) => done,
            Err(why) => {
                tracing::debug!(peer = %origin, why, "peer update refused");
                return;
            }
        };
        st.persist(&done.events, done.correction.as_ref(), &done.dropped_alerts);
        for event in done.events {
            let _ = self.events.send(Arc::new(event));
        }
    }

    /// Everything this node owns, as it would send it: what a peer that just came up is sent.
    pub async fn owned(&self) -> Vec<PeerBody> {
        let st = self.state.lock().await;
        let mut out = Vec::new();
        for (owner, entity) in st.store.all_published() {
            if is_local(&self.node_id, owner) {
                out.push(PeerBody::Entity(PeerEntity {
                    owner: owner_key(&self.node_id, owner),
                    entity: Some(entity.clone()),
                }));
            }
        }
        for task in st.tasks.all() {
            if st.task_home(&self.node_id, &task).is_none() {
                out.push(PeerBody::Task(task));
            }
        }
        for (entity_id, field_path, value, by) in st.store.all_corrections() {
            if by.source_node_id == self.node_id {
                out.push(PeerBody::Correction(PeerCorrection {
                    entity_id,
                    field_path,
                    value: Some(value),
                    provenance: Some(by),
                }));
            }
        }
        for alert in st.alerts.all() {
            if !st.homes.contains_key(&alert.alert_id) {
                out.push(PeerBody::Alert(alert));
            }
        }
        out
    }

    /// Records a peer coming up or going down and tells subscribers.
    pub async fn peer_changed(&self, node_id: &str, role: &str, up: bool) {
        let mut st = self.state.lock().await;
        st.peers.insert(node_id.to_string(), (role.to_string(), up));
        let _ = self.events.send(Arc::new(Event::Peer {
            node_id: node_id.to_string(),
            role: role.to_string(),
            up,
        }));
    }

    /// The link as subscribers see it.
    pub fn link_status(&self, st: &State) -> LinkStatus {
        LinkStatus {
            impairment: Some(st.link),
            queued: self.queued.load(Ordering::Relaxed),
        }
    }

    /// Notes how much is waiting to go out, telling subscribers if it changed.
    pub async fn set_queued(&self, n: u32) {
        if self.queued.swap(n, Ordering::Relaxed) == n {
            return;
        }
        let st = self.state.lock().await;
        let _ = self
            .events
            .send(Arc::new(Event::Link(self.link_status(&st))));
    }

    /// Wall time in milliseconds, for expiry.
    pub fn now_ms() -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(0)
    }
}

impl State {
    fn handle(&mut self, role: ClientRole, owner: &str, body: Request) -> Result<Outcome, String> {
        let operator = role == ClientRole::Operator;
        let denied = || "not allowed for this role".to_string();
        match body {
            Request::PublishEntity(p) => {
                let entity = p.entity.ok_or("no entity")?;
                let template = entity.ontology.as_ref().map(|o| o.template());
                if operator && template != Some(Template::Geo) {
                    return Err(denied());
                }
                if let Some(t) = entity
                    .provenance
                    .as_ref()
                    .and_then(|p| p.source_update_time.as_ref())
                {
                    self.clock.observe(t);
                }
                let id = entity.entity_id.clone();
                let now = self.clock.now();
                let change = self
                    .store
                    .publish(owner, entity, now)
                    .map_err(|e| e.to_string())?;
                self.share_entity(owner, &change);
                Ok(Outcome::new(id, vec![Event::Entity(change)]))
            }
            Request::DeleteEntity(d) => {
                let change = self
                    .store
                    .delete(owner, &d.entity_id)
                    .map_err(|e| e.to_string())?;
                self.share_entity(owner, &change);
                Ok(Outcome::new(d.entity_id, vec![Event::Entity(change)]))
            }
            Request::OverrideEntity(o) => {
                if !operator {
                    return Err(denied());
                }
                let value = o.value.ok_or("no value")?;
                let by = provenance(&mut self.clock, owner);
                let change = self
                    .store
                    .override_field(&o.entity_id, &o.field_path, value.clone(), by.clone())
                    .map_err(|e| e.to_string())?;
                let mut done = Outcome::new(o.entity_id.clone(), vec![Event::Entity(change)]);
                self.outbound.push(PeerBody::Correction(PeerCorrection {
                    entity_id: o.entity_id.clone(),
                    field_path: o.field_path.clone(),
                    value: Some(value.clone()),
                    provenance: Some(by.clone()),
                }));
                done.correction = Some((o.entity_id, o.field_path, value, by));
                Ok(done)
            }
            Request::CreateTask(c) => {
                if !operator {
                    return Err(denied());
                }
                let spec = c.spec.ok_or("no order")?;
                let by = provenance(&mut self.clock, owner);
                let changes = self
                    .tasks
                    .create(&c.assignee_id, spec, by)
                    .map_err(|e| e.to_string())?;
                self.share_tasks(changes.iter().map(|c| &c.task));
                let id = changes
                    .last()
                    .map(|c| c.task.task_id.clone())
                    .unwrap_or_default();
                Ok(Outcome::new(
                    id,
                    changes.into_iter().map(Event::Task).collect(),
                ))
            }
            Request::CancelTask(c) => {
                if !operator {
                    return Err(denied());
                }
                let change = self.tasks.cancel(&c.task_id).map_err(|e| e.to_string())?;
                self.share_tasks([&change.task]);
                Ok(Outcome::new(c.task_id, vec![Event::Task(change)]))
            }
            Request::UpdateTask(u) => {
                if operator {
                    return Err(denied());
                }
                let task = u.task.ok_or("no task")?;
                let changes = self.tasks.update(task).map_err(|e| e.to_string())?;
                self.share_tasks(changes.iter().map(|c| &c.task));
                // The task the agent reported on, or the one the node named for it, is last.
                let id = changes
                    .last()
                    .map(|c| c.task.task_id.clone())
                    .unwrap_or_default();
                Ok(Outcome::new(
                    id,
                    changes.into_iter().map(Event::Task).collect(),
                ))
            }
            Request::PublishAlert(p) => {
                if operator {
                    return Err(denied());
                }
                let alert = p.alert.ok_or("no alert")?;
                let (alert, created) = self.alerts.publish(alert);
                let id = alert.alert_id.clone();
                self.outbound.push(PeerBody::Alert(alert.clone()));
                let mut done = Outcome::new(id, vec![Event::Alert { alert, created }]);
                done.dropped_alerts = self.alerts.drain_dropped();
                Ok(done)
            }
            Request::AcknowledgeAlert(a) => {
                if !operator {
                    return Err(denied());
                }
                let alert = self.alerts.acknowledge(&a.alert_id)?;
                self.outbound.push(PeerBody::Alert(alert.clone()));
                let event = Event::Alert {
                    alert,
                    created: false,
                };
                Ok(Outcome::new(a.alert_id, vec![event]))
            }
            Request::SetLinkImpairment(s) => {
                if !operator {
                    return Err(denied());
                }
                let link = s.impairment.unwrap_or_default();
                self.link = link;
                self.outbound.push(PeerBody::Impairment(link));
                let status = LinkStatus {
                    impairment: Some(link),
                    queued: 0,
                };
                Ok(Outcome::new("", vec![Event::Link(status)]))
            }
            Request::Hello(_) | Request::Subscribe(_) => Err("not a request".into()),
        }
    }

    /// Queues an entity change made by a client of this node for the mesh: the entity as
    /// published, without corrections, or a delete.
    fn share_entity(&mut self, owner: &str, change: &store::Change) {
        let id = &change.entity.entity_id;
        let owner = owner_key(self.clock.node_id(), owner);
        let body = match self.store.published(id) {
            Some((_, raw)) if change.kind != ChangeKind::Deleted => PeerBody::Entity(PeerEntity {
                owner,
                entity: Some(raw.clone()),
            }),
            _ => PeerBody::Delete(PeerDelete {
                owner,
                entity_id: id.clone(),
            }),
        };
        self.outbound.push(body);
    }

    fn share_tasks<'a>(&mut self, tasks: impl IntoIterator<Item = &'a crate::pb::Task>) {
        self.outbound
            .extend(tasks.into_iter().map(|t| PeerBody::Task(t.clone())));
    }

    /// The node an entity's owner is a client of, if it isn't this one.
    fn entity_home(&self, node_id: &str, entity_id: &str) -> Option<String> {
        let (owner, _) = self.store.published(entity_id)?;
        if is_local(node_id, owner) {
            return None;
        }
        owner.split('/').next().map(str::to_string)
    }

    /// The node that owns a task, if it isn't this one: where it came from, or else the node
    /// whose client owns its assignee.
    fn task_home(&self, node_id: &str, task: &crate::pb::Task) -> Option<String> {
        if let Some(home) = self.homes.get(&task.task_id) {
            return Some(home.clone());
        }
        self.entity_home(node_id, &task.assignee_id)
    }

    /// Where a request must be carried out, if not on this node.
    fn home_of(&self, node_id: &str, body: &Request) -> Option<String> {
        match body {
            Request::CreateTask(c) => self.entity_home(node_id, &c.assignee_id),
            Request::CancelTask(c) => {
                let task = self.tasks.get(&c.task_id)?;
                self.task_home(node_id, task)
            }
            Request::AcknowledgeAlert(a) => self.homes.get(&a.alert_id).cloned(),
            _ => None,
        }
    }

    fn handle_peer(&mut self, origin: &str, body: PeerBody) -> Result<Outcome, &'static str> {
        let owns = |owner: &str| {
            owner
                .strip_prefix(origin)
                .is_some_and(|r| r.starts_with('/'))
        };
        match body {
            PeerBody::Entity(p) => {
                let entity = p.entity.ok_or("no entity")?;
                if !owns(&p.owner) {
                    return Err("not the owner");
                }
                if let Some(t) = entity
                    .provenance
                    .as_ref()
                    .and_then(|p| p.source_update_time.as_ref())
                {
                    self.clock.observe(t);
                }
                let id = entity.entity_id.clone();
                let now = self.clock.now();
                let change = self
                    .store
                    .publish(&p.owner, entity, now)
                    .map_err(|_| "refused by the store")?;
                Ok(Outcome::new(id, vec![Event::Entity(change)]))
            }
            PeerBody::Delete(d) => {
                if !owns(&d.owner) {
                    return Err("not the owner");
                }
                let change = self
                    .store
                    .delete(&d.owner, &d.entity_id)
                    .map_err(|_| "refused by the store")?;
                Ok(Outcome::new(d.entity_id, vec![Event::Entity(change)]))
            }
            PeerBody::Task(task) => {
                let id = task.task_id.clone();
                let change = self.tasks.mirror(task).ok_or("not newer")?;
                self.homes.insert(id.clone(), origin.to_string());
                Ok(Outcome::new(id, vec![Event::Task(change)]))
            }
            PeerBody::Correction(c) => {
                let value = c.value.ok_or("no value")?;
                let by = c.provenance.ok_or("no provenance")?;
                if by.source_node_id != origin {
                    return Err("not the origin's correction");
                }
                if let Some(t) = &by.source_update_time {
                    self.clock.observe(t);
                }
                let change = self
                    .store
                    .merge_correction(&c.entity_id, &c.field_path, value.clone(), by.clone())
                    .map_err(|_| "refused by the store")?;
                let mut done = Outcome::new(
                    c.entity_id.clone(),
                    change.into_iter().map(Event::Entity).collect(),
                );
                done.correction = Some((c.entity_id, c.field_path, value, by));
                Ok(done)
            }
            PeerBody::Alert(alert) => {
                let id = alert.alert_id.clone();
                self.homes.insert(id.clone(), origin.to_string());
                let (alert, created) = self.alerts.publish(alert);
                let mut done = Outcome::new(id, vec![Event::Alert { alert, created }]);
                done.dropped_alerts = self.alerts.drain_dropped();
                Ok(done)
            }
            PeerBody::Impairment(link) => {
                self.link = link;
                let status = LinkStatus {
                    impairment: Some(link),
                    queued: 0,
                };
                Ok(Outcome::new("", vec![Event::Link(status)]))
            }
            PeerBody::Presence(_) => Err("not a record"),
        }
    }

    /// Writes what `events` changed, in one transaction. A write that fails is logged, not
    /// fatal: the live picture matters more than one lost row.
    fn persist(
        &mut self,
        events: &[Event],
        correction: Option<&Correction>,
        dropped_alerts: &[String],
    ) {
        let State {
            clock,
            store,
            tasks,
            db,
            ..
        } = self;
        let result = db.batch(|w| {
            for event in events {
                match event {
                    Event::Entity(c) if c.kind == ChangeKind::Deleted => {
                        w.delete_entity(&c.entity.entity_id)?;
                    }
                    Event::Entity(c) => {
                        w.index_area(&c.entity)?;
                        if let Some((owner, raw)) = store.published(&c.entity.entity_id)
                            && raw.no_expiry
                        {
                            w.put_entity(owner, raw)?;
                        }
                    }
                    Event::Task(c) => w.put_task(&c.task)?,
                    Event::Alert { alert, .. } => w.put_alert(alert)?,
                    Event::Peer { .. } | Event::Link(_) => {}
                }
            }
            for id in dropped_alerts {
                w.delete_alert(id)?;
            }
            if let Some((id, path, value, by)) = correction {
                w.put_correction(id, path, value, by)?;
            }
            if events.iter().any(|e| matches!(e, Event::Task(_))) {
                w.set_issued(tasks.issued())?;
            }
            w.set_clock(&clock.last())
        });
        if let Err(e) = result {
            tracing::error!(error = %e, "could not write to the database");
        }
    }
}

/// Whether `owner` is a client of this node. Owners without a node prefix predate the mesh and
/// are local too.
pub fn is_local(node_id: &str, owner: &str) -> bool {
    !owner.contains('/')
        || owner
            .strip_prefix(node_id)
            .is_some_and(|r| r.starts_with('/'))
}

/// The owner as the mesh knows it: "<node>/<client>".
fn owner_key(node_id: &str, owner: &str) -> String {
    match owner.contains('/') {
        true => owner.to_string(),
        false => format!("{node_id}/{owner}"),
    }
}

fn provenance(clock: &mut Clock, owner: &str) -> Provenance {
    Provenance {
        source_node_id: clock.node_id().to_string(),
        integration_name: owner.to_string(),
        source_update_time: Some(clock.now()),
        ..Default::default()
    }
}

/// Removes expired entities once a second and announces each as deleted.
pub fn spawn_expiry(node: Arc<Node>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            tick.tick().await;
            let mut st = node.state.lock().await;
            let events: Vec<Event> = st
                .store
                .expire(Node::now_ms())
                .into_iter()
                .map(Event::Entity)
                .collect();
            if events.is_empty() {
                continue;
            }
            st.persist(&events, None, &[]);
            for event in events {
                let _ = node.events.send(Arc::new(event));
            }
        }
    });
}

/// How long an asset may go without a publish before the node calls its link offline.
pub const LINK_TIMEOUT: Duration = Duration::from_secs(60);

/// Marks assets offline when they have been silent for `timeout`. The schema says the connection
/// status is the receiving node's to set, not the asset's; the owner's next publish puts it back.
pub fn spawn_link_watch(node: Arc<Node>, timeout: Duration) {
    tokio::spawn(async move {
        let every = (timeout / 2).clamp(Duration::from_millis(50), Duration::from_secs(1));
        let mut tick = tokio::time::interval(every);
        loop {
            tick.tick().await;
            let cutoff = (Node::now_ms() - timeout.as_millis() as i64).max(0) as u64;
            let mut st = node.state.lock().await;
            for id in st.store.silent_assets(cutoff) {
                if let Some(change) = st.store.set_connection(&id, ConnectionStatus::Offline) {
                    let _ = node.events.send(Arc::new(Event::Entity(change)));
                }
            }
        }
    });
}
