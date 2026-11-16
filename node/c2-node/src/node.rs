//! The node's shared state and its event bus.
//!
//! Every mutation takes the lock, changes the state and sends its events while still holding the
//! lock. A subscriber takes the lock, reads the snapshot and subscribes to the bus before
//! releasing it, so between its snapshot and the live events there is no gap and no duplicate.

use std::collections::BTreeMap;
use std::collections::HashMap;
use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::sync::{Mutex, broadcast};

use crate::alerts::Alerts;
use crate::backoff::Backoff;
use crate::capable;
use crate::db::Db;
use crate::history::Recorder;
use crate::hlc::Clock;
use crate::mesh::Mesh;
use crate::pb::{
    Alert, ClientRole, ConnectionStatus, CreateTask, DeliveryState, Entity, HistoryReply, Hlc,
    LeftOut, LinkImpairment, LinkStatus, NodeLink, PeerCorrection, PeerDelete, PeerEntity,
    PresetDoc, Provenance, Query, QueryHistory, QueryReply, RecordKind, RuleDoc, SignedRevocations, Task,
    TaskErrorCode, TaskStatus, TeamDoc, Template, ZoneDoc, client_message::Body as Request,
    peer_message::Body as PeerBody, task_spec,
};
use crate::presets::{self, Presets};
use crate::route;
use crate::rules::{self, Rules};
use crate::store::{self, ChangeKind, Store};
use crate::tasks::{self, Tasks};
use crate::team_orders;
use crate::teams::{self, Teams};
use crate::zones::{self, Zones};

/// How far a client may fall behind before it is cut off and must resubscribe.
pub const EVENT_CAPACITY: usize = 4096;

/// An asset heard from within this long has a new order at once; any other waits for it.
const IN_CONTACT_MS: i64 = 5_000;

/// Between a node's id and a number: the id of an order it holds for an unreachable node.
const HELD: char = '~';

/// Why a request for another node failed without reaching it.
pub fn unreachable(home: &str) -> String {
    format!("{home} is unreachable")
}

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
        info: PeerInfo,
    },
    /// The link's impairment or queue changed.
    Link(LinkStatus),
    /// An operator's ask, for the node's agent.
    AgentRequest(crate::pb::AgentRequest),
    /// A step of a conversation, for the asker's clients.
    AgentEvent(crate::pb::AgentEvent),
    /// An agent took or left this node's seat.
    AgentPresence(crate::pb::AgentPresence),
    /// The asker's decision on one of the agent's proposals, for the agent.
    AgentDecision(crate::pb::AgentDecision),
    /// An operator's jobs as they now stand, for the asker's clients.
    AgentJobs(crate::pb::AgentJobs),
    /// An operator steering their jobs, for the agent.
    AgentSteer(crate::pb::AgentSteer),
}

/// The agent serving this node: who it is connected as, and its model.
#[derive(Clone, Debug)]
pub struct AgentSeat {
    pub owner: String,
    pub model: String,
    /// What its model is qualified to do, as the agent says, and the line saying why.
    pub authority: crate::pb::AgentAuthority,
    pub qualification: String,
    /// Its score on its card; zero without one.
    pub score: u32,
    pub total: u32,
    /// The last word on each asker's jobs, by asker: for a client that connects after it was said.
    /// Gone with the agent, which says them again when it comes back.
    pub jobs: HashMap<String, crate::pb::AgentJobs>,
}

/// What an agent is doing, in one line, from its jobs: "Idle", "1 job: Orbit AO", "3 jobs".
fn doing(seat: &AgentSeat) -> String {
    let jobs: Vec<&crate::pb::AgentJob> = seat.jobs.values().flat_map(|j| &j.jobs).collect();
    match jobs.as_slice() {
        [] => "Idle".into(),
        [one] => {
            let what = if one.purpose.is_empty() {
                &one.ask
            } else {
                &one.purpose
            };
            let line: String = what
                .lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(48)
                .collect();
            format!("1 job: {line}")
        }
        many => format!("{} jobs", many.len()),
    }
}

/// The mode an ask or a steer reaches the agent with: an agent qualified only to propose puts every
/// change to the operator, whatever mode they picked. (A Look agent's changes are refused outright.)
fn held_mode(authority: crate::pb::AgentAuthority, mode: i32) -> i32 {
    match authority {
        crate::pb::AgentAuthority::Act => mode,
        _ => crate::pb::AgentMode::Each as i32,
    }
}

/// What an order is aimed at: the track or zone it names (`aimed`), or its point.
fn target<'a>(spec: &'a crate::pb::TaskSpec, aimed: Option<&'a Entity>) -> capable::Target<'a> {
    match (aimed, team_orders::type_of(spec)) {
        (Some(e), crate::pb::TaskType::Search) => capable::Target::Zone(e),
        (Some(e), _) => capable::Target::Track(e),
        (None, _) => {
            team_orders::point_of(spec).map_or(capable::Target::None, capable::Target::Point)
        }
    }
}

/// An order to a team, split: the team's name, the shares and who was left out, and the members' callsigns.
struct TeamPlan {
    team: String,
    split: team_orders::Split,
    names: HashMap<String, String>,
}

pub struct State {
    pub clock: Clock,
    pub store: Store,
    pub tasks: Tasks,
    pub alerts: Alerts,
    /// Where accepted changes are kept. `:memory:` for a node that forgets on restart.
    pub db: Db,
    /// Other nodes in the mesh by id.
    pub peers: BTreeMap<String, PeerInfo>,
    /// What this node's own writes owe the mesh, drained after each one.
    outbound: Vec<PeerBody>,
    /// The node each task or alert received from a peer came from: where requests about it go.
    homes: HashMap<String, String>,
    /// The test harness's setting for the mesh link, for every node.
    pub link: LinkImpairment,
    /// Settings for single nodes, overriding `link` for them.
    pub node_links: BTreeMap<String, LinkImpairment>,
    /// Every zone, as a doc any operator may edit. The store holds each standing one as an entity.
    pub zones: Zones,
    /// Every team, collaborative like zones. The store holds each standing one as an entity.
    pub teams: Teams,
    /// Every rule, collaborative like zones, and which tracks each has fired for.
    pub rules: Rules,
    /// Every saved route preset, collaborative like zones.
    pub presets: Presets,
    /// Each vehicle's performance model: the vehicles folder's files over the built-in placeholders.
    pub vehicles: c2_route::perf::Library,
    /// Each vehicle's performance tables (ROUTE_PLANNING_PLAN step 2.2), worked out off the async runtime at start
    /// and kept on disk by the model's hash; empty until they are.
    pub tables: std::collections::BTreeMap<String, std::sync::Arc<c2_route::perf::tables::Tables>>,
    /// Each of this node's assets' flight now, logged for the refit (ROUTE_PLANNING_PLAN step 2.3).
    pub fits: crate::fits::Logs,
    /// What this node needs to know about; `None` for everything.
    pub scope: Option<Scope>,
    /// For each record held for another node, by (kind, id): the sealed message its owner sent
    /// it in. Passing a record on means passing on this, so the owner's signature goes with it.
    pub seals: HashMap<(i32, String), Vec<u8>>,
    /// The CA's newest revocation list taken up, checked when it was. The mesh enforces it.
    pub revocations: Option<SignedRevocations>,
    /// The flight controller this node flies one of its assets through, if it has one.
    pub mcu: Option<crate::mcu::Mcu>,
    /// For each order held for a node out of reach, when to send it again.
    resends: HashMap<String, Backoff>,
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
    /// A zone that changed, to store.
    zone: Option<ZoneDoc>,
    /// A team that changed, to store.
    team: Option<TeamDoc>,
    /// A rule that changed, to store.
    rule: Option<RuleDoc>,
    /// A saved route preset that changed, to store.
    preset: Option<PresetDoc>,
}

impl Outcome {
    fn new(id: impl Into<String>, events: Vec<Event>) -> Outcome {
        Outcome {
            id: id.into(),
            events,
            correction: None,
            dropped_alerts: Vec::new(),
            zone: None,
            team: None,
            rule: None,
            preset: None,
        }
    }
}

/// What a client is told when no history can be had: no gateway is reachable, or it failed.
pub const NO_HISTORY: &str = "History unavailable";

pub struct Node {
    pub node_id: String,
    pub state: Mutex<State>,
    pub events: broadcast::Sender<Arc<Event>>,
    /// This node's own writes, for the mesh to send to its peers. Never what peers sent it.
    pub replicate: broadcast::Sender<Arc<PeerBody>>,
    /// Set once the mesh is up; requests about what other nodes own go through it.
    pub mesh: OnceLock<Arc<Mesh>>,
    /// A gateway's history, once it is recording; other nodes ask a gateway instead.
    pub history: OnceLock<Arc<std::sync::Mutex<Recorder>>>,
    /// Messages waiting to go out to the mesh, the position interval and the oldest position's
    /// wait, as the mesh last reported.
    pub queued: AtomicU32,
    pub position_interval_ms: AtomicU32,
    pub oldest_queued_ms: AtomicU32,
    /// Records asked of peers and not yet arrived.
    pub syncing: AtomicU32,
    /// Peer messages the mesh has dropped as malformed, oversized or forged.
    pub rejected: AtomicU32,
    /// Events a bridge has dropped: malformed, oversized, or nothing it takes.
    pub bridge_rejected: AtomicU32,
    /// The agent serving this node, if one is connected: one at a time.
    pub agent: std::sync::Mutex<Option<AgentSeat>>,
    /// This node's role, as its certificate gives it; set once the mesh is up.
    pub role: OnceLock<String>,
    /// This node's key and certificate, set once the mesh is up: what it signs editions with (CRITICAL_DATA_PLAN.md
    /// step 2).
    pub identity: OnceLock<crate::pki::Identity>,
    /// Objects of versioned sources whose bytes were hashed since the node started (CRITICAL_DATA_PLAN.md step 3).
    pub verified: std::sync::Mutex<std::collections::HashSet<String>>,
    /// Editions' sheets read, by object id: which parts each names.
    pub sheets: std::sync::Mutex<HashMap<String, Arc<crate::pb::SheetList>>>,
    /// What the held-data checks found (`scrub`).
    pub scrub: std::sync::Mutex<crate::scrub::Tally>,
    /// Each versioned source's edition in force here, as the on-board pass chose it (CRITICAL_DATA_PLAN.md step 4).
    pub in_force: std::sync::Mutex<HashMap<String, crate::pb::Edition>>,
    /// Sources this node has said are old or out of date, so each is said once.
    pub said_old: std::sync::Mutex<std::collections::HashSet<String>>,
    /// What this node has taken in from peers (MESH_DATA_PLAN.md step 2).
    pub received: crate::pieces::Received,
    /// Sources this node has raised too few copies for, with what it said (MESH_DATA_PLAN.md step 5).
    pub said_few: std::sync::Mutex<HashMap<String, String>>,
    /// Sources this node has raised different data for (MESH_DATA_PLAN.md step 6).
    pub said_different: std::sync::Mutex<std::collections::HashSet<String>>,
    /// On the planner process: the node's database, read-only, where the objects it plans with are held
    /// (PLANNER_PROCESS_PLAN.md).
    pub objects_from: OnceLock<std::sync::Mutex<crate::db::Db>>,
    /// The folder holding its database, whose disk it announces (MESH_DATA_PLAN.md step 4).
    data_dir: OnceLock<std::path::PathBuf>,
    /// Objects on their way, one fetch each: a second asker waits for the first.
    pub loading: std::sync::Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// What the on-board pass wants loaded and isn't held, in order, by (object, source, size where known); and the
    /// loader's wake.
    pub load_list: std::sync::Mutex<Vec<(String, String, u64)>>,
    pub load_wake: tokio::sync::Notify,
    /// When a read on demand last ran out of time, or a transfer last went on longer than one may wait: for
    /// `pieces::TOO_SLOW` after it, reads on demand take only what is held, as the link can't bring an object in time.
    pub too_slow: std::sync::Mutex<Option<std::time::Instant>>,
    /// The agents serving peers, as their presence last said, by node (NODE_AGENT_PLAN step 2).
    pub peer_agents: std::sync::Mutex<BTreeMap<String, crate::pb::AgentPresence>>,
    /// The last word from another node's agent on an asker's jobs here, by (that node, asker).
    pub remote_jobs: std::sync::Mutex<HashMap<(String, String), crate::pb::AgentJobs>>,
    /// Jobs for this node's assets handed to its agent and not yet ended (NODE_AGENT_PLAN step 4). Not kept:
    /// after a restart they are handed over again, and the agent, which keeps its jobs, carries them on.
    pub jobs_running: std::sync::Mutex<HashSet<String>>,
    /// Since when each team's job has had no lead this node can hear, by the team's job id (NODE_AGENT_PLAN step 6).
    pub lead_lost: std::sync::Mutex<HashMap<String, i64>>,
    /// The last order id this node made, as its millisecond: each new one is later than the last.
    last_order_ms: std::sync::atomic::AtomicI64,
    /// Itself, for work that outlives a borrow of it (`onboard::held_ground`'s squares, read when first needed).
    me: std::sync::Weak<Node>,
}

impl Node {
    /// The node, shared: for work that runs on after the call that started it.
    pub fn shared(&self) -> Option<Arc<Node>> {
        self.me.upgrade()
    }

    /// A node that keeps nothing across restarts.
    pub fn new(node_id: impl Into<String>) -> Arc<Node> {
        Node::open(node_id, ":memory:").expect("an in-memory database opens")
    }

    /// A node backed by the database at `path`, restoring what it holds: zones, corrections,
    /// tasks, alerts, the task counter and the clock. `:memory:` gives a throwaway database.
    pub fn open(node_id: impl Into<String>, path: impl AsRef<Path>) -> rusqlite::Result<Arc<Node>> {
        let node_id = node_id.into();
        let mut db = Db::open(path.as_ref())?;
        let kept = db.load()?;

        let mut clock = Clock::new(node_id.clone());
        if let Some(last) = &kept.clock {
            clock.restore(last);
        }
        tracing::info!(
            zones = kept.zones.len(),
            corrections = kept.corrections.len(),
            tasks = kept.tasks.len(),
            alerts = kept.alerts.len(),
            "restored from the database"
        );
        // Before the mesh, owners were the client's name alone; they are "<node>/<client>" now.
        let mut entities: Vec<(String, Entity)> = kept
            .entities
            .into_iter()
            .map(|(owner, e)| match owner.contains('/') {
                true => (owner, e),
                false => (format!("{node_id}/{owner}"), e),
            })
            .collect();
        entities.extend(
            kept.zones
                .iter()
                .filter(|z| zones::is_live(z))
                .map(|z| (ZONE_OWNER.to_string(), zones::entity(z))),
        );
        entities.extend(
            kept.teams
                .iter()
                .filter(|t| teams::is_live(t))
                .map(|t| (TEAM_OWNER.to_string(), teams::entity(t))),
        );
        entities.extend(
            kept.rules
                .iter()
                .filter(|r| rules::is_live(r))
                .map(|r| (RULE_OWNER.to_string(), rules::entity(r))),
        );
        entities.extend(
            kept.presets
                .iter()
                .filter(|p| presets::is_live(p))
                .map(|p| (PRESET_OWNER.to_string(), presets::entity(p))),
        );
        let fired = db.meta(RULES_FIRED)?.unwrap_or_default();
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
            node_links: BTreeMap::new(),
            zones: Zones::restore(kept.zones),
            teams: Teams::restore(kept.teams),
            rules: Rules::restore(kept.rules, &fired),
            presets: Presets::restore(kept.presets),
            vehicles: c2_route::perf::Library::builtin(),
            tables: Default::default(),
            fits: Default::default(),
            scope: None,
            seals: kept.seals.into_iter().collect(),
            revocations: kept.revocations,
            mcu: None,
            resends: HashMap::new(),
        };
        let node = Node::with_state(node_id, state);
        let dir = path.as_ref().parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let _ = node.data_dir.set(dir.to_path_buf());
        Ok(node)
    }

    fn with_state(node_id: String, state: State) -> Arc<Node> {
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let (replicate, _) = broadcast::channel(EVENT_CAPACITY);
        Arc::new_cyclic(|me| Node {
            me: me.clone(),
            node_id,
            state: Mutex::new(state),
            events,
            replicate,
            mesh: OnceLock::new(),
            history: OnceLock::new(),
            queued: AtomicU32::new(0),
            position_interval_ms: AtomicU32::new(0),
            oldest_queued_ms: AtomicU32::new(0),
            syncing: AtomicU32::new(0),
            rejected: AtomicU32::new(0),
            bridge_rejected: AtomicU32::new(0),
            agent: std::sync::Mutex::new(None),
            role: OnceLock::new(),
            identity: OnceLock::new(),
            verified: Default::default(),
            sheets: Default::default(),
            scrub: Default::default(),
            in_force: Default::default(),
            said_old: Default::default(),
            received: Default::default(),
            said_few: Default::default(),
            said_different: Default::default(),
            objects_from: OnceLock::new(),
            data_dir: OnceLock::new(),
            loading: Default::default(),
            load_list: Default::default(),
            load_wake: Default::default(),
            too_slow: Default::default(),
            peer_agents: std::sync::Mutex::new(BTreeMap::new()),
            remote_jobs: std::sync::Mutex::new(HashMap::new()),
            jobs_running: std::sync::Mutex::new(HashSet::new()),
            lead_lost: std::sync::Mutex::new(HashMap::new()),
            last_order_ms: std::sync::atomic::AtomicI64::new(0),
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
        // An agent's changes go through `agent_change`, for an operator; never straight in.
        if role == ClientRole::Agent {
            return Err("An agent changes things only for an operator".into());
        }
        if let Request::PutObject(p) = &body {
            return self.put_object(&p.data, &p.content_type).await;
        }
        if let Request::WeatherView(v) = &body {
            if role != ClientRole::Operator {
                return Err("only an operator's view fetches weather".into());
            }
            return crate::weather::view::take(self, owner, &v.boxes).await;
        }
        if let Request::PublishRevocations(p) = &body {
            if role != ClientRole::Operator {
                return Err("only operators may publish revocations".into());
            }
            let Some(mesh) = self.mesh.get() else {
                return Err("not on a mesh".into());
            };
            let signed = p.revocations.clone().ok_or("no revocation list")?;
            return mesh.adopt(signed).await.map(|serial| serial.to_string());
        }
        if role == ClientRole::Operator {
            let home = self.state.lock().await.home_of(&self.node_id, &body);
            if let Some(home) = home {
                let Some(mesh) = self.mesh.get() else {
                    return Err(unreachable(&home));
                };
                // An order is named here before it goes, so if its answer is lost and it is held
                // and resent, the asset's node knows it already has it: given once, not twice.
                let mut body = body;
                if let Request::CreateTask(c) = &mut body
                    && c.task_id.is_empty()
                {
                    c.task_id = self.order_id();
                }
                // An order that can't get through now is held here and resent, not refused.
                let order = match &body {
                    Request::CreateTask(c) => Some(c.clone()),
                    _ => None,
                };
                let result = mesh
                    .command(&home, &owner_key(&self.node_id, owner), body)
                    .await;
                return match (result, order) {
                    (Err(why), Some(order)) if why == unreachable(&home) => {
                        self.hold_order(owner, order).await
                    }
                    (result, _) => result,
                };
            }
        }
        self.apply_here(role, owner, body).await
    }

    /// An order from a client: to an asset, as `apply`, or to a team, split between its members
    /// (`team_orders`) and given as one share each. Answers with the order's id (for a team, the
    /// team order's, which every share carries) and the members left out, with why.
    pub async fn order(
        &self,
        role: ClientRole,
        owner: &str,
        c: CreateTask,
    ) -> Result<(String, Vec<LeftOut>), String> {
        // Said once for the order, not once for each member it would have gone to.
        if c.start_time
            .as_ref()
            .is_some_and(|s| tasks::ms(s) > Node::now_ms() + tasks::MAX_AHEAD_MS)
        {
            return Err("More than 7 days ahead".into());
        }
        let mut c = c;
        if c.spec.as_ref().and_then(crate::jobs::of_spec).is_some() {
            let st = self.state.lock().await;
            if let Some(share) = self.team_job(&st, &c)? {
                c = share;
            }
            if let Some(why) = self.job_refusal(&st, &c) {
                return Err(why);
            }
        }
        let plan = match role {
            ClientRole::Operator => {
                let st = self.state.lock().await;
                // An asset that can't take it is told so here, as a team's member would be.
                if let Some(why) = st.refusal(&c) {
                    return Err(why);
                }
                st.team_split(&c)?
            }
            _ => None,
        };
        let Some(plan) = plan else {
            return self
                .apply(role, owner, Request::CreateTask(c))
                .await
                .map(|id| (id, Vec::new()));
        };
        let parent = format!("team-{}-{}", self.node_id, Node::now_ms());
        let mut left = plan.split.left;
        let mut given = 0;
        for (asset_id, spec) in plan.split.shares {
            let share = CreateTask {
                assignee_id: asset_id.clone(),
                spec: Some(spec),
                task_id: String::new(),
                parent_task_id: parent.clone(),
                team_id: c.assignee_id.clone(),
                ..c.clone()
            };
            match self.apply(role, owner, Request::CreateTask(share)).await {
                Ok(_) => given += 1,
                Err(why) => left.push(LeftOut { asset_id, why }),
            }
        }
        if given == 0 {
            let name = |id: &str| {
                plan.names
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| id.to_string())
            };
            let who: Vec<String> = left
                .iter()
                .map(|l| format!("{} ({})", name(&l.asset_id), l.why))
                .collect();
            return Err(format!(
                "No one in {} can take this order: {}",
                plan.team,
                who.join(", ")
            ));
        }
        Ok((parent, left))
    }

    /// Moves an order for later to new times, keeping its number. Naming a team's order moves every
    /// share of it that hasn't started, each on its own node; refused, saying why, only if none moved.
    pub async fn reschedule(
        &self,
        role: ClientRole,
        owner: &str,
        r: crate::pb::RescheduleTask,
    ) -> Result<String, String> {
        let shares: Vec<String> = {
            let st = self.state.lock().await;
            match st.tasks.get(&r.task_id) {
                Some(_) => Vec::new(),
                None => st
                    .tasks
                    .all()
                    .into_iter()
                    .filter(|t| t.parent_task_id == r.task_id && !tasks::is_terminal(t.status()))
                    .map(|t| t.task_id)
                    .collect(),
            }
        };
        if shares.is_empty() {
            return self.apply(role, owner, Request::RescheduleTask(r)).await;
        }
        let mut moved = 0;
        let mut why = String::new();
        for task_id in shares {
            let one = crate::pb::RescheduleTask {
                task_id,
                ..r.clone()
            };
            match self.apply(role, owner, Request::RescheduleTask(one)).await {
                Ok(_) => moved += 1,
                Err(e) if why.is_empty() => why = e,
                Err(_) => {}
            }
        }
        if moved == 0 {
            return Err(why);
        }
        Ok(r.task_id)
    }

    /// Answers a question for the node's judgement: who can take an order.
    pub async fn query(&self, q: Query) -> Result<QueryReply, String> {
        use crate::pb::query::Body;
        // The weather and the ground, from what this node holds on board (WEATHER_PLAN.md step 3).
        let reply = |weather, terrain| QueryReply { weather, terrain, ..Default::default() };
        let w = match q.body {
            Some(Body::WhoCan(w)) => w,
            Some(Body::WeatherAt(w)) => return Ok(reply(crate::onboard::weather_at(self, &w.points, &w.model).await, Vec::new())),
            Some(Body::WeatherAlong(w)) => {
                return Ok(reply(crate::onboard::weather_along(self, &w.path, w.spacing_m, &w.model).await, Vec::new()));
            }
            Some(Body::TerrainAt(t)) => return Ok(reply(Vec::new(), crate::onboard::terrain_at(self, &t.points).await)),
            Some(Body::TerrainAlong(t)) => {
                return Ok(reply(Vec::new(), crate::onboard::terrain_along(self, &t.path, t.spacing_m).await));
            }
            Some(Body::RouteSettings(_)) => {
                return Ok(QueryReply { route_settings: Some(route::settings()), ..Default::default() });
            }
            Some(Body::Performance(p)) => {
                let st = self.state.lock().await;
                let e = st.store.get(&p.asset_id).ok_or("No such asset")?;
                let fit = crate::fits::of(&st.store, &p.asset_id);
                let performance = crate::perf::performance(&st.vehicles, fit.as_ref(), &e)?;
                return Ok(QueryReply { performance: Some(performance), ..Default::default() });
            }
            Some(Body::BurnTable(b)) => {
                let m = self.state.lock().await.vehicles.get(&b.vehicle).cloned().ok_or("No model for that vehicle")?;
                let m = match b.performance_factor {
                    f if f > 0.0 => {
                        let factor = [(c2_route::perf::fit::FACTOR.to_string(), f)].into();
                        c2_route::perf::fit::with_values(&m, &factor, 0)?
                    }
                    _ => m,
                };
                let table = tokio::task::spawn_blocking(move || crate::perf::burn_table(&m)).await.map_err(|e| e.to_string())?;
                return Ok(QueryReply { burn_table: Some(table), ..Default::default() });
            }
            Some(Body::Viewshed(v)) => {
                return Ok(QueryReply { viewshed: Some(crate::masking::viewshed(self, &v).await?), ..Default::default() });
            }
            Some(Body::Reach(r)) => {
                return Ok(QueryReply { reach: Some(crate::diverts::reach(self, &r).await?), ..Default::default() });
            }
            Some(Body::PlanSweep(q)) => {
                return Ok(QueryReply { sweep: Some(crate::plans::sweep(self, q).await?), ..Default::default() });
            }
            Some(Body::PlanRoute(q)) => {
                return Ok(QueryReply { route: Some(crate::plans::plan_route(self, q).await?), ..Default::default() });
            }
            Some(Body::PriceOrder(q)) => {
                return Ok(QueryReply { bid: Some(crate::bids::price(self, q).await?), ..Default::default() });
            }
            None => return Err("empty query".into()),
        };
        if w.priced {
            return Ok(QueryReply { candidates: self.who_can_priced(w).await?, ..Default::default() });
        }
        let st = self.state.lock().await;
        let held = |id: &str, what: &str| st.store.get(id).ok_or_else(|| format!("No such {what}"));
        let track = (!w.track_id.is_empty())
            .then(|| held(&w.track_id, "track"))
            .transpose()?;
        let zone = (!w.zone_id.is_empty())
            .then(|| held(&w.zone_id, "zone"))
            .transpose()?;
        let target = match (&track, &zone, &w.point) {
            (Some(t), _, _) => capable::Target::Track(t),
            (_, Some(z), _) => capable::Target::Zone(z),
            (_, _, Some(p)) => capable::Target::Point(p),
            _ => capable::Target::None,
        };
        let assets: Vec<Entity> = st
            .store
            .snapshot()
            .into_iter()
            .filter(capable::is_asset)
            .collect();
        let busy = |id: &str| st.tasks.live_for(id).is_some();
        Ok(QueryReply {
            request_id: String::new(),
            candidates: capable::candidates(&assets, w.task_type(), target, busy),
            ..Default::default()
        })
    }

    /// Who can take an order, each priced by its own node (FLEET_PLAN step 1), ranked by score.
    async fn who_can_priced(&self, w: crate::pb::WhoCan) -> Result<Vec<crate::pb::Candidate>, String> {
        use crate::pb::{task_spec::Spec, TaskSpec, TaskType};
        let t = w.task_type();
        let spec = TaskSpec {
            spec: Some(match t {
                TaskType::MoveTo => Spec::MoveTo(crate::pb::MoveTo { point: w.point.clone() }),
                TaskType::Orbit => Spec::Orbit(crate::pb::Orbit { center: w.point.clone(), ..Default::default() }),
                TaskType::Investigate => {
                    Spec::Investigate(crate::pb::Investigate { track_id: w.track_id.clone(), ..Default::default() })
                }
                TaskType::Engage => Spec::Engage(crate::pb::Engage { track_id: w.track_id.clone(), ..Default::default() }),
                TaskType::Search => Spec::Search(crate::pb::Search { zone_id: w.zone_id.clone(), ..Default::default() }),
                TaskType::ReturnToBase => Spec::ReturnToBase(Default::default()),
                TaskType::Hold => Spec::Hold(Default::default()),
                _ => return Err("Only an order can be priced".into()),
            }),
        };
        let (candidates, homes, assets) = {
            let st = self.state.lock().await;
            let held = |id: &str, what: &str| st.store.get(id).ok_or_else(|| format!("No such {what}"));
            let track = (!w.track_id.is_empty()).then(|| held(&w.track_id, "track")).transpose()?;
            let zone = (!w.zone_id.is_empty()).then(|| held(&w.zone_id, "zone")).transpose()?;
            let target = match (&track, &zone, &w.point) {
                (Some(t), _, _) => capable::Target::Track(t),
                (_, Some(z), _) => capable::Target::Zone(z),
                (_, _, Some(p)) => capable::Target::Point(p),
                _ => capable::Target::None,
            };
            let mut assets: Vec<Entity> = st.store.snapshot().into_iter().filter(capable::is_asset).collect();
            let busy = |id: &str| st.tasks.live_for(id).is_some();
            let candidates = capable::candidates(&assets, t, target, busy);
            let homes = candidates.iter().map(|c| st.entity_home(&self.node_id, &c.asset_id)).collect();
            assets.extend(track.into_iter().chain(zone));
            (candidates, homes, assets)
        };
        let plan = w.plan.clone().unwrap_or_default();
        Ok(crate::bids::priced(self, candidates, homes, spec, plan, assets).await)
    }

    /// A bid asked of the asset's home node (FLEET_PLAN step 1).
    pub async fn price_remote(&self, home: &str, q: crate::pb::PriceOrder) -> Result<crate::pb::Bid, String> {
        let mesh = self.mesh.get().ok_or_else(|| unreachable(home))?;
        let owner = format!("{}/bids", self.node_id);
        let query = Query { body: Some(crate::pb::query::Body::PriceOrder(q)) };
        mesh.query(home, &owner, query).await?.bid.ok_or_else(|| "No bid in the answer".into())
    }

    /// The agent serving this node, as clients and peers see it.
    pub fn agent_presence(&self) -> crate::pb::AgentPresence {
        let seat = self.agent.lock().expect("agent seat");
        crate::pb::AgentPresence {
            up: seat.is_some(),
            model: seat.as_ref().map(|s| s.model.clone()).unwrap_or_default(),
            authority: seat.as_ref().map_or(0, |s| s.authority as i32),
            qualification: seat
                .as_ref()
                .map(|s| s.qualification.clone())
                .unwrap_or_default(),
            node_id: self.node_id.clone(),
            role: self.role.get().cloned().unwrap_or_default(),
            doing: seat.as_ref().map(doing).unwrap_or_default(),
            score: seat.as_ref().map_or(0, |s| s.score),
            total: seat.as_ref().map_or(0, |s| s.total),
        }
    }

    /// Every agent a client here can reach: this node's first (up or not), then each peer's.
    pub fn agent_presences(&self) -> Vec<crate::pb::AgentPresence> {
        let mut all = vec![self.agent_presence()];
        all.extend(
            self.peer_agents
                .lock()
                .expect("peer agents")
                .values()
                .cloned(),
        );
        all
    }

    /// A peer's agent as its presence says, or `None` when it has none or the peer is down. A change
    /// goes to every client; one gone takes the jobs it held for askers here with it.
    pub fn peer_agent(&self, node_id: &str, presence: Option<crate::pb::AgentPresence>) {
        let presence = presence.filter(|p| p.up).map(|mut p| {
            // Its node is the one that said it, whatever the presence claims.
            p.node_id = node_id.to_string();
            p.doing = p.doing.chars().take(60).collect();
            p
        });
        let changed = {
            let mut peers = self.peer_agents.lock().expect("peer agents");
            let changed = peers.get(node_id) != presence.as_ref();
            match &presence {
                Some(p) => peers.insert(node_id.to_string(), p.clone()),
                None => peers.remove(node_id),
            };
            changed
        };
        if !changed {
            return;
        }
        if presence.is_none() {
            self.remote_jobs
                .lock()
                .expect("remote jobs")
                .retain(|(node, _), _| node != node_id);
        }
        let shown = presence.unwrap_or_else(|| crate::pb::AgentPresence {
            node_id: node_id.to_string(),
            ..Default::default()
        });
        let _ = self.events.send(Arc::new(Event::AgentPresence(shown)));
    }

    /// What another node's agent said to an asker here, from `origin`: a step, or their jobs.
    pub fn relayed(&self, origin: &str, relay: crate::pb::AgentRelay) {
        use crate::pb::agent_relay::Body;
        let ours = |asker: &str| asker.contains('/') && is_local(&self.node_id, asker);
        match relay.body {
            Some(Body::Event(mut e)) if ours(&e.asker) => {
                e.node_id = origin.to_string();
                let _ = self.events.send(Arc::new(Event::AgentEvent(e)));
            }
            Some(Body::Jobs(mut j)) if ours(&j.asker) => {
                j.node_id = origin.to_string();
                self.remote_jobs
                    .lock()
                    .expect("remote jobs")
                    .insert((origin.to_string(), j.asker.clone()), j.clone());
                let _ = self.events.send(Arc::new(Event::AgentJobs(j)));
            }
            _ => {}
        }
    }

    /// The asker's jobs with other nodes' agents, as each last said them.
    pub fn remote_agent_jobs(&self, asker: &str) -> Vec<crate::pb::AgentJobs> {
        let jobs = self.remote_jobs.lock().expect("remote jobs");
        jobs.iter()
            .filter(|((_, a), _)| a == asker)
            .map(|(_, j)| j.clone())
            .collect()
    }

    /// The node an ask, decision or steer names, if it isn't this one.
    fn elsewhere(&self, node_id: &str) -> Option<String> {
        (!node_id.is_empty() && node_id != self.node_id).then(|| node_id.to_string())
    }

    /// An operator's ask, decision or steer for another node's agent: sent there as their command and
    /// answered with its reply, or refused at once when that node is out of reach.
    async fn to_agent_at(&self, node: &str, asker: &str, body: Request) -> Result<String, String> {
        match self.mesh.get() {
            Some(mesh) => mesh.command(node, asker, body).await,
            None => Err(unreachable(node)),
        }
    }

    /// An operator's ask, for this node's agent or another's.
    pub async fn ask_agent_at(
        &self,
        asker: &str,
        mut ask: crate::pb::AgentAsk,
    ) -> Result<String, String> {
        match self.elsewhere(&ask.node_id) {
            Some(node) => {
                ask.node_id.clear();
                self.to_agent_at(&node, asker, Request::AgentAsk(ask)).await
            }
            None => self.ask_agent(asker, ask),
        }
    }

    /// An operator's decision on a proposal, for this node's agent or another's.
    pub async fn decide_for_agent_at(
        &self,
        decider: &str,
        mut d: crate::pb::AgentDecide,
    ) -> Result<String, String> {
        match self.elsewhere(&d.node_id) {
            Some(node) => {
                d.node_id.clear();
                self.to_agent_at(&node, decider, Request::AgentDecide(d))
                    .await
            }
            None => self.decide_for_agent(decider, d),
        }
    }

    /// An operator steering their jobs, with this node's agent or another's.
    pub async fn steer_agent_at(
        &self,
        by: &str,
        mut s: crate::pb::AgentSteer,
    ) -> Result<String, String> {
        match self.elsewhere(&s.node_id) {
            Some(node) => {
                s.node_id.clear();
                self.to_agent_at(&node, by, Request::AgentSteer(s)).await
            }
            None => self.steer_agent(by, s),
        }
    }

    /// Seats an agent, if the seat is free. Every client hears that it is up, and what it may do.
    pub fn seat_agent(&self, owner: &str, hello: &crate::pb::Hello) -> Result<(), String> {
        {
            let mut seat = self.agent.lock().expect("agent seat");
            if let Some(s) = seat.as_ref() {
                return Err(format!("{} already serves this node", s.owner));
            }
            // Unset is the least: looking.
            let authority = match hello.authority() {
                crate::pb::AgentAuthority::Unspecified => crate::pb::AgentAuthority::Look,
                a => a,
            };
            *seat = Some(AgentSeat {
                owner: owner.to_string(),
                model: hello.model.clone(),
                authority,
                qualification: hello.qualification.clone(),
                score: hello.score,
                total: hello.total,
                jobs: HashMap::new(),
            });
        }
        let _ = self
            .events
            .send(Arc::new(Event::AgentPresence(self.agent_presence())));
        Ok(())
    }

    /// The asker's jobs, as the agent last said them; none if no agent serves the node.
    pub fn agent_jobs(&self, asker: &str) -> Option<crate::pb::AgentJobs> {
        let seat = self.agent.lock().expect("agent seat");
        seat.as_ref().and_then(|s| s.jobs.get(asker).cloned())
    }

    /// What the seated agent may do; none seated, None.
    fn agent_authority(&self) -> Option<crate::pb::AgentAuthority> {
        let seat = self.agent.lock().expect("agent seat");
        seat.as_ref().map(|s| s.authority)
    }

    /// Frees the seat when its agent leaves.
    pub fn unseat_agent(&self, owner: &str) {
        {
            let mut seat = self.agent.lock().expect("agent seat");
            if seat.as_ref().is_none_or(|s| s.owner != owner) {
                return;
            }
            *seat = None;
        }
        // Handed over again to the agent that comes next, which carries on what it kept.
        self.jobs_running.lock().expect("jobs running").clear();
        let _ = self
            .events
            .send(Arc::new(Event::AgentPresence(self.agent_presence())));
    }

    /// An operator's ask: shown to the asker as taken, and passed to the agent. Answers with the
    /// conversation's id, a new one when the ask starts one.
    pub fn ask_agent(&self, asker: &str, ask: crate::pb::AgentAsk) -> Result<String, String> {
        let Some(authority) = self.agent_authority() else {
            return Err("No agent serves this node".into());
        };
        let text = ask.text.trim().to_string();
        if text.is_empty() {
            return Err("Nothing asked".into());
        }
        let now = Node::now_ms();
        let id = match ask.conversation_id.is_empty() {
            true => format!("conv-{}-{now}", self.node_id),
            false => ask.conversation_id,
        };
        let asked = crate::pb::AgentEvent {
            conversation_id: id.clone(),
            asker: asker.to_string(),
            kind: crate::pb::AgentEventKind::Asked as i32,
            text: text.clone(),
            time_ms: now,
            node_id: self.node_id.clone(),
            ..Default::default()
        };
        let _ = self.events.send(Arc::new(Event::AgentEvent(asked)));
        // An asset's agent acts on its own only under a job (NODE_AGENT_PLAN step 4): asked in words, it asks first.
        let mode = match self.is_asset_node() {
            true => crate::pb::AgentMode::Each as i32,
            false => held_mode(authority, ask.mode),
        };
        let request = crate::pb::AgentRequest {
            conversation_id: id.clone(),
            text,
            asker: asker.to_string(),
            mode,
            job_id: String::new(),
        };
        let _ = self.events.send(Arc::new(Event::AgentRequest(request)));
        Ok(id)
    }

    /// An operator's decision on one of the agent's proposals, for the agent. The agent checks it
    /// comes from the conversation's asker.
    pub fn decide_for_agent(
        &self,
        decider: &str,
        d: crate::pb::AgentDecide,
    ) -> Result<String, String> {
        if self.agent.lock().expect("agent seat").is_none() {
            return Err("No agent serves this node".into());
        }
        let decision = crate::pb::AgentDecision {
            conversation_id: d.conversation_id,
            proposal_id: d.proposal_id.clone(),
            approve: d.approve,
            note: d.note,
            decider: decider.to_string(),
        };
        let _ = self.events.send(Arc::new(Event::AgentDecision(decision)));
        Ok(d.proposal_id)
    }

    /// An operator steering their jobs, for the agent, saying who: the agent checks they are the
    /// jobs' asker.
    pub fn steer_agent(&self, by: &str, mut s: crate::pb::AgentSteer) -> Result<String, String> {
        let Some(authority) = self.agent_authority() else {
            return Err("No agent serves this node".into());
        };
        s.by = by.to_string();
        if s.mode != 0 {
            s.mode = held_mode(authority, s.mode);
        }
        let id = s.conversation_id.clone();
        let _ = self.events.send(Arc::new(Event::AgentSteer(s)));
        Ok(id)
    }

    /// An agent's plan or sweep, judged route by route (ROUTE_PLANNING_PLAN step 5.2): each route's `authority` says
    /// why only a person may give it, against the plan and bounds an order of the agent's would answer to. A query
    /// changes nothing, so it is answered all the same: the agent can say what a person's setting would buy.
    pub async fn judge_for_agent(&self, q: &Query, reply: &mut QueryReply) {
        use crate::pb::query::Body;
        let (plan, task_id) = match &q.body {
            Some(Body::PlanRoute(p)) => (route::normalise(p.plan.clone()), p.task_id.clone()),
            Some(Body::PlanSweep(p)) => (route::normalise(p.plan.clone()), p.task_id.clone()),
            _ => return,
        };
        let st = self.state.lock().await;
        let (job, replaces) = match st.tasks.get(&task_id) {
            Some(t) if crate::jobs::of(t).is_some() => (task_id.clone(), None),
            Some(t) => (t.parent_task_id.clone(), Some(t)),
            None => (String::new(), None),
        };
        let verdict = |settings: &HashMap<String, f64>| {
            let mut p = plan.clone();
            p.settings.extend(settings.iter().map(|(k, v)| (k.clone(), *v)));
            agent_plan_may(&st, &job, replaces, &p).err().unwrap_or_default()
        };
        if let Some(r) = reply.route.as_mut() {
            r.authority = verdict(&HashMap::new());
            for o in &mut r.options {
                o.authority = verdict(&o.settings);
            }
        }
        if let Some(s) = reply.sweep.as_mut() {
            for o in s.routes.iter_mut().chain(s.dominated.iter_mut()) {
                o.authority = verdict(&o.settings);
            }
        }
    }

    /// A change the node's agent makes for an operator, once they approved it (AGENT_PLAN step 3).
    /// Only for a named operator, only what an agent may do, and never an Engage: those limits are
    /// the node's, whatever the agent asks. It is made as the operator's own request would be, under
    /// "<agent> for <operator>", so every record says both.
    pub async fn agent_change(
        &self,
        agent: &str,
        asker: &str,
        body: Request,
    ) -> Result<(String, Vec<LeftOut>), String> {
        if asker.is_empty() || !asker.contains('/') || asker.contains(" for ") {
            return Err("An agent changes things only for an operator".into());
        }
        if !matches!(
            self.agent_authority(),
            Some(crate::pb::AgentAuthority::Act | crate::pb::AgentAuthority::Propose)
        ) {
            return Err("This agent may only look".into());
        }
        if self.is_asset_node() {
            self.asset_agent_may(&body).await?;
        }
        let collaborative = |t: Option<Template>| {
            matches!(t, Some(Template::Geo | Template::Team | Template::Rule))
        };
        match &body {
            Request::CreateTask(c) => {
                let spec = c.spec.as_ref().ok_or("no order")?;
                if team_orders::type_of(spec) == crate::pb::TaskType::Engage {
                    return Err("Engage is the operator's alone".into());
                }
                // Its route's settings within its authority: what its job allows, or the preset it picked.
                let st = self.state.lock().await;
                let proposed = route::normalise(c.plan.clone());
                if let Some(why) = route::invalid(&proposed, &st.presets) {
                    return Err(why);
                }
                // A new order now replaces the asset's live one; one for later replaces nothing yet.
                let replaces = c.start_time.is_none().then(|| st.tasks.live_for(&c.assignee_id)).flatten();
                agent_plan_may(&st, &c.parent_task_id, replaces, &proposed)?;
            }
            Request::PublishEntity(p) => {
                let template = p
                    .entity
                    .as_ref()
                    .and_then(|e| e.ontology.as_ref())
                    .map(|o| o.template());
                if !collaborative(template) {
                    return Err("An agent may only make zones, teams and rules".into());
                }
            }
            Request::DeleteEntity(d) => {
                let held = self.state.lock().await.store.get(&d.entity_id);
                let template = held
                    .as_ref()
                    .and_then(|e| e.ontology.as_ref())
                    .map(|o| o.template());
                if !collaborative(template) {
                    return Err("An agent may only delete zones, teams and rules".into());
                }
            }
            Request::OverrideEntity(_)
            | Request::CancelTask(_)
            | Request::RescheduleTask(_)
            | Request::AcknowledgeAlert(_) => {}
            _ => return Err("Not something an agent may do".into()),
        }
        let by = format!("{agent} for {asker}");
        match body {
            // An agent never gives an order short of its data anyway: it asks the operator (MESH_DATA_PLAN.md step 1).
            Request::CreateTask(mut c) => {
                c.confirm_not_ready = false;
                self.order(ClientRole::Operator, &by, c).await
            }
            Request::RescheduleTask(r) => self
                .reschedule(ClientRole::Operator, &by, r)
                .await
                .map(|id| (id, Vec::new())),
            other => self
                .apply(ClientRole::Operator, &by, other)
                .await
                .map(|id| (id, Vec::new())),
        }
    }

    /// Why a job can't go to its asset, if it can't (NODE_AGENT_PLAN step 4): it goes to one asset, whose node
    /// runs an agent that may take it, as this node last heard. One for a node out of reach is judged on its last
    /// presence, and again by that node when it arrives.
    fn job_refusal(&self, st: &State, c: &CreateTask) -> Option<String> {
        let job = c.spec.as_ref().and_then(crate::jobs::of_spec)?;
        if st.teams.get(&c.assignee_id).is_some_and(teams::is_live) {
            return Some("A job goes to one asset".into());
        }
        let Some((_, asset)) = st.store.published(&c.assignee_id) else {
            return Some("No such asset".into());
        };
        let name = asset
            .aliases
            .as_ref()
            .map_or(c.assignee_id.as_str(), |a| a.name.as_str());
        let Some(agent) = self.agent_of(st, &c.assignee_id) else {
            return Some(format!("{name} has no agent"));
        };
        may_take(&agent, job.on_its_own)
            .err()
            .map(|why| format!("{name}'s agent {why}"))
    }

    /// The agent on the node an asset is home to, as this node last heard it; none if it has none or is out of reach.
    fn agent_of(&self, st: &State, asset_id: &str) -> Option<crate::pb::AgentPresence> {
        let (owner, _) = st.store.published(asset_id)?;
        let home = node_of(owner);
        match home == self.node_id || !owner.contains('/') {
            true => Some(self.agent_presence()).filter(|p| p.up),
            false => self
                .peer_agents
                .lock()
                .expect("peer agents")
                .get(home)
                .cloned(),
        }
    }

    /// A job given to a team (NODE_AGENT_PLAN step 6), as the order for its lead: the member whose node has an agent
    /// that may take it, best card score first, then the team's own order. The job carries every such member in that
    /// order, its succession, and may order every member; it goes under a team's job id of its own, as a team order's
    /// shares do. None for a job to one asset.
    fn team_job(&self, st: &State, c: &CreateTask) -> Result<Option<CreateTask>, String> {
        let Some(job) = c.spec.as_ref().and_then(crate::jobs::of_spec) else {
            return Ok(None);
        };
        let Some(doc) = st.teams.get(&c.assignee_id).filter(|d| teams::is_live(d)) else {
            return Ok(None);
        };
        let members = teams::members(doc);
        let mut able: Vec<(usize, f64, String)> = members
            .iter()
            .enumerate()
            .filter_map(|(i, id)| {
                let agent = self.agent_of(st, id)?;
                may_take(&agent, job.on_its_own).ok()?;
                let score = match agent.total {
                    0 => 0.0,
                    total => f64::from(agent.score) / f64::from(total),
                };
                Some((i, score, id.clone()))
            })
            .collect();
        let team = teams::entity(doc)
            .aliases
            .map(|a| a.name)
            .unwrap_or_default();
        if able.is_empty() {
            return Err(format!(
                "No one in {team} has an agent that may take it: give the team an order"
            ));
        }
        able.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        let mut job = job.clone();
        job.succession = able.into_iter().map(|(_, _, id)| id).collect();
        job.asset_ids = members;
        Ok(Some(CreateTask {
            assignee_id: job.succession[0].clone(),
            parent_task_id: format!("teamjob-{}-{}", self.node_id, Node::now_ms()),
            team_id: c.assignee_id.clone(),
            spec: Some(crate::pb::TaskSpec {
                spec: Some(task_spec::Spec::Job(job)),
            }),
            ..c.clone()
        }))
    }

    /// Whether an asset node may give this order here (NODE_AGENT_PLAN step 6): only as the lead of a team's job, to
    /// a member the job names and within its limits, or stopping an order it gave under it.
    pub async fn from_lead(&self, issuer: &str, body: &Request) -> Result<(), String> {
        let st = self.state.lock().await;
        let led_from = |parent: &str| {
            st.tasks.get(parent).filter(|t| {
                crate::jobs::is_team_job(t)
                    && !tasks::is_terminal(t.status())
                    && st
                        .store
                        .published(&t.assignee_id)
                        .is_some_and(|(o, _)| node_of(o) == issuer)
            })
        };
        let not =
            || format!("Not permitted: {issuer} gives orders only as the lead of a team's job");
        match body {
            Request::CreateTask(c) => {
                led_from(&c.parent_task_id).ok_or_else(not)?;
                self.within_job(&st, c)
            }
            // Its orders are stopped from the lead's node when the job ends too.
            Request::CancelTask(c) => {
                let t = st.tasks.get(&c.task_id).ok_or("No such order")?;
                let gave = st.tasks.get(&t.parent_task_id).is_some_and(|p| {
                    crate::jobs::is_team_job(p)
                        && st
                            .store
                            .published(&p.assignee_id)
                            .is_some_and(|(o, _)| node_of(o) == issuer)
                });
                gave.then_some(()).ok_or_else(not)
            }
            // A bid is a read: any asset's node may ask one, as a team's lead deciding who goes (FLEET_PLAN).
            Request::Query(q) if matches!(q.body, Some(crate::pb::query::Body::PriceOrder(_))) => Ok(()),
            _ => Err(not()),
        }
    }

    /// Holds an order this node's agent gives to the job it names, if it names one (NODE_AGENT_PLAN step 4).
    fn within_job(&self, st: &State, c: &CreateTask) -> Result<(), String> {
        if c.parent_task_id.is_empty() {
            return Ok(());
        }
        let Some(parent) = st.tasks.get(&c.parent_task_id) else {
            return Err("No such job".into());
        };
        let Some(job) = crate::jobs::of(parent) else {
            return Ok(());
        };
        if tasks::is_terminal(parent.status()) {
            return Err("The job has ended".into());
        }
        let spec = c.spec.as_ref().ok_or("no order")?;
        let given = st
            .tasks
            .all()
            .iter()
            .filter(|t| {
                t.parent_task_id == parent.task_id
                    && !t.spec.as_ref().is_some_and(crate::jobs::is_hold)
            })
            .count() as u32;
        let area = (!job.area_id.is_empty())
            .then(|| st.store.get(&job.area_id))
            .flatten();
        let aimed = st.aimed(spec);
        let now = Node::now_ms();
        crate::jobs::check(
            job,
            given,
            &c.assignee_id,
            spec,
            area.as_ref(),
            aimed.as_ref(),
            now,
        )
    }

    /// What this node's agent said in a job's conversation, onto the job (NODE_AGENT_PLAN step 4): its answer
    /// ends it done, a failure ends it failed, and what it says along the way is the job's report.
    async fn job_said(&self, e: &crate::pb::AgentEvent) {
        use crate::pb::AgentEventKind as K;
        let kind = K::try_from(e.kind).unwrap_or(K::Unspecified);
        let text = e
            .text
            .lines()
            .next()
            .unwrap_or_default()
            .chars()
            .take(200)
            .collect::<String>();
        let (status, error) = match kind {
            K::Answer => (TaskStatus::DoneOk, None),
            K::Failed => (TaskStatus::DoneNotOk, Some(TaskErrorCode::Failed)),
            K::Note | K::Waiting | K::Question => (TaskStatus::Unspecified, None),
            K::Step if !e.proposal_id.is_empty() || e.text.starts_with("On its own") => {
                (TaskStatus::Unspecified, None)
            }
            _ => return,
        };
        let mut st = self.state.lock().await;
        let Some(job) = st
            .tasks
            .get(&e.conversation_id)
            .filter(|t| crate::jobs::is_job(t) && !tasks::is_terminal(t.status()))
            .cloned()
        else {
            return;
        };
        if status != TaskStatus::Unspecified {
            self.jobs_running
                .lock()
                .expect("jobs running")
                .remove(&job.task_id);
        }
        let mut task = job.clone();
        task.status_version += 1;
        task.note = text.clone();
        if status != TaskStatus::Unspecified {
            task.status = status as i32;
        }
        if let Some(code) = error {
            task.error = Some(crate::pb::TaskError {
                code: code as i32,
                message: text,
            });
        }
        let stamp = tasks::Stamp {
            by: owner_key(&self.node_id, "agent"),
            at: st.clock.now(),
        };
        let cut_off = self.is_asset_node() && !operators_heard(&st);
        if let Ok(mut changes) = st.tasks.update(task, &stamp) {
            // Said with no operator to hear it: marked, so the operator can tell what they missed.
            if cut_off && let Some(marked) = st.tasks.mark_cut_off(&job.task_id, &stamp) {
                for c in changes
                    .iter_mut()
                    .filter(|c| c.task.task_id == marked.task_id)
                {
                    c.task = marked.clone();
                }
            }
            st.share_tasks(changes.iter().map(|c| &c.task));
            let events = changes.into_iter().map(Event::Task).collect();
            self.announce(&mut st, Outcome::new("", events));
        }
    }

    /// Jobs for this node's own assets (NODE_AGENT_PLAN step 4), every couple of seconds: one delivered and not
    /// yet handed over goes to the agent, if one serves the node, and is executing; one a person stopped ends;
    /// one that ended (stopped, past its time, replaced) ends its conversation, and the orders it gave stop.
    pub async fn run_jobs(&self) {
        let authority = self.agent_authority();
        let mut said: Vec<Event> = Vec::new();
        // Jobs whose time ran out, for their end: (asset, job, what it does now).
        let mut at_end: Vec<(String, String, task_spec::Spec)> = Vec::new();
        // Orders of ended jobs to assets of other nodes, to stop there.
        let mut elsewhere: Vec<String> = Vec::new();
        {
            let mut st = self.state.lock().await;
            // Any running job whose agent says it can't think is a problem on its asset, wherever the job is held.
            let down: HashSet<String> = st
                .tasks
                .all()
                .into_iter()
                .filter(|t| {
                    crate::jobs::is_job(t)
                        && !tasks::is_terminal(t.status())
                        && t.note.starts_with(crate::jobs::MODEL_DOWN)
                })
                .map(|t| t.assignee_id)
                .collect();
            let changed = st.store.set_thinking_down(down);
            if !changed.is_empty() {
                let events = changed.into_iter().map(Event::Entity).collect();
                self.announce(&mut st, Outcome::new("", events));
            }
            let me = self.node_id.clone();
            let mine: Vec<crate::pb::Task> = st
                .tasks
                .all()
                .into_iter()
                .filter(|t| crate::jobs::is_job(t) && !tasks::is_pending(t))
                .filter(|t| {
                    st.entity_home(&me, &t.assignee_id).is_none() && !st.held_here(&t.task_id)
                })
                .collect();
            let mut changes = Vec::new();
            for t in mine {
                let running = self
                    .jobs_running
                    .lock()
                    .expect("jobs running")
                    .contains(&t.task_id);
                let mut ended = tasks::is_terminal(t.status());
                if !ended && t.cancel_requested {
                    // A person stopped it: the agent is told below, and the job's orders stop with it.
                    let by = t
                        .history
                        .iter()
                        .rev()
                        .find(|h| h.kind() == crate::pb::TaskLogKind::CancelRequested)
                        .map(|h| h.by.clone())
                        .unwrap_or_default();
                    let why = format!("Stopped by {by}");
                    let mut task = t.clone();
                    task.status = TaskStatus::DoneNotOk as i32;
                    task.status_version += 1;
                    task.cancel_requested = false;
                    task.error = Some(crate::pb::TaskError {
                        code: TaskErrorCode::Cancelled as i32,
                        message: why,
                    });
                    let stamp = st.node_stamp();
                    if let Ok(c) = st.tasks.update(task, &stamp) {
                        changes.extend(c);
                    }
                    ended = true;
                }
                if ended && running {
                    self.jobs_running
                        .lock()
                        .expect("jobs running")
                        .remove(&t.task_id);
                    said.push(Event::AgentSteer(crate::pb::AgentSteer {
                        conversation_id: t.task_id.clone(),
                        stop: true,
                        stop_orders: false,
                        by: owner_key(&me, "node"),
                        ..Default::default()
                    }));
                    // Its time ran out (NODE_AGENT_PLAN step 5): the asset goes home, or holds if the job said so. The
                    // order replaces whatever the job had it doing, here on its own node, link or no link.
                    if let Some(job) = crate::jobs::of(&t).filter(|_| timed_out(&t)) {
                        let end = match job.hold_at_end {
                            true => task_spec::Spec::Hold(Default::default()),
                            false => task_spec::Spec::ReturnToBase(Default::default()),
                        };
                        at_end.push((t.assignee_id.clone(), t.task_id.clone(), end));
                        continue;
                    }
                    let children: Vec<String> = st
                        .tasks
                        .all()
                        .into_iter()
                        .filter(|c| {
                            c.parent_task_id == t.task_id && !tasks::is_terminal(c.status())
                        })
                        .map(|c| c.task_id)
                        .collect();
                    for id in children {
                        // A lead's orders to members on other nodes are stopped there (NODE_AGENT_PLAN step 6).
                        let home = st
                            .tasks
                            .get(&id)
                            .and_then(|c| st.entity_home(&me, &c.assignee_id));
                        if home.is_some() {
                            elsewhere.push(id);
                            continue;
                        }
                        let stamp = st.node_stamp();
                        if let Ok(c) = st.tasks.cancel(&id, &stamp) {
                            changes.push(c);
                        }
                    }
                    continue;
                }
                let Some(authority) = authority.filter(|_| !ended && !running) else {
                    continue;
                };
                let Some(job) = crate::jobs::of(&t) else {
                    continue;
                };
                let mode = match job.on_its_own && authority == crate::pb::AgentAuthority::Act {
                    true => crate::pb::AgentMode::Own,
                    false => crate::pb::AgentMode::Each,
                };
                let giver = t
                    .provenance
                    .as_ref()
                    .map(|p| p.integration_name.clone())
                    .unwrap_or_default();
                said.push(Event::AgentRequest(crate::pb::AgentRequest {
                    conversation_id: t.task_id.clone(),
                    text: job_text(&st, &t, job),
                    asker: owner_key(&me, &giver),
                    mode: mode as i32,
                    job_id: t.task_id.clone(),
                }));
                self.jobs_running
                    .lock()
                    .expect("jobs running")
                    .insert(t.task_id.clone());
                if t.status() != TaskStatus::Executing {
                    let mut task = t.clone();
                    task.status = TaskStatus::Executing as i32;
                    task.status_version += 1;
                    let stamp = st.node_stamp();
                    if let Ok(c) = st.tasks.update(task, &stamp) {
                        changes.extend(c);
                    }
                }
            }
            if !changes.is_empty() {
                st.share_tasks(changes.iter().map(|c| &c.task));
                let events = changes.into_iter().map(Event::Task).collect();
                self.announce(&mut st, Outcome::new("", events));
            }
        }
        for e in said {
            let _ = self.events.send(Arc::new(e));
        }
        for task_id in elsewhere {
            let stop = Request::CancelTask(crate::pb::CancelTask { task_id });
            if let Err(why) = self
                .apply(
                    ClientRole::Operator,
                    &owner_key(&self.node_id, "node"),
                    stop,
                )
                .await
            {
                tracing::warn!(%why, "couldn't stop an ended job's order");
            }
        }
        for (asset, job, end) in at_end {
            let c = CreateTask {
                assignee_id: asset.clone(),
                spec: Some(crate::pb::TaskSpec { spec: Some(end) }),
                ..Default::default()
            };
            let by = owner_key(&self.node_id, "node");
            if let Err(why) = self.order(ClientRole::Operator, &by, c).await {
                tracing::warn!(%asset, %job, %why, "couldn't end a job's time as it said");
            }
        }
    }

    /// Team's jobs (NODE_AGENT_PLAN step 6), every couple of seconds, on every node. A lead is alive while its node is
    /// heard and has its agent. A lead here stands down for a live one earlier in the succession (after a split, the
    /// earlier keeps the lead). When no lead has been alive for `LEAD_LOST_MS`, the first member in the succession
    /// that is alive takes over, if it is this node's: a new stint at the job, under the same team's job id, with a
    /// report saying so. With no one alive at all, the node the job was given at warns that the team's job has no lead.
    pub async fn run_leads(&self) {
        let now = Node::now_ms();
        let me = self.node_id.clone();
        let mut takeovers: Vec<(CreateTask, String, String)> = Vec::new();
        {
            let mut st = self.state.lock().await;
            let shares: Vec<Task> = st
                .tasks
                .all()
                .into_iter()
                .filter(|t| crate::jobs::is_team_job(t) && !tasks::is_terminal(t.status()))
                .collect();
            let mut groups: BTreeMap<String, Vec<Task>> = BTreeMap::new();
            for t in shares {
                groups.entry(t.parent_task_id.clone()).or_default().push(t);
            }
            let here = |st: &State, asset: &str| {
                st.store
                    .published(asset)
                    .is_some_and(|(o, _)| node_of(o) == me)
            };
            let alive = |st: &State, asset: &str| {
                let Some((owner, _)) = st.store.published(asset) else {
                    return false;
                };
                let home = node_of(owner);
                match home == me {
                    true => self.agent_presence().up,
                    false => {
                        st.peers.get(home).is_some_and(|p| p.up)
                            && self
                                .peer_agents
                                .lock()
                                .expect("peer agents")
                                .contains_key(home)
                    }
                }
            };
            let name = |st: &State, id: &str| {
                st.store
                    .get(id)
                    .and_then(|e| e.aliases)
                    .map_or(id.to_string(), |a| a.name)
            };
            let mut changes = Vec::new();
            let mut alerts = Vec::new();
            let mut stopped = Vec::new();
            for (group, list) in &groups {
                let Some(job) = crate::jobs::of(&list[0]).cloned() else {
                    continue;
                };
                let rank = |asset: &str| {
                    job.succession
                        .iter()
                        .position(|m| m == asset)
                        .unwrap_or(usize::MAX)
                };
                // Two leads after a split: the one here stands down for an earlier one that is alive.
                let mine: Vec<&Task> = list.iter().filter(|t| here(&st, &t.assignee_id)).collect();
                for mine in mine {
                    let earlier = list.iter().find(|o| {
                        rank(&o.assignee_id) < rank(&mine.assignee_id) && alive(&st, &o.assignee_id)
                    });
                    if let Some(o) = earlier {
                        let why = format!("Stood down: {} leads", name(&st, &o.assignee_id));
                        let mut task = mine.clone();
                        task.status = TaskStatus::DoneOk as i32;
                        task.status_version += 1;
                        task.note = why;
                        let stamp = st.node_stamp();
                        if let Ok(c) = st.tasks.update(task, &stamp) {
                            changes.extend(c);
                        }
                        stopped.push(mine.task_id.clone());
                    }
                }
                let giver = list[0]
                    .provenance
                    .as_ref()
                    .map(|p| p.integration_name.clone())
                    .unwrap_or_default();
                let alert_id = format!("nolead-{group}");
                if list.iter().any(|t| alive(&st, &t.assignee_id)) {
                    self.lead_lost.lock().expect("lead lost").remove(group);
                    if let Some(a) = clear_alert(&mut st, &alert_id) {
                        alerts.push(a);
                    }
                    continue;
                }
                let since = *self
                    .lead_lost
                    .lock()
                    .expect("lead lost")
                    .entry(group.clone())
                    .or_insert(now);
                if now - since < crate::jobs::LEAD_LOST_MS {
                    continue;
                }
                let lead = list
                    .iter()
                    .min_by_key(|t| rank(&t.assignee_id))
                    .expect("a share");
                match job.succession.iter().find(|m| alive(&st, m)) {
                    Some(next)
                        if here(&st, next) && !list.iter().any(|t| &t.assignee_id == next) =>
                    {
                        let report = format!(
                            "{} leads: {} unheard since {}",
                            name(&st, next),
                            name(&st, &lead.assignee_id),
                            clock(since)
                        );
                        let c = CreateTask {
                            assignee_id: next.clone(),
                            spec: lead.spec.clone(),
                            parent_task_id: group.clone(),
                            team_id: lead.team_id.clone(),
                            complete_before: lead.complete_before,
                            ..Default::default()
                        };
                        takeovers.push((c, giver.clone(), report));
                    }
                    // No one left: the operators are told, by the node the job was given at.
                    None if node_of(&giver) == me => {
                        let team = st
                            .teams
                            .get(&lead.team_id)
                            .and_then(|d| teams::entity(d).aliases)
                            .map(|a| a.name)
                            .unwrap_or_else(|| "The team".into());
                        if st
                            .alerts
                            .get(&alert_id)
                            .is_none_or(|a| a.cleared_time.is_some())
                        {
                            let alert = Alert {
                                alert_id: alert_id.clone(),
                                level: crate::pb::AlertLevel::Warning as i32,
                                subject_id: lead.team_id.clone(),
                                subject_name: team.clone(),
                                rule: "Team's job".into(),
                                detail: format!("{team}'s job has no lead"),
                                raised_time: Some(tasks::timestamp(now)),
                                ..Default::default()
                            };
                            let (alert, created) = st.alerts.publish(alert);
                            st.outbound.push(PeerBody::Alert(alert.clone()));
                            alerts.push(Event::Alert { alert, created });
                        }
                    }
                    _ => {}
                }
            }
            // A team's job that has ended has no lead to want.
            let ended: Vec<String> = st
                .alerts
                .all()
                .into_iter()
                .filter(|a| a.cleared_time.is_none())
                .filter_map(|a| a.alert_id.strip_prefix("nolead-").map(str::to_string))
                .filter(|g| !groups.contains_key(g))
                .collect();
            for g in ended {
                if let Some(a) = clear_alert(&mut st, &format!("nolead-{g}")) {
                    alerts.push(a);
                }
            }
            let mut said = Vec::new();
            for id in stopped {
                if self.jobs_running.lock().expect("jobs running").remove(&id) {
                    said.push(Event::AgentSteer(crate::pb::AgentSteer {
                        conversation_id: id,
                        stop: true,
                        stop_orders: false,
                        by: owner_key(&me, "node"),
                        ..Default::default()
                    }));
                }
            }
            if !changes.is_empty() || !alerts.is_empty() {
                st.share_tasks(changes.iter().map(|c| &c.task));
                let mut events: Vec<Event> = changes.into_iter().map(Event::Task).collect();
                events.extend(alerts);
                self.announce(&mut st, Outcome::new("", events));
            }
            for e in said {
                let _ = self.events.send(Arc::new(e));
            }
        }
        // The new lead's stint, as the job's giver gave it, with the report of the takeover first.
        for (c, giver, report) in takeovers {
            let group = c.parent_task_id.clone();
            match self
                .apply_here(ClientRole::Operator, &giver, Request::CreateTask(c))
                .await
            {
                Ok(id) => {
                    tracing::info!(%group, %id, %report, "took over a team's job");
                    let mut st = self.state.lock().await;
                    if let Some(mut task) = st.tasks.get(&id).cloned() {
                        task.status_version += 1;
                        task.note = report;
                        let stamp = st.node_stamp();
                        if let Ok(changes) = st.tasks.update(task, &stamp) {
                            st.share_tasks(changes.iter().map(|c| &c.task));
                            let events = changes.into_iter().map(Event::Task).collect();
                            self.announce(&mut st, Outcome::new("", events));
                        }
                    }
                    self.lead_lost.lock().expect("lead lost").remove(&group);
                }
                Err(why) => tracing::warn!(%group, %why, "couldn't take over a team's job"),
            }
        }
    }

    /// Whether this is an asset's node (a vehicle's), whose agent serves its own assets only.
    pub fn is_asset_node(&self) -> bool {
        self.role.get().is_some_and(|r| r == "asset")
    }

    /// What an asset node's agent may change (NODE_AGENT_PLAN step 3): orders to the assets this node is
    /// home to, and stopping theirs. Not zones, teams, rules or track decisions, which are the operators'
    /// picture to keep, and never another node's asset: a vehicle's agent stops at its vehicle.
    async fn asset_agent_may(&self, body: &Request) -> Result<(), String> {
        let st = self.state.lock().await;
        let own = |id: &str| {
            st.store
                .published(id)
                .is_some_and(|(o, _)| is_local(&self.node_id, o) && o.contains('/'))
        };
        let ours = || {
            let mut names: Vec<String> = st
                .store
                .all_published()
                .filter(|(o, e)| {
                    is_local(&self.node_id, o)
                        && o.contains('/')
                        && e.ontology
                            .as_ref()
                            .is_some_and(|t| t.template() == Template::Asset)
                })
                .map(|(_, e)| {
                    e.aliases
                        .as_ref()
                        .map_or(e.entity_id.clone(), |a| a.name.clone())
                })
                .collect();
            names.sort();
            names.join(", ")
        };
        // A team's job this node's asset leads (NODE_AGENT_PLAN step 6): its members are the lead's to order too.
        let leads = |parent: &str| {
            st.tasks.get(parent).filter(|t| {
                crate::jobs::is_team_job(t)
                    && own(&t.assignee_id)
                    && !tasks::is_terminal(t.status())
            })
        };
        match body {
            Request::CreateTask(c) if own(&c.assignee_id) => self.within_job(&st, c),
            Request::CreateTask(c)
                if leads(&c.parent_task_id).is_some_and(|t| t.team_id == c.assignee_id) =>
            {
                Err("Order the team's members one by one".into())
            }
            Request::CreateTask(c) if leads(&c.parent_task_id).is_some() => self.within_job(&st, c),
            Request::CreateTask(_) => Err(format!("This agent orders only its own: {}", ours())),
            Request::CancelTask(c) => match st.tasks.get(&c.task_id) {
                Some(t) if own(&t.assignee_id) || leads(&t.parent_task_id).is_some() => Ok(()),
                _ => Err(format!(
                    "This agent stops only the orders of its own: {}",
                    ours()
                )),
            },
            _ => Err("An asset's agent only gives and stops its own asset's orders".into()),
        }
    }

    /// The agent's report of a step in a conversation, for the asker's clients.
    pub async fn agent_report(
        &self,
        owner: &str,
        report: crate::pb::AgentReport,
    ) -> Result<String, String> {
        if self
            .agent
            .lock()
            .expect("agent seat")
            .as_ref()
            .is_none_or(|s| s.owner != owner)
        {
            return Err("not this node's agent".into());
        }
        if let Some(mut jobs) = report.jobs {
            if jobs.asker.is_empty() {
                return Err("jobs need their asker".into());
            }
            jobs.node_id = self.node_id.clone();
            if let Some(seat) = self.agent.lock().expect("agent seat").as_mut() {
                seat.jobs.insert(jobs.asker.clone(), jobs.clone());
            }
            let asker = jobs.asker.clone();
            let _ = self.events.send(Arc::new(Event::AgentJobs(jobs)));
            // What it is doing changes with them.
            let _ = self
                .events
                .send(Arc::new(Event::AgentPresence(self.agent_presence())));
            return Ok(asker);
        }
        let mut event = report.event.ok_or("no event")?;
        if event.asker.is_empty() || event.conversation_id.is_empty() {
            return Err("an event needs its conversation and asker".into());
        }
        if event.time_ms == 0 {
            event.time_ms = Node::now_ms();
        }
        event.node_id = self.node_id.clone();
        self.job_said(&event).await;
        let id = event.conversation_id.clone();
        let _ = self.events.send(Arc::new(Event::AgentEvent(event)));
        Ok(id)
    }

    /// Keeps a picture in the object store, from any client. Returns its id.
    pub async fn put_object(&self, data: &[u8], content_type: &str) -> Result<String, String> {
        crate::objects::check(data, content_type)?;
        let id = crate::objects::id_of(data);
        let st = self.state.lock().await;
        st.db
            .put_object(&id, content_type, data, crate::objects::keep_for(content_type))
            .map_err(|e| {
                tracing::warn!(error = %e, "couldn't store an object");
                "couldn't store it".to_string()
            })?;
        Ok(id)
    }

    /// An object by id: this node's copy, or else one fetched from a peer, checked and kept. Read on demand (a
    /// route check, an order's acceptance, the browser), so it waits at most `pieces::ON_DEMAND`, as long as a
    /// command, and then stops: the pieces that came are kept, and the link goes back to what the node holds on
    /// board. One read out of time, or a transfer running longer, says the link can't bring objects on demand: for
    /// `pieces::TOO_SLOW` the reads take only what is held, so a plan reading many squares doesn't wait once a
    /// square. What decides uses what is held.
    pub async fn object(&self, id: &str) -> Option<(String, Vec<u8>)> {
        if let Some(held) = self.local_object(id).await {
            return Some(held);
        }
        if self.too_slow.lock().expect("too slow").is_some_and(|at| at.elapsed() < crate::pieces::TOO_SLOW) {
            return None;
        }
        match tokio::time::timeout(crate::pieces::ON_DEMAND, self.load(id)).await {
            Ok(got) => got,
            Err(_) => {
                tracing::info!(id, "an object didn't come in time: reads on demand take what is held for a while");
                *self.too_slow.lock().expect("too slow") = Some(std::time::Instant::now());
                None
            }
        }
    }

    /// Whether this node may move bulk now: on a cable, or with no mesh (MESH_DATA_PLAN.md step 3).
    pub fn carries_bulk(&self) -> bool {
        self.mesh.get().is_none_or(|m| m.carries_bulk())
    }

    /// An object by id, as `object`, for as long as it takes while holders answer: the on-board loader's.
    pub async fn load(&self, id: &str) -> Option<(String, Vec<u8>)> {
        if let Some(held) = self.local_object(id).await {
            return Some(held);
        }
        let mesh = self.mesh.get()?.clone();
        // One fetch of an object at a time: a second asker waits, then finds it held.
        let gate = self.loading.lock().expect("loading").entry(id.to_string()).or_default().clone();
        let got = {
            let _one = gate.lock().await;
            match self.local_object(id).await {
                Some(held) => Err(held),
                None => Ok(mesh.load_object(id).await),
            }
        };
        {
            let mut loading = self.loading.lock().expect("loading");
            if Arc::strong_count(&gate) <= 2 {
                loading.remove(id);
            }
        }
        let (content_type, data) = match got {
            Err(held) => return Some(held),
            Ok(got) => got?,
        };
        // Checked against its id by the fetch; kept, so the next asker here is answered at once.
        {
            let st = self.state.lock().await;
            if let Err(e) = st
                .db
                .put_object(id, &content_type, &data, crate::objects::keep_for(&content_type))
            {
                tracing::warn!(error = %e, "couldn't keep a fetched object");
            }
        }
        if crate::scrub::versioned_type(&content_type) {
            self.verified.lock().expect("verified").insert(id.to_string());
            // A copy that failed its check, now held good again.
            self.clear_raised_alert(&crate::scrub::alert_id(id)).await;
        }
        Some((content_type, data))
    }

    /// An object this node holds itself. One of a versioned source is hashed against its id the first time it is read
    /// after the node starts (CRITICAL_DATA_PLAN.md step 3): bad bytes are dropped, said, and never given out.
    /// The folder holding this node's database; the working folder for one in memory.
    pub fn data_dir(&self) -> &Path {
        self.data_dir.get().map_or(Path::new("."), |p| p.as_path())
    }

    pub async fn local_object(&self, id: &str) -> Option<(String, Vec<u8>)> {
        if !crate::objects::is_id(id) {
            return None;
        }
        let held = {
            let st = self.state.lock().await;
            st.db.object(id).ok().flatten()
        };
        // The planner process reads the node's own database after its (empty) one.
        let held = match (held, self.objects_from.get()) {
            (Some(h), _) => h,
            (None, Some(db)) => db.lock().expect("objects from").object(id).ok().flatten()?,
            (None, None) => return None,
        };
        if !crate::scrub::versioned_type(&held.0) || self.verified.lock().expect("verified").contains(id) {
            return Some(held);
        }
        let (content_type, data) = held;
        let (good, data) = tokio::task::spawn_blocking({
            let id = id.to_string();
            move || (crate::objects::id_of(&data) == id, data)
        })
        .await
        .ok()?;
        if !good {
            self.failed_check(id, &content_type).await;
            return None;
        }
        self.verified.lock().expect("verified").insert(id.to_string());
        Some((content_type, data))
    }

    /// An object whose bytes don't hash to its id: dropped (kept pinned, so it is fetched again), counted against its
    /// source, and said until a good copy is held.
    pub async fn failed_check(&self, id: &str, content_type: &str) {
        let source = {
            let st = self.state.lock().await;
            if let Err(e) = st.db.drop_object(id) {
                tracing::error!(error = %e, "couldn't drop an object that failed its check");
            }
            st.db.pinned_for(id).ok().flatten().unwrap_or_default()
        };
        self.verified.lock().expect("verified").remove(id);
        *self.scrub.lock().expect("scrub").failed.entry(source.clone()).or_default() += 1;
        let what = self.what_object(id, content_type).await;
        tracing::warn!(object = id, what, "held data failed its check; dropped, fetched again");
        self.raise_alert(crate::pb::Alert {
            alert_id: crate::scrub::alert_id(id),
            level: crate::pb::AlertLevel::Caution as i32,
            subject_id: source,
            subject_name: what.clone(),
            rule: "Held data failed its check".into(),
            detail: format!("{}: {what} failed its check; fetched again", self.node_id),
            raised_time: Some(tasks::timestamp(Node::now_ms())),
            ..Default::default()
        })
        .await;
    }

    /// An object in words: "Terrain square N31.25 W7.50" where it is one.
    async fn what_object(&self, id: &str, content_type: &str) -> String {
        if content_type == crate::editions::EDITION_SHEET {
            return "An edition sheet".into();
        }
        let st = self.state.lock().await;
        let square = st
            .store
            .matching(|e| e.source.as_ref().is_some_and(|s| s.terrain.is_some()))
            .into_iter()
            .filter_map(|e| e.source?.terrain)
            .flat_map(|t| t.tiles)
            .find(|t| t.object_id == id);
        match square {
            Some(t) => {
                let ns = if t.lat0 < 0.0 { 'S' } else { 'N' };
                let ew = if t.lon0 < 0.0 { 'W' } else { 'E' };
                format!("Terrain square {ns}{:.2} {ew}{:.2}", t.lat0.abs(), t.lon0.abs())
            }
            None => "A terrain square".into(),
        }
    }

    /// Republishes the asset this node's flight controller flies, as its owner last published it, with what the
    /// flight controller now reports laid over it. Nothing until its owner has published it once.
    pub async fn refresh_flown_asset(&self) {
        let held = {
            let st = self.state.lock().await;
            let Some(mcu) = &st.mcu else { return };
            st.store
                .published(&mcu.asset_id)
                .map(|(o, e)| (o.to_string(), e.clone()))
        };
        let Some((owner, mut entity)) = held else {
            return;
        };
        // A fresh stamp: this is a newer report of the same asset.
        entity.provenance = None;
        let body = Request::PublishEntity(crate::pb::PublishEntity {
            entity: Some(entity),
        });
        if let Err(why) = self.apply_here(ClientRole::Workload, &owner, body).await {
            tracing::debug!(why, "couldn't republish the flown asset");
        }
    }

    /// Where an entity has been, from this node's history if it keeps one, or else from a
    /// gateway it can reach. `owner` is who asks, as for a request.
    pub async fn query_history(
        &self,
        owner: &str,
        q: QueryHistory,
    ) -> Result<HistoryReply, String> {
        if self.history.get().is_some() {
            return self.local_history(q).await;
        }
        let Some(mesh) = self.mesh.get() else {
            return Err(NO_HISTORY.into());
        };
        mesh.query_history(&owner_key(&self.node_id, owner), q)
            .await
    }

    /// Answers a history query from this node's own history.
    pub async fn local_history(&self, q: QueryHistory) -> Result<HistoryReply, String> {
        let rec = self.history.get().ok_or(NO_HISTORY)?.clone();
        let until = if q.until_ms > 0 { q.until_ms } else { i64::MAX };
        let id = q.entity_id.clone();
        let points = tokio::task::spawn_blocking(move || {
            let rec = rec.lock().unwrap_or_else(|e| e.into_inner());
            rec.trail(&id, q.since_ms, until)
        })
        .await
        .map_err(|_| NO_HISTORY.to_string())?
        .map_err(|e| {
            tracing::warn!(error = %e, "couldn't read history");
            NO_HISTORY.to_string()
        })?;
        Ok(HistoryReply {
            request_id: String::new(),
            entity_id: q.entity_id,
            points,
            gateway: self.node_id.clone(),
        })
    }

    /// Applies a request on this node, without routing it: for this node's clients, and for
    /// commands a peer routed here.
    pub async fn apply_here(
        &self,
        role: ClientRole,
        owner: &str,
        body: Request,
    ) -> Result<String, String> {
        // A new order for an asset whose home this is: its route planned (ROUTE_PLANNING_PLAN step 4.2), and refused
        // if no route can be found or the route meets a hard limit (step 3.4). Worked out before the lock is taken
        // for the order, from what this node holds. A route a client sent is never taken.
        let mut body = body;
        if let Request::CreateTask(c) = &mut body {
            c.route = match crate::plans::plan_order(self, c).await {
                Some(Ok(r)) => Some(r),
                Some(Err(why)) => return Err(why),
                None => None,
            };
            if let Some(why) = crate::checks::refusal(self, c).await {
                return Err(why);
            }
            // Ready for the order (MESH_DATA_PLAN.md step 1): its critical data held along the route, here, on the
            // asset's own node. Short, an operator may give it anyway; nobody else may.
            if let Some(route) = &c.route
                && !crate::readiness::may_give_anyway(role, owner, c.confirm_not_ready)
            {
                let points: Vec<(f64, f64)> = route.points.iter().filter_map(|p| p.at.as_ref()).map(|a| (a.lat_deg, a.lon_deg)).collect();
                let ready = crate::readiness::of_route(self, &points).await;
                if !ready.ready() {
                    let name = self.state.lock().await.store.get(&c.assignee_id).and_then(|e| e.aliases).map_or(c.assignee_id.clone(), |a| a.name);
                    return Err(crate::readiness::refusal(&name, &ready));
                }
            }
        }
        let asset = match &body {
            Request::CreateTask(c) if c.route.is_some() => Some(c.assignee_id.clone()),
            _ => None,
        };
        let mut st = self.state.lock().await;
        let done = st.handle(role, owner, body)?;
        let id = done.id.clone();
        self.announce(&mut st, done);
        drop(st);
        if let Some(asset) = asset {
            crate::plans::keep_dump(&asset, &id);
        }
        Ok(id)
    }

    /// A live order's route or proposal changed by this node itself (ROUTE_PLANNING_PLAN step 6.1): written, told to
    /// clients and shared, marked when no operator is heard. `change` says what it did, for the order's history.
    pub(crate) async fn route_change(
        &self,
        task_id: &str,
        change: impl FnOnce(&mut crate::pb::Task) -> Result<String, String>,
    ) -> Result<(), String> {
        let mut st = self.state.lock().await;
        let stamp = tasks::Stamp { by: self.node_id.clone(), at: st.clock.now() };
        let cut_off = !operators_heard(&st);
        let done = st.tasks.route_change(task_id, &stamp, cut_off, change)?;
        st.share_tasks([&done.task]);
        self.announce(&mut st, Outcome::new(task_id, vec![Event::Task(done)]));
        Ok(())
    }

    /// Raises an alert of this node's own making, or updates it, and tells clients and the mesh.
    pub(crate) async fn raise_alert(&self, alert: Alert) {
        let mut st = self.state.lock().await;
        let (alert, created) = st.alerts.publish(alert);
        st.outbound.push(PeerBody::Alert(alert.clone()));
        let mut done = Outcome::new("", vec![Event::Alert { alert, created }]);
        done.dropped_alerts = st.alerts.drain_dropped();
        self.announce(&mut st, done);
    }

    /// Clears an alert of this node's own making, if it is raised.
    pub(crate) async fn clear_raised_alert(&self, id: &str) {
        let mut st = self.state.lock().await;
        if let Some(e) = clear_alert(&mut st, id) {
            self.announce(&mut st, Outcome::new("", vec![e]));
        }
    }

    /// Writes what a change did, tells clients, and sends the mesh what it owes it.
    fn announce(&self, st: &mut State, done: Outcome) {
        st.persist(&done);
        for mut event in done.events {
            if let Event::Link(status) = &mut event {
                *status = self.link_status(st);
            }
            // No receivers is fine.
            let _ = self.events.send(Arc::new(event));
        }
        for body in std::mem::take(&mut st.outbound) {
            let _ = self.replicate.send(Arc::new(body));
        }
    }

    /// A new order's id, "<node>~<ms>": made by this node, so the order is recognised wherever it
    /// goes and however often it is sent. Each is later than the last, even within a millisecond.
    fn order_id(&self) -> String {
        use std::sync::atomic::Ordering;
        let now = Node::now_ms();
        let prev = self
            .last_order_ms
            .try_update(Ordering::SeqCst, Ordering::SeqCst, |last| {
                Some(now.max(last + 1))
            })
            .unwrap_or(now);
        format!("{}{HELD}{}", self.node_id, now.max(prev + 1))
    }

    /// Keeps an order whose asset's node can't be reached, under an id of this node's making, for
    /// `spawn_delivery` to resend. Only this node shows it until the asset's node has it.
    async fn hold_order(&self, owner: &str, order: CreateTask) -> Result<String, String> {
        let spec = order.spec.ok_or("no order")?;
        let id = match order.task_id.is_empty() {
            true => self.order_id(),
            false => order.task_id.clone(),
        };
        let mut st = self.state.lock().await;
        let now = Node::now_ms();
        // An order for later is worth delivering until a while after it starts.
        let from = order
            .start_time
            .as_ref()
            .map_or(now, |s| tasks::ms(s).max(now));
        let deliver_before = order
            .deliver_before
            .as_ref()
            .map(tasks::ms)
            .unwrap_or_else(|| from + tasks::delivery_window(&spec).as_millis() as i64);
        let task = Task {
            task_id: id.clone(),
            assignee_id: order.assignee_id,
            spec: Some(spec),
            status: TaskStatus::Created as i32,
            status_version: 0,
            provenance: Some(provenance(&mut st.clock, owner)),
            create_time: Some(tasks::timestamp(now)),
            deliver_before: Some(tasks::timestamp(deliver_before)),
            delivery_state: DeliveryState::Pending as i32,
            parent_task_id: order.parent_task_id,
            team_id: order.team_id,
            start_time: order.start_time,
            complete_before: order.complete_before,
            plan: Some(route::normalise(order.plan)),
            ..Default::default()
        };
        let stamp = tasks::Stamp {
            by: owner_key(&self.node_id, owner),
            at: st.clock.now(),
        };
        let change = st.tasks.hold(task, &stamp);
        self.announce(&mut st, Outcome::new(id.clone(), vec![Event::Task(change)]));
        Ok(id)
    }

    /// Ends orders that missed their delivery deadline, forgets long-finished ones, and resends
    /// the orders this node holds for nodes it couldn't reach.
    pub async fn deliver_waiting(&self) {
        let now = Node::now_ms();
        let resend = {
            let mut st = self.state.lock().await;
            let me = self.node_id.as_str();
            // Due here: orders for this node's own assets, and those it holds for unreachable nodes.
            let due = st.tasks.waiting(|t| {
                st.entity_home(me, &t.assignee_id).is_none() || st.held_here(&t.task_id)
            });
            let mut events = Vec::new();
            let mut resend = Vec::new();
            // Orders for later whose time has come, and orders past their end, for this node's own assets.
            let stamp = st.node_stamp();
            let own = |t: &Task| {
                st.entity_home(me, &t.assignee_id).is_none() && !st.held_here(&t.task_id)
            };
            let mut timed = Vec::new();
            let started = {
                let heard: std::collections::HashSet<String> = st
                    .tasks
                    .all()
                    .into_iter()
                    .filter(|t| t.status() == TaskStatus::Scheduled)
                    .filter(|t| st.store.heard_since(&t.assignee_id, now - IN_CONTACT_MS))
                    .map(|t| t.assignee_id.clone())
                    .collect();
                let mine: std::collections::HashSet<String> = st
                    .tasks
                    .all()
                    .into_iter()
                    .filter(|t| own(t))
                    .map(|t| t.task_id.clone())
                    .collect();
                let mut c = st.tasks.due(
                    now,
                    |t| mine.contains(&t.task_id),
                    |a| heard.contains(a),
                    &stamp,
                );
                c.extend(st.tasks.overrun(now, |t| mine.contains(&t.task_id), &stamp));
                c
            };
            timed.extend(started);
            if !timed.is_empty() {
                st.share_tasks(timed.iter().map(|c| &c.task));
                events.extend(timed.into_iter().map(Event::Task));
            }
            for task in due {
                let held = st.held_here(&task.task_id);
                let late = task
                    .deliver_before
                    .as_ref()
                    .is_some_and(|t| tasks::ms(t) < now);
                if late {
                    let why = match held {
                        true => "Not delivered: the asset's node was out of reach".to_string(),
                        false => "Not delivered: no contact with the asset".to_string(),
                    };
                    let stamp = st.node_stamp();
                    if let Some(change) =
                        st.tasks
                            .undelivered(&task.task_id, TaskErrorCode::Timeout, why, &stamp)
                    {
                        if !held {
                            st.share_tasks([&change.task]);
                        }
                        events.push(Event::Task(change));
                    }
                } else if held && let Some(home) = st.entity_home(me, &task.assignee_id) {
                    // Less and less often while its node is silent; at once when it is heard again.
                    let up = st.peers.get(&home).is_some_and(|p| p.up);
                    let backoff = st
                        .resends
                        .entry(task.task_id.clone())
                        .or_insert_with(|| Backoff::new(up));
                    if backoff.due(now, up) {
                        resend.push((home, task));
                    }
                }
            }
            // Forget the waits of orders no longer held.
            let held: HashSet<String> = st
                .tasks
                .all()
                .into_iter()
                .filter(|t| st.held_here(&t.task_id))
                .map(|t| t.task_id)
                .collect();
            st.resends.retain(|id, _| held.contains(id));
            let gone = st
                .tasks
                .drop_finished(now, now - tasks::RETENTION.as_millis() as i64);
            if !gone.is_empty()
                && let Err(e) = st
                    .db
                    .batch(|w| gone.iter().try_for_each(|id| w.delete_task(id)))
            {
                tracing::error!(error = %e, "could not forget finished tasks");
            }
            if !events.is_empty() {
                self.announce(&mut st, Outcome::new("", events));
            }
            resend
        };
        let Some(mesh) = self.mesh.get() else { return };
        for (home, task) in resend {
            let by = task.provenance.clone().unwrap_or_default();
            let order = CreateTask {
                assignee_id: task.assignee_id.clone(),
                spec: task.spec.clone(),
                task_id: task.task_id.clone(),
                deliver_before: task.deliver_before,
                parent_task_id: task.parent_task_id.clone(),
                team_id: task.team_id.clone(),
                start_time: task.start_time,
                complete_before: task.complete_before,
                leave_out: Vec::new(),
                plan: task.plan.clone(),
                route: None,
                // Held while its asset's node was out of reach, it was never judged ready: judged now, on arrival.
                confirm_not_ready: false,
            };
            let owner = owner_key(&self.node_id, &by.integration_name);
            match mesh
                .command(&home, &owner, Request::CreateTask(order))
                .await
            {
                // The asset's node has it; its copy, at a higher version, replaces this one.
                Ok(_) => {}
                Err(why) if why == unreachable(&home) => {}
                // It got there and was refused, such as for a contingency the asset is flying.
                Err(why) => {
                    let mut st = self.state.lock().await;
                    let stamp = st.node_stamp();
                    if let Some(change) =
                        st.tasks
                            .undelivered(&task.task_id, TaskErrorCode::Rejected, why, &stamp)
                    {
                        self.announce(&mut st, Outcome::new("", vec![Event::Task(change)]));
                    }
                }
            }
        }
    }

    /// Applies a record from the mesh, owned by `home` (the sender, or the node it was passed on
    /// from). Refused quietly if it isn't `home`'s to write, is this node's own, or is older than
    /// what this node holds; anti-entropy brings whatever is missed.
    /// Applies a record from a peer, as `home`'s. `seal`, the record's (kind, id) and the sealed
    /// message it came in, is kept if the record is accepted, to pass on later.
    pub async fn apply_peer(
        &self,
        home: &str,
        body: PeerBody,
        seal: Option<((i32, String), Vec<u8>)>,
    ) {
        if home == self.node_id {
            return;
        }
        let mut st = self.state.lock().await;
        let done = match st.handle_peer(home, body) {
            Ok(done) => done,
            Err(why) => {
                tracing::debug!(home, why, "peer record refused");
                return;
            }
        };
        st.persist(&done);
        if let Some(((kind, id), bytes)) = seal {
            if let Err(e) = st.db.batch(|w| w.put_seal(kind, &id, &bytes)) {
                tracing::error!(error = %e, "could not store a seal");
            }
            st.seals.insert((kind, id), bytes);
        }
        for mut event in done.events {
            if let Event::Link(status) = &mut event {
                *status = self.link_status(&st);
            }
            let _ = self.events.send(Arc::new(event));
        }
    }

    /// Every durable record this node holds, whoever owns it: what anti-entropy compares.
    /// Positions aren't here; their owners republish them.
    pub async fn records(&self) -> Vec<Record> {
        let st = self.state.lock().await;
        let me = self.node_id.as_str();
        let stamp_of = |p: Option<&Provenance>| {
            p.and_then(|p| p.source_update_time.clone())
                .unwrap_or_default()
        };
        let mut out = Vec::new();
        for (owner, entity) in st.store.all_published() {
            if !entity.no_expiry || is_derived(owner) {
                continue;
            }
            let owner = owner_key(me, owner);
            out.push(Record {
                kind: RecordKind::Entity,
                id: entity.entity_id.clone(),
                stamp: stamp_of(entity.provenance.as_ref()),
                home: node_of(&owner).to_string(),
                body: PeerBody::Entity(PeerEntity {
                    owner,
                    entity: Some(entity.clone()),
                }),
            });
        }
        for (entity_id, field_path, value, by) in st.store.all_corrections() {
            out.push(Record {
                kind: RecordKind::Correction,
                id: format!("{entity_id}|{field_path}"),
                stamp: stamp_of(Some(&by)),
                home: by.source_node_id.clone(),
                body: PeerBody::Correction(PeerCorrection {
                    entity_id,
                    field_path,
                    value: Some(value),
                    provenance: Some(by),
                }),
            });
        }
        for task in st
            .tasks
            .all()
            .into_iter()
            .filter(|t| !st.held_here(&t.task_id))
        {
            out.push(Record {
                kind: RecordKind::Task,
                id: task.task_id.clone(),
                stamp: Hlc {
                    physical_ms: task.status_version,
                    ..Default::default()
                },
                home: st.task_home(me, &task).unwrap_or_else(|| me.to_string()),
                body: PeerBody::Task(task),
            });
        }
        for doc in st.zones.all() {
            out.push(Record {
                kind: RecordKind::Zone,
                id: doc.id.clone(),
                stamp: zones::stamp(doc),
                // Anyone's to edit.
                home: String::new(),
                body: PeerBody::Zone(doc.clone()),
            });
        }
        for doc in st.teams.all() {
            out.push(Record {
                kind: RecordKind::Team,
                id: doc.id.clone(),
                stamp: teams::stamp(doc),
                home: String::new(),
                body: PeerBody::Team(doc.clone()),
            });
        }
        for doc in st.rules.all() {
            out.push(Record {
                kind: RecordKind::Rule,
                id: doc.id.clone(),
                stamp: rules::stamp(doc),
                home: String::new(),
                body: PeerBody::Rule(doc.clone()),
            });
        }
        for doc in st.presets.all() {
            out.push(Record {
                kind: RecordKind::Preset,
                id: doc.id.clone(),
                stamp: presets::stamp(doc),
                home: String::new(),
                body: PeerBody::Preset(doc.clone()),
            });
        }
        if let Some(signed) = &st.revocations {
            out.push(Record {
                kind: RecordKind::Revocations,
                id: "revocations".into(),
                stamp: Hlc {
                    physical_ms: crate::pki::serial(signed),
                    ..Default::default()
                },
                // The CA's, which anyone may pass on.
                home: String::new(),
                body: PeerBody::Revocations(signed.clone()),
            });
        }
        for alert in st.alerts.all() {
            out.push(Record {
                kind: RecordKind::Alert,
                id: alert.alert_id.clone(),
                stamp: alert_stamp(&alert),
                home: st
                    .homes
                    .get(&alert.alert_id)
                    .cloned()
                    .unwrap_or_else(|| me.to_string()),
                body: PeerBody::Alert(alert),
            });
        }
        out
    }

    /// Records a peer coming up or going down and tells subscribers.
    pub async fn peer_changed(&self, node_id: &str, info: PeerInfo) {
        let mut st = self.state.lock().await;
        st.peers.insert(node_id.to_string(), info.clone());
        let _ = self.events.send(Arc::new(Event::Peer {
            node_id: node_id.to_string(),
            info,
        }));
    }

    /// Keeps a revocation list the mesh has checked and taken up.
    pub async fn set_revocations(&self, signed: &SignedRevocations) {
        let mut st = self.state.lock().await;
        if let Err(e) = st.db.batch(|w| w.set_revocations(signed)) {
            tracing::error!(error = %e, "could not store the revocation list");
        }
        st.revocations = Some(signed.clone());
    }

    /// The link as subscribers see it.
    pub fn link_status(&self, st: &State) -> LinkStatus {
        LinkStatus {
            impairment: Some(st.link_for(&self.node_id)),
            cut_nodes: st.cut_nodes(),
            queued: self.queued.load(Ordering::Relaxed),
            syncing: self.syncing.load(Ordering::Relaxed),
            position_interval_ms: self.position_interval_ms.load(Ordering::Relaxed),
            oldest_queued_ms: self.oldest_queued_ms.load(Ordering::Relaxed),
            scope_km: st.scope.map(|s| s.km).unwrap_or(0.0),
            rejected: self.rejected.load(Ordering::Relaxed),
            link_class: self.mesh.get().map_or(0, |m| m.link_class() as i32),
        }
    }

    /// Tells subscribers the link status once the node's link class has changed (MESH_DATA_PLAN.md step 3).
    pub async fn link_class_changed(&self) {
        let st = self.state.lock().await;
        let _ = self.events.send(Arc::new(Event::Link(self.link_status(&st))));
    }

    /// Notes how many records anti-entropy is waiting for, telling subscribers if it changed.
    pub async fn set_syncing(&self, n: u32) {
        if self.syncing.swap(n, Ordering::Relaxed) == n {
            return;
        }
        let st = self.state.lock().await;
        let _ = self
            .events
            .send(Arc::new(Event::Link(self.link_status(&st))));
    }

    /// Notes how much is waiting to go out and how positions are being spaced, telling
    /// subscribers if any of it changed. The oldest wait counts in whole seconds, or it would
    /// change on every tick.
    pub async fn set_rejected(&self, n: u32) {
        if self.rejected.swap(n, Ordering::Relaxed) == n {
            return;
        }
        let st = self.state.lock().await;
        let _ = self
            .events
            .send(Arc::new(Event::Link(self.link_status(&st))));
    }

    pub async fn set_queue(&self, queued: u32, interval_ms: u32, oldest_ms: u32) {
        let oldest_ms = oldest_ms / 1000 * 1000;
        let changed = (self.queued.swap(queued, Ordering::Relaxed) != queued)
            | (self
                .position_interval_ms
                .swap(interval_ms, Ordering::Relaxed)
                != interval_ms)
            | (self.oldest_queued_ms.swap(oldest_ms, Ordering::Relaxed) != oldest_ms);
        if !changed {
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
                let mut entity = p.entity.ok_or("no entity")?;
                let template = entity.ontology.as_ref().map(|o| o.template());
                if template == Some(Template::Geo) {
                    if entity.entity_id.is_empty() {
                        return Err("entity_id is empty".into());
                    }
                    if let Some(why) = zones::invalid(&entity) {
                        return Err(why);
                    }
                    let now = self.clock.now();
                    let by = owner_key(self.clock.node_id(), owner);
                    let doc = zones::edit(self.zones.get(&entity.entity_id), &entity, &by, now);
                    return Ok(self.apply_zone(doc, true));
                }
                if template == Some(Template::Team) {
                    if !operator {
                        return Err(denied());
                    }
                    if entity.entity_id.is_empty() {
                        return Err("entity_id is empty".into());
                    }
                    let now = self.clock.now();
                    let by = owner_key(self.clock.node_id(), owner);
                    let doc = teams::edit(self.teams.get(&entity.entity_id), &entity, &by, now);
                    return Ok(self.apply_team(doc, true));
                }
                if template == Some(Template::Rule) {
                    if !operator {
                        return Err(denied());
                    }
                    if entity.entity_id.is_empty() {
                        return Err("entity_id is empty".into());
                    }
                    let now = self.clock.now();
                    let by = owner_key(self.clock.node_id(), owner);
                    let doc = rules::edit(self.rules.get(&entity.entity_id), &entity, &by, now);
                    return Ok(self.apply_rule(doc, true));
                }
                if template == Some(Template::Preset) {
                    if !operator {
                        return Err(denied());
                    }
                    if entity.entity_id.is_empty() {
                        return Err("entity_id is empty".into());
                    }
                    if let Some(why) = presets::invalid(&entity) {
                        return Err(why);
                    }
                    let now = self.clock.now();
                    let by = owner_key(self.clock.node_id(), owner);
                    let doc =
                        presets::edit(self.presets.get(&entity.entity_id), &entity, &by, now);
                    return Ok(self.apply_preset(doc, true));
                }
                // An operator may also place a track by hand, or mark a point or a landing site, from the map's
                // right-click menu.
                if operator
                    && template != Some(Template::Geo)
                    && template != Some(Template::Track)
                    && template != Some(Template::Point)
                {
                    return Err(denied());
                }
                if let Some(t) = entity
                    .provenance
                    .as_ref()
                    .and_then(|p| p.source_update_time.as_ref())
                {
                    self.clock.observe(t);
                }
                if let Some(mcu) = self.mcu.as_ref().filter(|m| m.asset_id == entity.entity_id) {
                    mcu.overlay(&mut entity);
                }
                let id = entity.entity_id.clone();
                let now = self.clock.now();
                let change = self
                    .store
                    .publish(owner, entity, now)
                    .map_err(|e| e.to_string())?;
                self.share_entity(owner, &change);
                // An asset whose home this is: its report goes in its flight's log, for the refit.
                if template == Some(Template::Asset) && role == ClientRole::Workload {
                    self.fits.observe(&self.vehicles, &change.entity);
                }
                let mut events = vec![Event::Entity(change)];
                // Heard from: the orders that were waiting for it reach it now.
                let stamp = self.node_stamp();
                let delivered = self.tasks.deliver(&id, &stamp);
                self.share_tasks(delivered.iter().map(|c| &c.task));
                events.extend(delivered.into_iter().map(Event::Task));
                // A track of this node's moving into a watched zone sets its rules off.
                if template == Some(Template::Track) {
                    events.extend(self.fire_rules(&id));
                    events.extend(self.judge_identity(&id));
                }
                if matches!(template, Some(Template::Track | Template::Asset)) {
                    events.extend(self.judge_emergency(&id));
                }
                Ok(Outcome::new(id, events))
            }
            Request::SendSetpoint(s) => {
                if operator {
                    return Err(denied());
                }
                let mcu = self.flown(&s.entity_id)?;
                if mcu.contingency() != crate::mcu::wire::Contingency::None {
                    return Err("Contingency active: resume first".into());
                }
                let sp = mcu.setpoint(&s)?;
                mcu.send(crate::mcu::Command::Setpoint(sp))?;
                Ok(Outcome::new(s.entity_id, Vec::new()))
            }
            Request::SetContingency(c) => {
                if !operator {
                    return Err(denied());
                }
                let mcu = self.flown(&c.entity_id)?;
                if c.action() == crate::pb::ContingencyAction::Route {
                    return Err("Its route isn't armed: it is flown whenever one is held".into());
                }
                let action =
                    crate::mcu::contingency_from_pb(c.action()).ok_or("No contingency chosen")?;
                mcu.send(crate::mcu::Command::Arm(action))?;
                Ok(Outcome::new(c.entity_id, Vec::new()))
            }
            Request::ResumeMission(r) => {
                if !operator {
                    return Err(denied());
                }
                let mcu = self.flown(&r.entity_id)?;
                if mcu.contingency() == crate::mcu::wire::Contingency::None && mcu.recovering.is_none() {
                    return Err("Not flying a contingency".into());
                }
                mcu.send(crate::mcu::Command::Resume)?;
                Ok(Outcome::new(r.entity_id, Vec::new()))
            }
            Request::DeleteEntity(d) if self.zones.get(&d.entity_id).is_some() => {
                if !operator {
                    return Err(denied());
                }
                let mut doc = self.zones.get(&d.entity_id).cloned().expect("checked");
                doc.deleted = Some(self.clock.now());
                Ok(self.apply_zone(doc, true))
            }
            Request::DeleteEntity(d) if self.rules.get(&d.entity_id).is_some() => {
                if !operator {
                    return Err(denied());
                }
                let mut doc = self.rules.get(&d.entity_id).cloned().expect("checked");
                doc.deleted = Some(self.clock.now());
                Ok(self.apply_rule(doc, true))
            }
            Request::DeleteEntity(d) if self.presets.get(&d.entity_id).is_some() => {
                if !operator {
                    return Err(denied());
                }
                let mut doc = self.presets.get(&d.entity_id).cloned().expect("checked");
                doc.deleted = Some(self.clock.now());
                Ok(self.apply_preset(doc, true))
            }
            Request::DeleteEntity(d) if self.teams.get(&d.entity_id).is_some() => {
                if !operator {
                    return Err(denied());
                }
                let mut doc = self.teams.get(&d.entity_id).cloned().expect("checked");
                doc.deleted = Some(self.clock.now());
                Ok(self.apply_team(doc, true))
            }
            Request::DeleteEntity(d) => {
                // A track an operator placed by hand is any operator's to remove, not only the screen's that
                // placed it: it goes as its publisher's. Anything else only its publisher removes.
                let holder = match self.store.published(&d.entity_id) {
                    Some((by, e)) if operator && placed_by_operator(e) => by.to_string(),
                    _ => owner.to_string(),
                };
                let change = self
                    .store
                    .delete(&holder, &d.entity_id)
                    .map_err(|e| e.to_string())?;
                // A track gone from the picture has left every zone.
                let left = self.rules.forget(&d.entity_id);
                let stranded = self.clear_stranded(&left, &d.entity_id);
                self.keep_fired();
                self.share_entity(&holder, &change);
                let mut events = vec![Event::Entity(change)];
                // Gone, it no longer answers anything.
                events.extend(self.judge_identity(&d.entity_id));
                events.extend(self.judge_emergency(&d.entity_id));
                events.extend(stranded);
                Ok(Outcome::new(d.entity_id, events))
            }
            Request::OverrideEntity(o) => {
                if !operator {
                    return Err(denied());
                }
                let value = o.value.ok_or("no value")?;
                let mut by = provenance(&mut self.clock, owner);
                // Applied from a suggestion: the record says what it was taken from.
                if !o.reason.is_empty() {
                    by.derived_from = vec![o.reason.chars().take(32).collect()];
                }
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
                let plan = route::normalise(c.plan.clone());
                if let Some(why) = route::invalid(&plan, &self.presets) {
                    return Err(why);
                }
                // Planned by this node before the order got here (`apply_here`), else the direct line.
                let routed = c.route.clone().or_else(|| self.route_for(&c, &plan));
                let spec = c.spec.ok_or("no order")?;
                // Its flight controller has taken over: an order would only wait behind the contingency.
                if self
                    .flown(&c.assignee_id)
                    .is_ok_and(|m| m.contingency() != crate::mcu::wire::Contingency::None)
                {
                    return Err("Contingency active: resume first".into());
                }
                let by = provenance(&mut self.clock, owner);
                let now = Node::now_ms();
                let window = tasks::delivery_window(&spec).as_millis() as i64;
                // An order for later waits here, on the asset's node, until it starts: then it is
                // given as any other, so it goes out on time whatever became of the operator's node.
                let start_ms = c.start_time.as_ref().map(tasks::ms);
                if start_ms.is_some_and(|s| s > now + tasks::MAX_AHEAD_MS) {
                    return Err("More than 7 days ahead".into());
                }
                let from = start_ms.map_or(now, |s| s.max(now));
                // An asset heard from just now has it at once; any other waits until it is heard.
                let order = tasks::NewOrder {
                    id: c.task_id.clone(),
                    now_ms: now,
                    start_ms,
                    complete_before_ms: c.complete_before.as_ref().map(tasks::ms),
                    deliver_before_ms: c.deliver_before.as_ref().map_or(from + window, tasks::ms),
                    delivered: self.store.heard_since(&c.assignee_id, now - IN_CONTACT_MS),
                    parent_task_id: c.parent_task_id.clone(),
                    team_id: c.team_id.clone(),
                    note: String::new(),
                    plan: Some(plan),
                    route: routed,
                };
                let stamp = self.stamp(owner);
                let changes = self
                    .tasks
                    .create(&c.assignee_id, spec, by, order, &stamp)
                    .map_err(|e| e.to_string())?;
                self.share_tasks(changes.iter().map(|c| &c.task));
                // A resend of an order already here changes nothing, and answers with its id.
                let id = changes.last().map_or(c.task_id, |c| c.task.task_id.clone());
                Ok(Outcome::new(
                    id,
                    changes.into_iter().map(Event::Task).collect(),
                ))
            }
            Request::CancelTask(c) => {
                if !operator {
                    return Err(denied());
                }
                let held = self.held_here(&c.task_id);
                let stamp = self.stamp(owner);
                let change = self
                    .tasks
                    .cancel(&c.task_id, &stamp)
                    .map_err(|e| e.to_string())?;
                if !held {
                    self.share_tasks([&change.task]);
                }
                Ok(Outcome::new(c.task_id, vec![Event::Task(change)]))
            }
            Request::DecideRoute(d) => {
                if !operator {
                    return Err(denied());
                }
                let stamp = self.stamp(owner);
                let cut_off = false;
                let change = self
                    .tasks
                    .route_change(&d.task_id, &stamp, cut_off, |t| crate::replan::decide(t, &d))?;
                self.share_tasks([&change.task]);
                Ok(Outcome::new(d.task_id, vec![Event::Task(change)]))
            }
            Request::RescheduleTask(r) => {
                if !operator {
                    return Err(denied());
                }
                let held = self.held_here(&r.task_id);
                let now = Node::now_ms();
                let start = r.start_time.as_ref().map_or(now, tasks::ms);
                let end = r.complete_before.as_ref().map(tasks::ms);
                let stamp = self.stamp(owner);
                let change = self
                    .tasks
                    .reschedule(&r.task_id, start, end, now, held, &stamp)
                    .map_err(|e| e.to_string())?;
                let mut changes = vec![change];
                // Moved to now: it starts here and now, as the sweep would start it when due. One
                // held here starts when it is resent.
                if start <= now && !held {
                    let id = r.task_id.clone();
                    let heard = self
                        .store
                        .heard_since(&changes[0].task.assignee_id, now - IN_CONTACT_MS);
                    changes.extend(self.tasks.due(now, |t| t.task_id == id, |_| heard, &stamp));
                }
                if !held {
                    self.share_tasks(changes.iter().map(|c| &c.task));
                }
                Ok(Outcome::new(
                    r.task_id,
                    changes.into_iter().map(Event::Task).collect(),
                ))
            }
            Request::UpdateTask(u) => {
                if operator {
                    return Err(denied());
                }
                let task = u.task.ok_or("no task")?;
                let stamp = self.stamp(owner);
                let changes = self.tasks.update(task, &stamp).map_err(|e| e.to_string())?;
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
                if s.node.is_empty() {
                    self.link = link;
                    self.outbound.push(PeerBody::Impairment(link));
                } else {
                    self.set_node_link(&s.node, link);
                    self.outbound.push(PeerBody::NodeLink(NodeLink {
                        node: s.node,
                        impairment: Some(link),
                    }));
                }
                Ok(Outcome::new("", vec![Event::Link(LinkStatus::default())]))
            }
            Request::Hello(_) | Request::Subscribe(_) => Err("not a request".into()),
            Request::PublishRevocations(_) => Err("revocations are the mesh's".into()),
            Request::QueryHistory(_) => Err("not a request".into()),
            Request::PutObject(_) | Request::WeatherView(_) => Err("not a request".into()),
            Request::Query(_)
            | Request::AgentAsk(_)
            | Request::AgentReport(_)
            | Request::AgentDecide(_)
            | Request::AgentSteer(_) => Err("not a request".into()),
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

    /// Merges a zone doc in, and shows the result to clients: created, updated, or deleted.
    /// `local` docs are this node's operators' edits, which the mesh is owed.
    fn apply_zone(&mut self, doc: ZoneDoc, local: bool) -> Outcome {
        let id = doc.id.clone();
        let Some(merged) = self.zones.merge(doc) else {
            return Outcome::new(id, Vec::new());
        };
        let change = if zones::is_live(&merged) {
            Some(self.store.set_derived(ZONE_OWNER, zones::entity(&merged)))
        } else {
            self.store.remove_derived(&id)
        };
        if local {
            self.outbound.push(PeerBody::Zone(merged.clone()));
        }
        let mut done = Outcome::new(id, change.into_iter().map(Event::Entity).collect());
        done.zone = Some(merged);
        done
    }

    /// Merges a rule doc in, as `apply_zone` does a zone's.
    fn apply_rule(&mut self, doc: RuleDoc, local: bool) -> Outcome {
        let id = doc.id.clone();
        let was_on = self
            .rules
            .get(&id)
            .is_some_and(|d| rules::is_live(d) && rules::rule(d).enabled);
        let Some(merged) = self.rules.merge(doc) else {
            return Outcome::new(id, Vec::new());
        };
        let on = rules::is_live(&merged) && rules::rule(&merged).enabled;
        if on && !was_on {
            let zone = rules::rule(&merged).zone_id;
            let shape = self
                .zones
                .get(&zone)
                .and_then(|z| z.shape.as_ref())
                .and_then(|f| f.value.clone());
            let inside: Vec<String> = self
                .store
                .snapshot()
                .into_iter()
                .filter(|e| e.ontology.as_ref().map(|o| o.template()) == Some(Template::Track))
                .filter(|e| {
                    let p = e.location.as_ref().and_then(|l| l.position.as_ref());
                    shape
                        .as_ref()
                        .zip(p)
                        .is_some_and(|(s, p)| rules::contains(s, p.lat_deg, p.lon_deg))
                })
                .map(|e| e.entity_id)
                .collect();
            self.rules.arm(&id, inside.iter().map(String::as_str));
            self.keep_fired();
        }
        let change = if rules::is_live(&merged) {
            Some(self.store.set_derived(RULE_OWNER, rules::entity(&merged)))
        } else {
            self.store.remove_derived(&id)
        };
        if local {
            self.outbound.push(PeerBody::Rule(merged.clone()));
        }
        let mut done = Outcome::new(id, change.into_iter().map(Event::Entity).collect());
        done.rule = Some(merged);
        done
    }

    /// Merges a saved route preset's doc in, as `apply_zone` does a zone's.
    fn apply_preset(&mut self, doc: PresetDoc, local: bool) -> Outcome {
        let id = doc.id.clone();
        let Some(merged) = self.presets.merge(doc) else {
            return Outcome::new(id, Vec::new());
        };
        let change = if presets::is_live(&merged) {
            Some(self.store.set_derived(PRESET_OWNER, presets::entity(&merged)))
        } else {
            self.store.remove_derived(&id)
        };
        if local {
            self.outbound.push(PeerBody::Preset(merged.clone()));
        }
        let mut done = Outcome::new(id, change.into_iter().map(Event::Entity).collect());
        done.preset = Some(merged);
        done
    }

    /// What an order's route is planned from (ROUTE_PLANNING_PLAN step 1.2): where its asset is, where it goes, the
    /// built-in preset its plan stands on (Auto's picked) and every setting's value, and when it starts. None for an
    /// order that doesn't go to one place, or an asset that doesn't say where it is.
    pub(crate) fn route_basis(&self, c: &CreateTask, plan: &crate::pb::PlanRequest) -> Option<route::Basis> {
        use crate::pb::task_spec::Spec;
        let asset = self.store.get(&c.assignee_id)?;
        let from = asset.location.as_ref()?.position.clone()?;
        let catalog = asset.task_catalog.clone().unwrap_or_default();
        let to = match c.spec.as_ref()?.spec.as_ref()? {
            Spec::MoveTo(m) => m.point.clone()?,
            Spec::ReturnToBase(_) => catalog.home.clone()?,
            _ => return None,
        };
        let shapes: Vec<(crate::pb::GeoShape, bool)> = self
            .zones
            .all()
            .filter(|d| zones::is_live(d))
            .map(zones::entity)
            .filter_map(|e| {
                let geo = e.geo_details?;
                let hostile = geo.hostile && geo.zone_kind() == crate::pb::ZoneKind::KeepOut;
                Some((e.geo_shape?, hostile))
            })
            .filter(|(_, hostile)| *hostile)
            .collect();
        let rings: Vec<route::Danger> = self
            .store
            .snapshot()
            .into_iter()
            .filter_map(|e| {
                let t = e.target_priority.as_ref()?;
                let p = e.location.as_ref()?.position.as_ref()?;
                (t.threat && t.threat_range_m > 0.0).then_some(route::Danger::Ring {
                    lat: p.lat_deg,
                    lon: p.lon_deg,
                    range_m: t.threat_range_m,
                })
            })
            .collect();
        let dangers = rings
            .into_iter()
            .chain(shapes.iter().map(|(s, _)| route::Danger::Hostile(s)));
        let auto = route::auto_preset(
            (from.lat_deg, from.lon_deg),
            (to.lat_deg, to.lon_deg),
            plan,
            dangers,
        );
        let used = route::effective(plan, &self.presets, auto);
        // A saved preset stands on its base (step 5.1: Route.preset named Auto's pick for one).
        let base = route::base_index(plan, &self.presets, auto);
        let start_ms = c.start_time.as_ref().map_or(0, tasks::ms).max(Node::now_ms());
        Some(route::Basis { from, to, base, used, start_ms, cruise_mps: catalog.cruise_mps })
    }

    /// The direct line for an order, at the asset's altitude and cruise: its route where the asset's node can't plan
    /// one (no performance model, an order from before planning).
    pub(crate) fn route_for(&self, c: &CreateTask, plan: &crate::pb::PlanRequest) -> Option<crate::pb::Route> {
        let b = self.route_basis(c, plan)?;
        Some(route::direct(b.base, &b.from, &b.to, b.cruise_mps, &b.used, b.start_ms, None))
    }

    /// What an order is aimed at, as this node holds it: its track or zone, if it names one.
    fn aimed(&self, spec: &crate::pb::TaskSpec) -> Option<Entity> {
        team_orders::target_id(spec).and_then(|id| self.store.get(id))
    }

    /// Why the asset an order is for can't take it, if this node holds the asset and it can't. One
    /// that advertises no catalog says nothing about itself, and is left to judge for itself.
    fn refusal(&self, c: &CreateTask) -> Option<String> {
        // A plan naming what doesn't exist is refused before anything else, wherever the order goes.
        if let Some(why) = route::invalid(&route::normalise(c.plan.clone()), &self.presets) {
            return Some(why);
        }
        // A job is for the asset's agent, not the asset: `job_refusal` judges it.
        if c.spec.as_ref().and_then(crate::jobs::of_spec).is_some() {
            return None;
        }
        let asset = self
            .store
            .get(&c.assignee_id)
            .filter(|e| capable::is_asset(e) && e.task_catalog.is_some())?;
        let spec = c.spec.as_ref()?;
        let aimed = self.aimed(spec);
        let why = capable::why_not(
            &asset,
            team_orders::type_of(spec),
            target(spec, aimed.as_ref()),
        );
        if why.is_some() {
            return why;
        }
        // Spending an airframe is a person's word, given on the order itself.
        match &spec.spec {
            Some(crate::pb::task_spec::Spec::Engage(e))
                if !e.one_way && capable::munition_for(&asset).is_some_and(|m| m.one_way) =>
            {
                let name = asset.aliases.as_ref().map_or("", |a| a.name.as_str());
                Some(format!("{name} would not come back"))
            }
            _ => None,
        }
    }

    /// How an order to a team splits between its members, or `None` if the assignee isn't a team.
    fn team_split(&self, c: &CreateTask) -> Result<Option<TeamPlan>, String> {
        let Some(doc) = self.teams.get(&c.assignee_id).filter(|d| teams::is_live(d)) else {
            return Ok(None);
        };
        let spec = c.spec.as_ref().ok_or("no order")?;
        let all: Vec<Entity> = teams::members(doc)
            .iter()
            .filter_map(|id| self.store.get(id))
            .collect();
        // Members the order says it isn't for are left out before it is split between the rest.
        let (excluded, members): (Vec<Entity>, Vec<Entity>) = all
            .into_iter()
            .partition(|e| c.leave_out.contains(&e.entity_id));
        let aimed = self.aimed(spec);
        let refs: Vec<&Entity> = members.iter().collect();
        let mut split = if refs.is_empty() {
            team_orders::Split {
                shares: Vec::new(),
                left: Vec::new(),
            }
        } else {
            team_orders::split(spec, &refs, target(spec, aimed.as_ref()))?
        };
        split.left.extend(excluded.iter().map(|e| LeftOut {
            asset_id: e.entity_id.clone(),
            why: "Left out of this order".into(),
        }));
        let name = |e: &Entity| {
            e.aliases
                .as_ref()
                .map(|a| a.name.clone())
                .unwrap_or_default()
        };
        Ok(Some(TeamPlan {
            team: name(&teams::entity(doc)),
            split,
            names: members
                .iter()
                .chain(&excluded)
                .map(|e| (e.entity_id.clone(), name(e)))
                .collect(),
        }))
    }

    /// Runs the rules against one of this node's tracks as it now stands. Each rule it sets off sends
    /// one of this node's assets to investigate it, with the rule as the order's author: the asset the
    /// rule names, or its team's nearest free member; if that one can't go, or the rule names none, the
    /// nearest that can, the order's history saying why. If none can, an alert says so, cleared once
    /// the track leaves the zone.
    fn fire_rules(&mut self, track_id: &str) -> Vec<Event> {
        let Some(track) = self.store.get(track_id) else {
            let left = self.rules.forget(track_id);
            let events = self.clear_stranded(&left, track_id);
            self.keep_fired();
            return events;
        };
        let (fired, left) = {
            let State { rules, zones, .. } = self;
            rules.triggered(&track, |id| {
                zones
                    .get(id)
                    .filter(|z| zones::is_live(z))
                    .and_then(|z| z.shape.as_ref())
                    .and_then(|f| f.value.as_ref())
            })
        };
        let mut events = self.clear_stranded(&left, track_id);
        if track
            .location
            .as_ref()
            .and_then(|l| l.position.as_ref())
            .is_none()
        {
            self.keep_fired();
            return events;
        }
        let track_name = track
            .aliases
            .as_ref()
            .map(|a| a.name.clone())
            .unwrap_or_default();
        for doc in fired {
            let rule = rules::rule(&doc);
            let me = self.clock.node_id().to_string();
            let busy = |id: &str| {
                self.tasks.live_for(id).is_some_and(|t| {
                    matches!(
                        t.spec.as_ref().and_then(|s| s.spec.as_ref()),
                        Some(task_spec::Spec::Investigate(_) | task_spec::Spec::Engage(_))
                    )
                })
            };
            // This node's own assets, nearest first, with why each can't go if it can't.
            let local: Vec<Entity> = self
                .store
                .all_published()
                .filter(|(owner, _)| is_local(&me, owner))
                .filter_map(|(_, e)| self.store.get(&e.entity_id))
                .collect();
            let list = capable::candidates(
                &local,
                crate::pb::TaskType::Investigate,
                capable::Target::Track(&track),
                busy,
            );
            let free = |c: &&crate::pb::Candidate| c.why.is_empty() && !c.busy && !c.offline;
            let name_of = |id: &str| {
                self.store
                    .get(id)
                    .and_then(|e| e.aliases.map(|a| a.name))
                    .filter(|n| !n.is_empty())
                    .unwrap_or_else(|| id.to_string())
            };
            // The rule's own pick: the asset it names, or its team's nearest free member.
            let named: Option<(String, Vec<String>)> = (!rule.responder_id.is_empty()).then(|| {
                let id = &rule.responder_id;
                let members = self
                    .store
                    .get(id)
                    .and_then(|e| e.team)
                    .map(|t| t.member_ids)
                    .unwrap_or_else(|| vec![id.clone()]);
                (name_of(id), members)
            });
            let (asset, note) = match &named {
                None => match list.iter().find(free) {
                    Some(c) => (c.asset_id.clone(), String::new()),
                    None => {
                        events.extend(self.strand(&doc, &rule, &track, &track_name));
                        continue;
                    }
                },
                Some((name, members)) => {
                    match list
                        .iter()
                        .find(|c| members.contains(&c.asset_id) && free(c))
                    {
                        Some(c) => (c.asset_id.clone(), String::new()),
                        None => {
                            // Why the named one can't go, as the operator would want it said.
                            let why = list
                                .iter()
                                .find(|c| members.contains(&c.asset_id))
                                .map(|c| {
                                    if c.offline {
                                        "out of contact".to_string()
                                    } else if c.busy {
                                        "busy".to_string()
                                    } else {
                                        c.why.to_lowercase()
                                    }
                                })
                                .unwrap_or_else(|| "out of reach".to_string());
                            match list.iter().find(free) {
                                Some(c) => (
                                    c.asset_id.clone(),
                                    format!("{name} {why}, sent {}", c.callsign),
                                ),
                                None => {
                                    events.extend(self.strand(&doc, &rule, &track, &track_name));
                                    continue;
                                }
                            }
                        }
                    }
                }
            };
            let owner = format!("{me}/rule:{}", doc.id);
            let spec = crate::pb::TaskSpec {
                spec: Some(task_spec::Spec::Investigate(crate::pb::Investigate {
                    track_id: track_id.to_string(),
                    track_name: track_name.clone(),
                })),
            };
            let now = Node::now_ms();
            let order = tasks::NewOrder {
                now_ms: now,
                deliver_before_ms: now + tasks::delivery_window(&spec).as_millis() as i64,
                delivered: self.store.heard_since(&asset, now - IN_CONTACT_MS),
                note,
                ..Default::default()
            };
            let by = provenance(&mut self.clock, &owner);
            let stamp = self.stamp(&owner);
            match self.tasks.create(&asset, spec, by, order, &stamp) {
                Ok(changes) => {
                    tracing::info!(rule = %doc.id, track = %track_id, asset = %asset, "rule fired");
                    self.share_tasks(changes.iter().map(|c| &c.task));
                    events.extend(changes.into_iter().map(Event::Task));
                }
                Err(e) => tracing::warn!(error = %e, "a rule's order was refused"),
            }
        }
        self.keep_fired();
        events
    }

    /// A new alert's id: its stem and the millisecond it is raised, moved on past any alert already holding it, so
    /// one raised in the same millisecond as another was cleared is a new alert, not the old one overwritten.
    fn fresh_alert_id(&self, stem: &str, now: i64) -> String {
        let taken: std::collections::HashSet<String> = self
            .alerts
            .all()
            .into_iter()
            .filter(|a| a.alert_id.starts_with(stem))
            .map(|a| a.alert_id)
            .collect();
        (now..)
            .map(|t| format!("{stem}{t}"))
            .find(|id| !taken.contains(id))
            .expect("a free millisecond")
    }

    /// A friend's reply on a track called hostile or suspicious (IDENTITY_PLAN step 3): one warning for as long as
    /// both stand, cleared when either changes. Judged where the track is published, as its rules are. A new
    /// mismatch after a cleared one is a new alert, so an old acknowledgement doesn't hide it.
    fn judge_identity(&mut self, track_id: &str) -> Vec<Event> {
        let now = Node::now_ms();
        let track = self.store.get(track_id);
        let mismatch = track
            .as_ref()
            .is_some_and(|t| crate::identity::mismatch(t, now));
        let active = self.alerts.all().into_iter().find(|a| {
            a.subject_id == track_id
                && a.alert_id.starts_with(IFF_ALERT)
                && a.cleared_time.is_none()
        });
        let alert = match (mismatch, active, track) {
            (true, None, Some(t)) => {
                let name = t
                    .aliases
                    .as_ref()
                    .map(|a| a.name.clone())
                    .unwrap_or_default();
                let called = match t.mil_view.as_ref().map(|m| m.disposition()) {
                    Some(crate::pb::Disposition::Suspicious) => "suspicious",
                    _ => "hostile",
                };
                Alert {
                    alert_id: self.fresh_alert_id(&format!("{IFF_ALERT}{track_id}-"), now),
                    level: crate::pb::AlertLevel::Warning as i32,
                    subject_id: track_id.to_string(),
                    subject_name: name,
                    rule: "Friendly IFF".into(),
                    detail: format!("friendly IFF on a {called} track"),
                    raised_time: Some(tasks::timestamp(now)),
                    ..Default::default()
                }
            }
            (false, Some(mut a), _) => {
                a.cleared_time = Some(tasks::timestamp(now));
                a
            }
            _ => return Vec::new(),
        };
        let (alert, created) = self.alerts.publish(alert);
        self.outbound.push(PeerBody::Alert(alert.clone()));
        vec![Event::Alert { alert, created }]
    }

    /// An emergency, by squawk or declared (IDENTITY_PLAN step 4): a warning for as long as it lasts, saying what it
    /// is ("squawking 7700: emergency"), its detail kept up to date. Judged where the entity is published.
    fn judge_emergency(&mut self, id: &str) -> Vec<Event> {
        let now = Node::now_ms();
        let entity = self.store.get(id);
        let emergency = entity.as_ref().and_then(crate::identity::emergency);
        let active = self.alerts.all().into_iter().find(|a| {
            a.subject_id == id
                && a.alert_id.starts_with(EMERGENCY_ALERT)
                && a.cleared_time.is_none()
        });
        let alert = match (emergency, active, entity) {
            (Some(em), None, Some(e)) => Alert {
                alert_id: self.fresh_alert_id(&format!("{EMERGENCY_ALERT}{id}-"), now),
                level: crate::pb::AlertLevel::Warning as i32,
                subject_id: id.to_string(),
                subject_name: e
                    .aliases
                    .as_ref()
                    .map(|a| a.name.clone())
                    .unwrap_or_default(),
                rule: "Emergency".into(),
                detail: em.detail(),
                raised_time: Some(tasks::timestamp(now)),
                ..Default::default()
            },
            (Some(em), Some(mut a), _) if a.detail != em.detail() => {
                a.detail = em.detail();
                a
            }
            (None, Some(mut a), _) => {
                a.cleared_time = Some(tasks::timestamp(now));
                a
            }
            _ => return Vec::new(),
        };
        let (alert, created) = self.alerts.publish(alert);
        self.outbound.push(PeerBody::Alert(alert.clone()));
        vec![Event::Alert { alert, created }]
    }

    /// A rule set off with no asset that can go: an alert, until the track leaves the zone.
    fn strand(
        &mut self,
        doc: &RuleDoc,
        rule: &crate::pb::Rule,
        track: &Entity,
        track_name: &str,
    ) -> Vec<Event> {
        let zone = self
            .zones
            .get(&rule.zone_id)
            .and_then(|z| z.name.as_ref())
            .map(|n| n.value.clone())
            .unwrap_or_default();
        tracing::info!(rule = %doc.id, track = %track.entity_id, "rule fired, but no asset can go");
        let now = tasks::timestamp(Node::now_ms());
        let alert = Alert {
            alert_id: stranded_id(&doc.id, &track.entity_id),
            level: crate::pb::AlertLevel::Caution as i32,
            zone_id: rule.zone_id.clone(),
            subject_id: track.entity_id.clone(),
            subject_name: track_name.to_string(),
            rule: format!("Rule on {zone}"),
            detail: format!("No asset could investigate {track_name}"),
            raised_time: Some(now),
            ..Default::default()
        };
        let (alert, created) = self.alerts.publish(alert);
        self.outbound.push(PeerBody::Alert(alert.clone()));
        vec![Event::Alert { alert, created }]
    }

    /// Clears the alerts of rules that found no asset for a track, once it has left their zones.
    fn clear_stranded(&mut self, rules: &[String], track_id: &str) -> Vec<Event> {
        let mut events = Vec::new();
        for rule in rules {
            let Some(mut alert) = self.alerts.get(&stranded_id(rule, track_id)).cloned() else {
                continue;
            };
            if alert.cleared_time.is_some() {
                continue;
            }
            alert.cleared_time = Some(tasks::timestamp(Node::now_ms()));
            let (alert, created) = self.alerts.publish(alert);
            self.outbound.push(PeerBody::Alert(alert.clone()));
            events.push(Event::Alert { alert, created });
        }
        events
    }

    /// Keeps what the rules have fired for, if it changed, so a restart doesn't fire them again.
    fn keep_fired(&mut self) {
        if let Some(bytes) = self.rules.take_fired()
            && let Err(e) = self.db.set_meta(RULES_FIRED, &bytes)
        {
            tracing::error!(error = %e, "could not keep what the rules fired for");
        }
    }

    /// Merges a team doc in, as `apply_zone` does a zone's.
    fn apply_team(&mut self, doc: TeamDoc, local: bool) -> Outcome {
        let id = doc.id.clone();
        let Some(merged) = self.teams.merge(doc) else {
            return Outcome::new(id, Vec::new());
        };
        let change = if teams::is_live(&merged) {
            Some(self.store.set_derived(TEAM_OWNER, teams::entity(&merged)))
        } else {
            self.store.remove_derived(&id)
        };
        if local {
            self.outbound.push(PeerBody::Team(merged.clone()));
        }
        let mut done = Outcome::new(id, change.into_iter().map(Event::Entity).collect());
        done.team = Some(merged);
        done
    }

    /// The link setting a node works under: its own if it has one, else the group's.
    pub fn link_for(&self, node: &str) -> LinkImpairment {
        self.node_links.get(node).copied().unwrap_or(self.link)
    }

    /// The nodes cut off on their own.
    pub fn cut_nodes(&self) -> Vec<String> {
        self.node_links
            .iter()
            .filter(|(_, l)| l.cut)
            .map(|(n, _)| n.clone())
            .collect()
    }

    fn set_node_link(&mut self, node: &str, link: LinkImpairment) {
        if link == LinkImpairment::default() {
            self.node_links.remove(node);
        } else {
            self.node_links.insert(node.to_string(), link);
        }
    }

    /// Whether this node needs an entity: everything without a position does; a positioned one
    /// must be within the scope's distance of its centre or of one of this node's own assets.
    fn in_scope(&self, e: &Entity) -> bool {
        let Some(scope) = &self.scope else {
            return true;
        };
        let Some(p) = e.location.as_ref().and_then(|l| l.position.as_ref()) else {
            return true;
        };
        let near = |lat: f64, lon: f64| {
            capable::distance_m(p.lat_deg, p.lon_deg, lat, lon) <= scope.km * 1000.0
        };
        if scope.center.is_some_and(|(lat, lon)| near(lat, lon)) {
            return true;
        }
        let me = self.clock.node_id();
        self.store.all_published().any(|(owner, a)| {
            is_local(me, owner)
                && a.ontology.as_ref().map(|o| o.template) == Some(Template::Asset as i32)
                && a.location
                    .as_ref()
                    .and_then(|l| l.position.as_ref())
                    .is_some_and(|q| near(q.lat_deg, q.lon_deg))
        })
    }

    /// Forgets the entities from elsewhere that have left the scope, as this node's assets move.
    fn sweep_scope(&mut self) -> Vec<Event> {
        if self.scope.is_none() {
            return Vec::new();
        }
        let me = self.clock.node_id().to_string();
        let gone: Vec<String> = self
            .store
            .all_published()
            .filter(|(owner, e)| !is_local(&me, owner) && !is_derived(owner) && !self.in_scope(e))
            .map(|(_, e)| e.entity_id.clone())
            .collect();
        gone.iter()
            .filter_map(|id| self.store.remove_derived(id))
            .map(Event::Entity)
            .collect()
    }

    fn share_tasks<'a>(&mut self, tasks: impl IntoIterator<Item = &'a crate::pb::Task>) {
        self.outbound
            .extend(tasks.into_iter().map(|t| PeerBody::Task(t.clone())));
    }

    /// The node an entity's owner is a client of, if it isn't this one.
    /// This node's flight controller, if it flies `entity_id`.
    fn flown(&self, entity_id: &str) -> Result<&crate::mcu::Mcu, String> {
        self.mcu
            .as_ref()
            .filter(|m| m.asset_id == entity_id)
            .ok_or_else(|| "Not flown by a flight controller".to_string())
    }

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

    /// A client of this node, or an operator a command came from, acting on an order now.
    fn stamp(&mut self, owner: &str) -> tasks::Stamp {
        tasks::Stamp {
            by: owner_key(self.clock.node_id(), owner),
            at: self.clock.now(),
        }
    }

    /// This node acting on an order itself: delivering it, or ending it undelivered.
    fn node_stamp(&mut self) -> tasks::Stamp {
        tasks::Stamp {
            by: self.clock.node_id().to_string(),
            at: self.clock.now(),
        }
    }

    /// Whether this node holds the order for an asset node it couldn't reach, and that node
    /// hasn't taken it yet. Such an order is this node's alone: never shared or passed on.
    fn held_here(&self, task_id: &str) -> bool {
        task_id
            .strip_prefix(self.clock.node_id())
            .is_some_and(|rest| rest.starts_with(HELD))
            && !self.homes.contains_key(task_id)
    }

    /// Where a request must be carried out, if not on this node.
    fn home_of(&self, node_id: &str, body: &Request) -> Option<String> {
        match body {
            Request::CreateTask(c) => self.entity_home(node_id, &c.assignee_id),
            Request::CancelTask(c) => {
                // One held here never left: stopping it is this node's business.
                if self.held_here(&c.task_id) {
                    return None;
                }
                let task = self.tasks.get(&c.task_id)?;
                self.task_home(node_id, task)
            }
            Request::RescheduleTask(r) => {
                if self.held_here(&r.task_id) {
                    return None;
                }
                let task = self.tasks.get(&r.task_id)?;
                self.task_home(node_id, task)
            }
            Request::DecideRoute(d) => {
                let task = self.tasks.get(&d.task_id)?;
                self.task_home(node_id, task)
            }
            Request::AcknowledgeAlert(a) => self.homes.get(&a.alert_id).cloned(),
            Request::SetContingency(c) => self.entity_home(node_id, &c.entity_id),
            Request::ResumeMission(r) => self.entity_home(node_id, &r.entity_id),
            _ => None,
        }
    }

    fn handle_peer(&mut self, home: &str, body: PeerBody) -> Result<Outcome, &'static str> {
        let owns = |owner: &str| node_of(owner) == home;
        match body {
            PeerBody::Entity(p) => {
                let entity = p.entity.ok_or("no entity")?;
                if !owns(&p.owner) {
                    return Err("not the owner");
                }
                if !self.in_scope(&entity) {
                    // Out of what this node needs: forget it if it was held.
                    let id = entity.entity_id.clone();
                    let gone = self.store.remove_derived(&id).ok_or("out of scope")?;
                    return Ok(Outcome::new(id, vec![Event::Entity(gone)]));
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
                // Late over a slow link: what has already expired is not shown at all, and an asset whose report is
                // older than the link timeout arrives offline, rather than lit for the moment until the watch notices.
                let now_ms = Node::now_ms();
                let expired = !entity.no_expiry
                    && entity.expiry_time.as_ref().is_some_and(|t| {
                        t.seconds * 1000 + i64::from(t.nanos) / 1_000_000 <= now_ms
                    });
                if expired {
                    return Err("already expired");
                }
                let stale = entity
                    .provenance
                    .as_ref()
                    .and_then(|p| p.source_update_time.as_ref())
                    .is_some_and(|t| (t.physical_ms as i64) < now_ms - LINK_TIMEOUT.as_millis() as i64);
                let change = self
                    .store
                    .publish(&p.owner, entity, now)
                    .map_err(|_| "refused by the store")?;
                let change = match stale {
                    true => self.store.set_connection(&id, ConnectionStatus::Offline).unwrap_or(change),
                    false => change,
                };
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
                // Only the node that owns the assignee writes its tasks.
                let me = self.clock.node_id().to_string();
                let writer = match self.store.published(&task.assignee_id) {
                    Some((owner, _)) => Some(node_of(&owner_key(&me, owner)).to_string()),
                    None => self.homes.get(&id).cloned(),
                };
                if writer.is_some_and(|w| w != home) {
                    return Err("not the task's node");
                }
                // Already forgotten here, or about to be: a peer that hasn't caught up mustn't bring it back.
                let cutoff = Node::now_ms() - tasks::RETENTION.as_millis() as i64;
                if self.tasks.get(&id).is_none()
                    && tasks::is_terminal(task.status())
                    && task
                        .create_time
                        .as_ref()
                        .is_some_and(|t| tasks::ms(t) < cutoff)
                {
                    return Err("finished long ago");
                }
                let change = self.tasks.mirror(task).ok_or("not newer")?;
                self.homes.insert(id.clone(), home.to_string());
                Ok(Outcome::new(id, vec![Event::Task(change)]))
            }
            PeerBody::Correction(c) => {
                let value = c.value.ok_or("no value")?;
                let by = c.provenance.ok_or("no provenance")?;
                if by.source_node_id != home {
                    return Err("not the home node's correction");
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
                self.homes.insert(id.clone(), home.to_string());
                let (alert, created) = self.alerts.publish(alert);
                let mut done = Outcome::new(id, vec![Event::Alert { alert, created }]);
                done.dropped_alerts = self.alerts.drain_dropped();
                Ok(done)
            }
            PeerBody::Zone(doc) => Ok(self.apply_zone(doc, false)),
            PeerBody::Team(doc) => Ok(self.apply_team(doc, false)),
            PeerBody::Rule(doc) => Ok(self.apply_rule(doc, false)),
            PeerBody::Preset(doc) => Ok(self.apply_preset(doc, false)),
            PeerBody::Impairment(link) => {
                self.link = link;
                Ok(Outcome::new("", vec![Event::Link(LinkStatus::default())]))
            }
            PeerBody::NodeLink(l) => {
                self.set_node_link(&l.node, l.impairment.unwrap_or_default());
                Ok(Outcome::new("", vec![Event::Link(LinkStatus::default())]))
            }
            PeerBody::Presence(_)
            | PeerBody::Digest(_)
            | PeerBody::Agent(_)
            | PeerBody::Want(_)
            | PeerBody::Revocations(_) => Err("not a record"),
        }
    }

    /// Writes what `events` changed, in one transaction. A write that fails is logged, not
    /// fatal: the live picture matters more than one lost row.
    fn persist(&mut self, done: &Outcome) {
        self.write(
            &done.events,
            done.correction.as_ref(),
            &done.dropped_alerts,
            done.zone.as_ref(),
            done.team.as_ref(),
            done.rule.as_ref(),
            done.preset.as_ref(),
        );
    }

    fn write(
        &mut self,
        events: &[Event],
        correction: Option<&Correction>,
        dropped_alerts: &[String],
        zone: Option<&ZoneDoc>,
        team: Option<&TeamDoc>,
        rule: Option<&RuleDoc>,
        preset: Option<&PresetDoc>,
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
                            && !is_derived(owner)
                        {
                            w.put_entity(owner, raw)?;
                        }
                    }
                    Event::Task(c) => w.put_task(&c.task)?,
                    Event::Alert { alert, .. } => w.put_alert(alert)?,
                    Event::Peer { .. }
                    | Event::Link(_)
                    | Event::AgentRequest(_)
                    | Event::AgentEvent(_)
                    | Event::AgentPresence(_)
                    | Event::AgentDecision(_)
                    | Event::AgentJobs(_)
                    | Event::AgentSteer(_) => {}
                }
            }
            for id in dropped_alerts {
                w.delete_alert(id)?;
            }
            if let Some(z) = zone {
                w.put_zone(z)?;
            }
            if let Some(t) = team {
                w.put_team(t)?;
            }
            if let Some(r) = rule {
                w.put_rule(r)?;
            }
            if let Some(p) = preset {
                w.put_preset(p)?;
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

/// What a node needs to know about: positioned entities within `km` of `center` or of any of
/// the node's own assets (ARCHITECTURE.md §3). Everything without a position is always in scope.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scope {
    pub km: f64,
    pub center: Option<(f64, f64)>,
}

/// Ground distance in metres, on the flat-earth approximation the map uses at these ranges.
/// The owner the store files zones under: they are derived from docs anyone may edit.
pub const ZONE_OWNER: &str = "*/zones";

/// The owner the store files teams under, as zones.
pub const TEAM_OWNER: &str = "*/teams";

/// The owner the store files rules under, as zones.
pub const RULE_OWNER: &str = "*/rules";

/// The owner the store files saved route presets under, as zones.
pub const PRESET_OWNER: &str = "*/presets";

/// Whether the store's entity under `owner` is derived from a collaborative doc, not published.
pub fn is_derived(owner: &str) -> bool {
    owner == ZONE_OWNER || owner == TEAM_OWNER || owner == RULE_OWNER || owner == PRESET_OWNER
}

/// Whether `owner` is a client of this node. Owners without a node prefix predate the mesh and
/// are local too.
pub fn is_local(node_id: &str, owner: &str) -> bool {
    !owner.contains('/')
        || owner
            .strip_prefix(node_id)
            .is_some_and(|r| r.starts_with('/'))
}

/// Another node in the mesh, as this one sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeerInfo {
    /// "asset", "operator" or "gateway", as its certificate gives it.
    pub role: String,
    pub up: bool,
    /// The node it is reached through when there is no direct link; empty when direct.
    pub via: String,
    /// The CA has revoked it: nothing from it is taken.
    pub revoked: bool,
    /// Events from outside it has dropped, if it is a gateway.
    pub bridge_rejected: u32,
    /// The kind of link it is on now (`LinkClass`, MESH_DATA_PLAN.md step 3).
    pub link_class: i32,
}

/// A durable record as anti-entropy sees it: what it is, how new, whose, and the record itself.
#[derive(Debug, Clone)]
pub struct Record {
    pub kind: RecordKind,
    pub id: String,
    pub stamp: Hlc,
    /// The node that owns it.
    pub home: String,
    pub body: PeerBody,
}

/// How far an alert has got: raised, then cleared, and acknowledged on top. Alerts carry no
/// version, and only move forward through these.
fn alert_stamp(a: &Alert) -> Hlc {
    let ms = |t: &Option<prost_types::Timestamp>| {
        t.as_ref()
            .map(|t| (t.seconds * 1000 + i64::from(t.nanos) / 1_000_000).max(0) as u64)
            .unwrap_or(0)
    };
    Hlc {
        physical_ms: ms(&a.cleared_time).max(ms(&a.raised_time)),
        logical: u32::from(a.acknowledged),
        ..Default::default()
    }
}

/// What a job's agent is handed: the job's words and, for a team's job (NODE_AGENT_PLAN step 6), the team it leads
/// and what the job has done so far under earlier leads.
fn job_text(st: &State, t: &Task, job: &crate::pb::Job) -> String {
    let name = |id: &str| {
        st.store
            .get(id)
            .and_then(|e| e.aliases)
            .map_or(id.to_string(), |a| a.name)
    };
    // The job is the agent's to carry out: nothing happens until it gives the orders (a model reading the job in the
    // picture as an order already running would wait for nothing).
    if !crate::jobs::is_team_job(t) {
        return format!(
            "{}

This is a job for you, {}'s agent: nothing is done until you give {} its orders.",
            job.intent,
            name(&t.assignee_id),
            name(&t.assignee_id)
        );
    }
    let team = st
        .teams
        .get(&t.team_id)
        .and_then(|d| teams::entity(d).aliases)
        .map(|a| a.name)
        .unwrap_or_else(|| "the team".into());
    let members: Vec<String> = job.asset_ids.iter().map(|id| name(id)).collect();
    let mut text = format!(
        "{}\n\nYou lead {team}: {}. Order each member yourself, one asset to an order, within the job's limits.",
        job.intent,
        members.join(", ")
    );
    // Earlier leads' reports, oldest first: the new lead carries on from them.
    let mut before: Vec<(u64, String)> = st
        .tasks
        .all()
        .into_iter()
        .filter(|s| s.parent_task_id == t.parent_task_id && s.task_id != t.task_id)
        .flat_map(|s| {
            let who = name(&s.assignee_id);
            s.history
                .into_iter()
                .filter(|h| h.kind() == crate::pb::TaskLogKind::Report)
                .map(move |h| {
                    let at = h.time.as_ref().map_or(0, |t| t.physical_ms);
                    (at, format!("{who}: {}", h.detail))
                })
        })
        .collect();
    before.sort();
    let taken = t
        .history
        .iter()
        .find(|h| h.kind() == crate::pb::TaskLogKind::Report)
        .map(|h| h.detail.clone());
    if let Some(taken) = taken {
        text.push_str(&format!("\n\n{taken}. You lead now."));
    }
    if !before.is_empty() {
        text.push_str(" What the job has done so far:");
        for (_, line) in before.iter().rev().take(20).rev() {
            text.push_str(&format!("\n- {line}"));
        }
    }
    text
}

/// Clears an alert, if it is raised; the event saying so.
fn clear_alert(st: &mut State, id: &str) -> Option<Event> {
    let mut alert = st
        .alerts
        .get(id)
        .filter(|a| a.cleared_time.is_none())?
        .clone();
    alert.cleared_time = Some(tasks::timestamp(Node::now_ms()));
    let (alert, created) = st.alerts.publish(alert);
    st.outbound.push(PeerBody::Alert(alert.clone()));
    Some(Event::Alert { alert, created })
}

/// A time of day in UTC, "14:02".
fn clock(ms: i64) -> String {
    let minutes = ms.div_euclid(60_000).rem_euclid(1440);
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

/// Whether an agent may take a job in its mode, or what it may only do (NODE_AGENT_PLAN step 4).
fn may_take(agent: &crate::pb::AgentPresence, on_its_own: bool) -> Result<(), String> {
    use crate::pb::AgentAuthority as A;
    match (agent.authority(), on_its_own) {
        (A::Act, _) | (A::Propose, false) => Ok(()),
        (A::Propose, true) => Err("may only propose: give it Ask each".into()),
        _ => Err("may only look".into()),
    }
}

/// Whether an order ended because its end time came, rather than being done, stopped or replaced.
fn timed_out(t: &Task) -> bool {
    t.status() == TaskStatus::DoneOk
        && t.history
            .iter()
            .rev()
            .find(|h| h.kind() == crate::pb::TaskLogKind::Status)
            .is_some_and(|h| h.detail == "Its end time")
}

/// Whether this node hears any operator node: an asset's node that hears none is cut off (NODE_AGENT_PLAN step 5).
pub fn operators_heard(st: &State) -> bool {
    st.peers
        .values()
        .any(|p| p.role == "operator" && p.up && !p.revoked)
}

/// The node an owner key belongs to: "asset-1" for "asset-1/sim".
pub fn node_of(owner: &str) -> &str {
    owner.split('/').next().unwrap_or(owner)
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

/// Removes expired entities once a second, and those that left the scope every five, and
/// announces each as deleted.
pub fn spawn_expiry(node: Arc<Node>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        let mut n: u64 = 0;
        loop {
            tick.tick().await;
            n += 1;
            let mut st = node.state.lock().await;
            let mut events: Vec<Event> = st
                .store
                .expire(Node::now_ms())
                .into_iter()
                .map(Event::Entity)
                .collect();
            if n.is_multiple_of(5) {
                events.extend(st.sweep_scope());
            }
            if events.is_empty() {
                continue;
            }
            st.write(&events, None, &[], None, None, None, None);
            for event in events {
                let _ = node.events.send(Arc::new(event));
            }
        }
    });
}

/// Every two seconds: orders past their delivery deadline end, held ones are resent, and finished
/// ones past the retention are forgotten.
pub fn spawn_delivery(node: Arc<Node>) {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(2));
        loop {
            tick.tick().await;
            node.deliver_waiting().await;
            node.run_jobs().await;
            node.run_leads().await;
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
        // Assets already announced late, so each is announced once a silence.
        let mut late = HashSet::new();
        loop {
            tick.tick().await;
            let now = Node::now_ms();
            let cutoff = (now - timeout.as_millis() as i64).max(0) as u64;
            let mut st = node.state.lock().await;
            let late_cutoff = (now - crate::problems::LATE_MS).max(0) as u64;
            let quiet = st.store.late_assets(late_cutoff);
            late.retain(|id| quiet.iter().any(|(q, _)| q == id));
            for (id, change) in quiet {
                if late.insert(id) {
                    let _ = node.events.send(Arc::new(Event::Entity(change)));
                }
            }
            for id in st.store.silent_assets(cutoff) {
                if let Some(change) = st.store.set_connection(&id, ConnectionStatus::Offline) {
                    let _ = node.events.send(Arc::new(Event::Entity(change)));
                }
            }
        }
    });
}

/// Where the node keeps what its rules have fired for (`Rules::take_fired`).
const RULES_FIRED: &str = "rules.fired";

/// The alert a rule raises when no asset could go for a track: one per rule and track.
/// What a friendly-IFF alert's id starts with: then the track's id and when it was raised.
const IFF_ALERT: &str = "iff-";
/// What an emergency alert's id starts with: then the entity's id and when it was raised.
const EMERGENCY_ALERT: &str = "emg-";

fn stranded_id(rule_id: &str, track_id: &str) -> String {
    format!("rule:{rule_id}:{track_id}")
}

/// A track an operator placed by hand (a MAN-xx): the store stamps its publisher, and an operator's screen
/// (`<node>/browser`) publishes no other tracks.
fn placed_by_operator(e: &Entity) -> bool {
    e.ontology.as_ref().is_some_and(|o| o.template() == Template::Track)
        && e.provenance.as_ref().is_some_and(|p| p.integration_name.rsplit('/').next() == Some("browser"))
}

/// Whether the node's agent may fly a plan (ROUTE_PLANNING_PLAN steps 1.2 and 5.2): judged against its job's plan and
/// bounds; with no job, against the preset it picked as it stands, or the plan of a person's order it replaces (what
/// a person set there stands for the agent too).
pub(crate) fn agent_plan_may(
    st: &State,
    job_id: &str,
    replaces: Option<&crate::pb::Task>,
    proposed: &crate::pb::PlanRequest,
) -> Result<(), String> {
    let range = c2_route::settings::preset_index("range").expect("range");
    let job = st
        .tasks
        .get(job_id)
        .filter(|t| crate::jobs::of(t).is_some())
        .and_then(|t| t.plan.clone());
    let first = route::agent_may(job.as_ref(), proposed, &st.presets, range);
    if first.is_ok() || job.is_some() {
        return first;
    }
    let person = replaces
        .filter(|t| t.history.first().is_some_and(|h| !h.by.contains(" for ")))
        .map(|t| route::normalise(t.plan.clone()));
    match person {
        Some(p) if route::agent_may(Some(&p), proposed, &st.presets, range).is_ok() => Ok(()),
        _ => first,
    }
}
