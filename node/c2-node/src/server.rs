//! The axum app: `/api`, upgrading to the client WebSocket, and `/objects/<id>`, the object store over plain HTTP so
//! an `<img>` can show a picture.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use axum::response::Response;
use axum::routing::get;
use prost::Message as _;
use tokio::net::TcpListener;
use tokio::sync::broadcast::{self, error::RecvError};

use crate::node::{Event, Node};
use crate::pb::LinkStatus;
use crate::pb::{
    Accepted, AlertEvent, ClientMessage, ClientRole, Entity, EntityEvent, EventType, Heartbeat,
    PeerEvent, Rejected, ServerMessage, Subscribe, TaskEvent, Welcome, client_message::Body,
    server_message,
};
use crate::store::ChangeKind;

const HEARTBEAT: Duration = Duration::from_secs(5);
const FLUSH: Duration = Duration::from_millis(100);

pub fn router(node: Arc<Node>) -> Router {
    Router::new()
        .route("/api", get(upgrade))
        .route("/objects/{id}", get(object))
        .route("/terrain/{z}/{x}/{y}", get(terrain_tile))
        .with_state(node)
}

/// A map terrain tile, `/terrain/{z}/{x}/{y}.png` (TERRAIN_PLAN.md step 4): 404 where this node has no terrain to
/// give, 503 while its squares are made. A made tile never changes for its dataset (the browser's URL names it).
async fn terrain_tile(
    Path((z, x, y)): Path<(u8, u32, String)>,
    State(node): State<Arc<Node>>,
    headers: axum::http::HeaderMap,
) -> Response {
    use crate::weather::maptiles::{NoTile, tile};
    let Some(y) = y.strip_suffix(".png").and_then(|y| y.parse::<u32>().ok()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let mut response = match tile(&node, z, x, y).await {
        Ok((png, true)) => (
            [
                (header::CONTENT_TYPE, "image/png"),
                (header::CACHE_CONTROL, "public, max-age=86400"),
            ],
            png,
        )
            .into_response(),
        // Part of it drawn flat for want of data (TERRAIN_PLAN.md step 5): said, and never kept, so it is asked again.
        Ok((png, false)) => (
            [
                (header::CONTENT_TYPE, "image/png"),
                (header::CACHE_CONTROL, "no-store"),
                (header::HeaderName::from_static("x-terrain"), "partial"),
                (header::ACCESS_CONTROL_EXPOSE_HEADERS, "x-terrain"),
            ],
            png,
        )
            .into_response(),
        Err(why) => {
            let status = if why == NoTile::Wait { StatusCode::SERVICE_UNAVAILABLE } else { StatusCode::NOT_FOUND };
            (status, [(header::CACHE_CONTROL, "no-store")]).into_response()
        }
    };
    allow_local(&mut response, &headers);
    response
}

/// Lets a page on this machine (the web app on its own port) read the answer by script; a page from anywhere else
/// may not.
fn allow_local(response: &mut Response, headers: &axum::http::HeaderMap) {
    if let Some(origin) = headers.get(header::ORIGIN).filter(|o| local_origin(o.as_bytes())) {
        response.headers_mut().insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin.clone());
        response.headers_mut().insert(header::VARY, header::HeaderValue::from_static("Origin"));
    }
}

/// An object by id. Its bytes never change, so the browser may keep it for good.
async fn object(
    Path(id): Path<String>,
    State(node): State<Arc<Node>>,
    headers: axum::http::HeaderMap,
) -> Response {
    match node.object(&id).await {
        Some((content_type, data)) => {
            let mut response = (
                [
                    (header::CONTENT_TYPE, content_type),
                    (
                        header::CACHE_CONTROL,
                        "public, max-age=31536000, immutable".to_string(),
                    ),
                    (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
                ],
                data,
            )
                .into_response();
            // A source's snapshot is read by script.
            allow_local(&mut response, &headers);
            response
        }
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Whether a page's origin is this machine: http://localhost or http://127.0.0.1, any port.
fn local_origin(origin: &[u8]) -> bool {
    let Ok(o) = std::str::from_utf8(origin) else {
        return false;
    };
    let host = o.strip_prefix("http://").unwrap_or("");
    let host = host.rsplit_once(':').map_or(host, |(h, port)| {
        if port.bytes().all(|b| b.is_ascii_digit()) {
            h
        } else {
            ""
        }
    });
    host == "localhost" || host == "127.0.0.1"
}

pub async fn serve(listener: TcpListener, node: Arc<Node>) -> std::io::Result<()> {
    serve_until(listener, node, std::future::pending()).await
}

pub async fn serve_until(
    listener: TcpListener,
    node: Arc<Node>,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> std::io::Result<()> {
    axum::serve(listener, router(node))
        .with_graceful_shutdown(shutdown)
        .await
}

async fn upgrade(ws: WebSocketUpgrade, State(node): State<Arc<Node>>) -> Response {
    ws.on_upgrade(move |socket| connection(socket, node))
}

fn encode(body: server_message::Body) -> Message {
    Message::Binary(ServerMessage { body: Some(body) }.encode_to_vec().into())
}

/// The next client message; `None` when the socket is closed or broken.
async fn read(socket: &mut WebSocket) -> Option<ClientMessage> {
    loop {
        match socket.recv().await? {
            Ok(Message::Binary(b)) => return ClientMessage::decode(&b[..]).ok(),
            Ok(Message::Close(_)) | Err(_) => return None,
            Ok(_) => {}
        }
    }
}

type Out = Vec<server_message::Body>;

fn entity_event(kind: EventType, entity: Entity) -> server_message::Body {
    server_message::Body::EntityEvent(EntityEvent {
        r#type: kind as i32,
        entity: Some(entity),
    })
}

fn peer_event(node_id: &str, info: &crate::node::PeerInfo) -> server_message::Body {
    server_message::Body::PeerEvent(PeerEvent {
        node_id: node_id.to_string(),
        role: info.role.clone(),
        up: info.up,
        via: info.via.clone(),
        revoked: info.revoked,
        bridge_rejected: info.bridge_rejected,
        link_class: info.link_class,
    })
}

fn kind_of(created: bool) -> EventType {
    if created {
        EventType::Created
    } else {
        EventType::Update
    }
}

/// What one connection has asked to receive, and what it has been sent.
struct Sub {
    templates: Vec<i32>,
    components: Vec<String>,
    rate: Duration,
    tasks: bool,
    alerts: bool,
    /// Entities this connection has been told about.
    sent: HashSet<String>,
    /// Per entity: when it was last sent, and the newest update held back by the rate limit.
    limited: HashMap<String, (Instant, Option<Entity>)>,
}

impl Sub {
    fn new(s: &Subscribe) -> Sub {
        Sub {
            templates: s.templates.clone(),
            components: s.components.clone(),
            rate: Duration::from_millis(u64::from(s.rate_limit_ms)),
            tasks: s.tasks,
            alerts: s.alerts,
            sent: HashSet::new(),
            limited: HashMap::new(),
        }
    }

    fn matches(&self, e: &Entity) -> bool {
        let template = e.ontology.as_ref().map(|o| o.template).unwrap_or_default();
        self.templates.is_empty() || self.templates.contains(&template)
    }

    fn trimmed(&self, mut e: Entity) -> Entity {
        if !self.components.is_empty() {
            trim(&mut e, &self.components);
        }
        e
    }

    /// Everything that matches now as PREEXISTING, and a delete for whatever the old subscription
    /// had sent that this one doesn't want.
    /// What a new subscription starts from: everything it matches, the peers, and `link`, the
    /// node's link status as it is now.
    fn snapshot(&mut self, st: &crate::node::State, old: Option<&Sub>, link: LinkStatus) -> Out {
        let mut out = Out::new();
        for e in st.store.snapshot() {
            if self.matches(&e) {
                self.sent.insert(e.entity_id.clone());
                out.push(entity_event(EventType::Preexisting, self.trimmed(e)));
            }
        }
        if let Some(old) = old {
            for id in old.sent.difference(&self.sent) {
                let gone = Entity {
                    entity_id: id.clone(),
                    ..Default::default()
                };
                out.push(entity_event(EventType::Deleted, gone));
            }
        }
        for (node_id, info) in &st.peers {
            out.push(peer_event(node_id, info));
        }
        out.push(server_message::Body::LinkStatus(link));
        if self.tasks {
            for task in st.tasks.all() {
                out.push(server_message::Body::TaskEvent(TaskEvent {
                    r#type: EventType::Preexisting as i32,
                    task: Some(task),
                }));
            }
        }
        if self.alerts {
            for alert in st.alerts.all() {
                out.push(server_message::Body::AlertEvent(AlertEvent {
                    r#type: EventType::Preexisting as i32,
                    alert: Some(alert),
                }));
            }
        }
        out
    }

    fn on_event(&mut self, event: &Event) -> Out {
        let mut out = Out::new();
        match event {
            Event::Entity(change) => {
                let e = &change.entity;
                if change.kind == ChangeKind::Deleted {
                    self.limited.remove(&e.entity_id);
                    if self.sent.remove(&e.entity_id) {
                        out.push(entity_event(EventType::Deleted, self.trimmed(e.clone())));
                    }
                    return out;
                }
                if !self.matches(e) {
                    return out;
                }
                let created =
                    change.kind == ChangeKind::Created || !self.sent.contains(&e.entity_id);
                let entity = self.trimmed(e.clone());
                if !created
                    && !self.rate.is_zero()
                    && let Some((last, pending)) = self.limited.get_mut(&entity.entity_id)
                    && last.elapsed() < self.rate
                {
                    *pending = Some(entity);
                    return out;
                }
                self.sent.insert(entity.entity_id.clone());
                self.limited
                    .insert(entity.entity_id.clone(), (Instant::now(), None));
                out.push(entity_event(kind_of(created), entity));
            }
            Event::Task(change) if self.tasks => {
                out.push(server_message::Body::TaskEvent(TaskEvent {
                    r#type: kind_of(change.created) as i32,
                    task: Some(change.task.clone()),
                }));
            }
            Event::Alert { alert, created } if self.alerts => {
                out.push(server_message::Body::AlertEvent(AlertEvent {
                    r#type: kind_of(*created) as i32,
                    alert: Some(alert.clone()),
                }));
            }
            Event::Peer { node_id, info } => out.push(peer_event(node_id, info)),
            Event::Link(status) => out.push(server_message::Body::LinkStatus(status.clone())),
            _ => {}
        }
        out
    }

    /// Sends the held-back updates whose window has passed, so the latest state always arrives.
    fn flush(&mut self) -> Out {
        let mut out = Out::new();
        for (last, pending) in self.limited.values_mut() {
            if last.elapsed() >= self.rate
                && let Some(entity) = pending.take()
            {
                *last = Instant::now();
                out.push(entity_event(EventType::Update, entity));
            }
        }
        out
    }
}

/// Clears every component not named. The header fields are never trimmed.
fn trim(e: &mut Entity, keep: &[String]) {
    let wanted = |name: &str| keep.iter().any(|k| k == name);
    macro_rules! clear {
        ($($field:ident),*) => {
            $(if !wanted(stringify!($field)) { e.$field = None; })*
        };
    }
    clear!(
        ontology,
        aliases,
        mil_view,
        location,
        health,
        power_state,
        sensors,
        tracked,
        overrides,
        geo_shape,
        geo_details,
        task_catalog,
        telemetry
    );
}

async fn recv_event(
    rx: &mut Option<broadcast::Receiver<Arc<Event>>>,
) -> Result<Arc<Event>, RecvError> {
    match rx {
        Some(rx) => rx.recv().await,
        None => std::future::pending().await,
    }
}

async fn send_all(socket: &mut WebSocket, out: Out) -> bool {
    for body in out {
        if socket.send(encode(body)).await.is_err() {
            return false;
        }
    }
    true
}

/// Whether a request changes something, rather than asking or looking.
fn is_change(body: &Body) -> bool {
    !matches!(
        body,
        Body::Hello(_)
            | Body::Subscribe(_)
            | Body::Query(_)
            | Body::QueryHistory(_)
            | Body::AgentAsk(_)
            | Body::AgentReport(_)
            | Body::AgentDecide(_)
            | Body::AgentSteer(_)
    )
}

fn reject(request_id: &str, reason: &str) -> server_message::Body {
    server_message::Body::Rejected(Rejected {
        request_id: request_id.to_string(),
        reason: reason.to_string(),
    })
}

fn accept(request_id: String, id: String) -> server_message::Body {
    server_message::Body::Accepted(Accepted {
        request_id,
        id,
        left_out: Vec::new(),
    })
}

async fn connection(mut socket: WebSocket, node: Arc<Node>) {
    let Some(ClientMessage {
        body: Some(Body::Hello(hello)),
        ..
    }) = read(&mut socket).await
    else {
        return;
    };
    let role = hello.role();
    if role == ClientRole::Unspecified {
        return;
    }
    // The owner key for everything this client publishes, unique across the mesh.
    let owner = format!("{}/{}", node.node_id, hello.name);
    tracing::info!(name = %owner, ?role, "client connected");
    // One agent a node: a second is told why and turned away.
    if role == ClientRole::Agent
        && let Err(why) = node.seat_agent(&owner, &hello)
    {
        let _ = socket.send(encode(reject("", &why))).await;
        tracing::warn!(name = %owner, %why, "agent turned away");
        return;
    }
    let time = node.state.lock().await.clock.now();
    let welcome = Welcome {
        node_id: node.node_id.clone(),
        time: Some(time),
        role: node.role.get().cloned().unwrap_or_default(),
    };
    if socket
        .send(encode(server_message::Body::Welcome(welcome)))
        .await
        .is_err()
    {
        return;
    }

    let mut sub: Option<Sub> = None;
    let mut rx: Option<broadcast::Receiver<Arc<Event>>> = None;
    let mut beat = tokio::time::interval_at(tokio::time::Instant::now() + HEARTBEAT, HEARTBEAT);
    let mut flush = tokio::time::interval(FLUSH);
    // Queries' answers, as each is worked out.
    let (answers_tx, mut answers) = tokio::sync::mpsc::unbounded_channel::<server_message::Body>();

    loop {
        let out: Out = tokio::select! {
            msg = read(&mut socket) => {
                let Some(msg) = msg else { break };
                let Some(body) = msg.body else { continue };
                match body {
                    Body::Hello(_) => vec![reject(&msg.request_id, "already said hello")],
                    Body::Subscribe(s) => {
                        let mut new = Sub::new(&s);
                        let (mut out, new_rx) = {
                            let st = node.state.lock().await;
                            let new_rx = node.events.subscribe();
                            let link = node.link_status(&st);
                            (new.snapshot(&st, sub.as_ref(), link), new_rx)
                        };
                        out.extend(node.agent_presences().into_iter().map(server_message::Body::AgentPresence));
                        if let Some(mut jobs) = node.agent_jobs(&owner) {
                            jobs.node_id = node.node_id.clone();
                            out.push(server_message::Body::AgentJobs(jobs));
                        }
                        out.extend(node.remote_agent_jobs(&owner).into_iter().map(server_message::Body::AgentJobs));
                        sub = Some(new);
                        rx = Some(new_rx);
                        out.push(accept(msg.request_id, String::new()));
                        out
                    }
                    Body::QueryHistory(q) => match node.query_history(&owner, q).await {
                        Ok(mut reply) => {
                            reply.request_id = msg.request_id;
                            vec![server_message::Body::HistoryReply(reply)]
                        }
                        Err(reason) => vec![reject(&msg.request_id, &reason)],
                    },
                    // An agent's change, for the operator whose ask it is (`agent_change` holds the limits).
                    body if role == ClientRole::Agent && is_change(&body) => {
                        match node.agent_change(&owner, &msg.on_behalf_of, body).await {
                            Ok((id, left_out)) => vec![server_message::Body::Accepted(Accepted {
                                request_id: msg.request_id,
                                id,
                                left_out,
                            })],
                            Err(reason) => vec![reject(&msg.request_id, &reason)],
                        }
                    }
                    Body::AgentDecide(d) if role == ClientRole::Operator => match node.decide_for_agent_at(&owner, d).await {
                        Ok(id) => vec![accept(msg.request_id, id)],
                        Err(reason) => vec![reject(&msg.request_id, &reason)],
                    },
                    // An order is planned on its asset's node before it is taken (ROUTE_PLANNING_PLAN step 4.2), seconds
                    // away: worked out beside the connection like a query, so the heartbeat and the picture keep coming
                    // and the client doesn't take the node for gone. So are a stop and a new time, which wait on the
                    // asset's node too.
                    Body::CreateTask(c) => {
                        let (node, answers, owner) = (node.clone(), answers_tx.clone(), owner.clone());
                        tokio::spawn(async move {
                            let body = match node.order(role, &owner, c).await {
                                Ok((id, left_out)) => server_message::Body::Accepted(Accepted { request_id: msg.request_id, id, left_out }),
                                Err(reason) => reject(&msg.request_id, &reason),
                            };
                            let _ = answers.send(body);
                        });
                        Vec::new()
                    }
                    Body::RescheduleTask(r) => {
                        let (node, answers, owner) = (node.clone(), answers_tx.clone(), owner.clone());
                        tokio::spawn(async move {
                            let body = match node.reschedule(role, &owner, r).await {
                                Ok(id) => accept(msg.request_id, id),
                                Err(reason) => reject(&msg.request_id, &reason),
                            };
                            let _ = answers.send(body);
                        });
                        Vec::new()
                    }
                    Body::CancelTask(c) => {
                        let (node, answers, owner) = (node.clone(), answers_tx.clone(), owner.clone());
                        tokio::spawn(async move {
                            let body = match node.apply(role, &owner, Body::CancelTask(c)).await {
                                Ok(id) => accept(msg.request_id, id),
                                Err(reason) => reject(&msg.request_id, &reason),
                            };
                            let _ = answers.send(body);
                        });
                        Vec::new()
                    }
                    Body::AgentSteer(s) if role == ClientRole::Operator => match node.steer_agent_at(&owner, s).await {
                        Ok(id) => vec![accept(msg.request_id, id)],
                        Err(reason) => vec![reject(&msg.request_id, &reason)],
                    },
                    Body::AgentAsk(a) if role == ClientRole::Operator => match node.ask_agent_at(&owner, a).await {
                        Ok(id) => vec![accept(msg.request_id, id)],
                        Err(reason) => vec![reject(&msg.request_id, &reason)],
                    },
                    Body::AgentReport(r) if role == ClientRole::Agent => match node.agent_report(&owner, r).await {
                        Ok(id) => vec![accept(msg.request_id, id)],
                        Err(reason) => vec![reject(&msg.request_id, &reason)],
                    },
                    Body::AgentAsk(_) | Body::AgentReport(_) | Body::AgentDecide(_) | Body::AgentSteer(_) => {
                        vec![reject(&msg.request_id, "not allowed for this role")]
                    }
                    // Worked out beside the connection: a reach can take seconds, and the heartbeat and the picture
                    // must keep coming meanwhile, or the client takes the node for gone and the answer is lost.
                    Body::Query(q) => {
                        let (node, answers) = (node.clone(), answers_tx.clone());
                        let agent = role == ClientRole::Agent;
                        tokio::spawn(async move {
                            let asked = agent.then(|| q.clone());
                            let body = match node.query(q).await {
                                Ok(mut reply) => {
                                    // An agent's plan is judged against its authority, route by route (step 5.2).
                                    if let Some(q) = &asked {
                                        node.judge_for_agent(q, &mut reply).await;
                                    }
                                    reply.request_id = msg.request_id;
                                    server_message::Body::QueryReply(reply)
                                }
                                Err(reason) => reject(&msg.request_id, &reason),
                            };
                            let _ = answers.send(body);
                        });
                        Vec::new()
                    }
                    body => match node.apply(role, &owner, body).await {
                        Ok(id) => vec![accept(msg.request_id, id)],
                        Err(reason) => vec![reject(&msg.request_id, &reason)],
                    },
                }
            }
            event = recv_event(&mut rx) => match event {
                // A conversation goes only where it belongs: asks to the agent, steps to the asker.
                Ok(event) => match &*event {
                    Event::AgentRequest(r) if role == ClientRole::Agent => {
                        vec![server_message::Body::AgentRequest(r.clone())]
                    }
                    Event::AgentEvent(e) if e.asker == owner => {
                        vec![server_message::Body::AgentEvent(e.clone())]
                    }
                    Event::AgentDecision(d) if role == ClientRole::Agent => {
                        vec![server_message::Body::AgentDecision(d.clone())]
                    }
                    Event::AgentJobs(j) if j.asker == owner => {
                        vec![server_message::Body::AgentJobs(j.clone())]
                    }
                    Event::AgentSteer(s) if role == ClientRole::Agent => {
                        vec![server_message::Body::AgentSteer(s.clone())]
                    }
                    Event::AgentRequest(_)
                    | Event::AgentEvent(_)
                    | Event::AgentDecision(_)
                    | Event::AgentJobs(_)
                    | Event::AgentSteer(_) => Vec::new(),
                    Event::AgentPresence(p) => vec![server_message::Body::AgentPresence(p.clone())],
                    _ => sub.as_mut().map(|s| s.on_event(&event)).unwrap_or_default(),
                },
                // Fell too far behind: the client reconnects and gets a fresh snapshot.
                Err(_) => break,
            },
            _ = beat.tick() => {
                let time = node.state.lock().await.clock.now();
                vec![server_message::Body::Heartbeat(Heartbeat { time: Some(time) })]
            }
            _ = flush.tick() => sub.as_mut().map(Sub::flush).unwrap_or_default(),
            Some(answer) = answers.recv() => vec![answer],
        };
        if !send_all(&mut socket, out).await {
            break;
        }
    }
    if role == ClientRole::Agent {
        node.unseat_agent(&owner);
    }
    tracing::info!(name = %owner, "client disconnected");
}

#[cfg(test)]
mod tests {
    use super::local_origin;

    #[test]
    fn only_this_machine_may_read_objects_by_script() {
        assert!(local_origin(b"http://localhost:5173"));
        assert!(local_origin(b"http://127.0.0.1:5180"));
        assert!(local_origin(b"http://localhost"));
        assert!(!local_origin(b"https://evil.example"));
        assert!(!local_origin(b"http://localhost.evil.example:80"));
        assert!(!local_origin(b"http://127.0.0.1:80@evil"));
    }
}
