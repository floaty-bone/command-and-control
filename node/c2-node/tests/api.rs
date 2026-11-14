//! The WebSocket API end to end: real clients against `serve` on a free port.

use std::collections::VecDeque;
use std::net::SocketAddr;
use std::time::Duration;

use c2_node::node::Node;
use c2_node::pb::{
    AcknowledgeAlert, Alert, Aliases, ClientMessage, ClientRole, ConnectionStatus, CreateTask,
    EventType, Health, Hello, Hold, Location, Ontology, PublishAlert, PublishEntity, ServerMessage,
    Subscribe, Task, TaskSpec, TaskStatus, Template, UpdateTask, client_message::Body,
    server_message::Body as Down, task_spec,
};
use c2_node::pb::{
    AgentAsk, AgentAuthority, AgentEvent, AgentEventKind, AgentJob, AgentJobState, AgentJobs,
    AgentMode, AgentReport, Entity, Provenance,
};
use futures_util::{SinkExt, StreamExt};
use prost::Message as _;
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream, connect_async};

async fn start() -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(c2_node::server::serve(listener, Node::new("test")));
    addr
}

struct Client {
    ws: WebSocketStream<MaybeTlsStream<TcpStream>>,
    backlog: VecDeque<Down>,
    next: u32,
    /// For an agent: the operator it acts for, sent with each request.
    acting_for: String,
}

impl Client {
    async fn connect(addr: SocketAddr, role: ClientRole, name: &str) -> Client {
        // An agent qualified to act, unless a test says otherwise.
        let authority = match role {
            ClientRole::Agent => AgentAuthority::Act,
            _ => AgentAuthority::Unspecified,
        };
        Client::connect_as(addr, role, name, authority).await
    }

    async fn connect_as(
        addr: SocketAddr,
        role: ClientRole,
        name: &str,
        authority: AgentAuthority,
    ) -> Client {
        let (ws, _) = connect_async(format!("ws://{addr}/api")).await.unwrap();
        let mut c = Client {
            ws,
            backlog: VecDeque::new(),
            next: 0,
            acting_for: String::new(),
        };
        c.send(
            "",
            Body::Hello(Hello {
                role: role as i32,
                name: name.into(),
                model: if role == ClientRole::Agent {
                    "script".into()
                } else {
                    String::new()
                },
                authority: authority as i32,
                score: 0,
                total: 0,
                qualification: String::new(),
            }),
        )
        .await;
        assert!(matches!(c.recv().await, Some(Down::Welcome(_))));
        c
    }

    async fn send(&mut self, request_id: &str, body: Body) {
        let m = ClientMessage {
            request_id: request_id.into(),
            body: Some(body),
            on_behalf_of: self.acting_for.clone(),
        };
        self.ws
            .send(Message::Binary(m.encode_to_vec().into()))
            .await
            .unwrap();
    }

    async fn read_wire(&mut self) -> Option<Down> {
        loop {
            match self.ws.next().await? {
                Ok(Message::Binary(b)) => {
                    let body = ServerMessage::decode(&b[..]).unwrap().body.unwrap();
                    if !matches!(body, Down::Heartbeat(_)) {
                        return Some(body);
                    }
                }
                Ok(Message::Close(_)) | Err(_) => return None,
                Ok(_) => {}
            }
        }
    }

    async fn recv(&mut self) -> Option<Down> {
        if let Some(m) = self.backlog.pop_front() {
            return Some(m);
        }
        self.read_wire().await
    }

    /// The next message, or None if nothing arrives within `ms`.
    async fn recv_within(&mut self, ms: u64) -> Option<Down> {
        tokio::time::timeout(Duration::from_millis(ms), self.recv())
            .await
            .ok()
            .flatten()
    }

    /// Sends a request and returns Ok(id) or Err(reason); events that arrive first are kept.
    async fn request(&mut self, body: Body) -> Result<String, String> {
        self.next += 1;
        let id = format!("r{}", self.next);
        self.send(&id, body).await;
        loop {
            match self.read_wire().await.expect("connection closed") {
                Down::Accepted(a) if a.request_id == id => return Ok(a.id),
                Down::Rejected(r) if r.request_id == id => return Err(r.reason),
                other => self.backlog.push_back(other),
            }
        }
    }

    async fn subscribe(&mut self, s: Subscribe) {
        self.request(Body::Subscribe(s)).await.unwrap();
    }

    async fn entity_event(&mut self) -> (EventType, Entity) {
        loop {
            if let Some(Down::EntityEvent(e)) = self.recv_within(2000).await {
                return (e.r#type(), e.entity.unwrap());
            }
        }
    }
}

fn entity(id: &str, template: Template, name: &str) -> Entity {
    Entity {
        entity_id: id.into(),
        is_live: true,
        ontology: Some(Ontology {
            template: template as i32,
            ..Default::default()
        }),
        aliases: Some(Aliases {
            name: name.into(),
            ..Default::default()
        }),
        location: Some(Location::default()),
        health: Some(Health::default()),
        ..Default::default()
    }
}

fn publish(e: Entity) -> Body {
    Body::PublishEntity(PublishEntity { entity: Some(e) })
}

fn all() -> Subscribe {
    Subscribe::default()
}

#[tokio::test]
async fn a_late_subscriber_gets_preexisting_then_updates() {
    let addr = start().await;
    let mut sim = Client::connect(addr, ClientRole::Workload, "sim").await;
    sim.request(publish(entity("a1", Template::Asset, "ALPHA-1")))
        .await
        .unwrap();

    let mut op = Client::connect(addr, ClientRole::Operator, "browser").await;
    op.subscribe(all()).await;
    let (kind, e) = op.entity_event().await;
    assert_eq!((kind, e.entity_id.as_str()), (EventType::Preexisting, "a1"));

    sim.request(publish(entity("a1", Template::Asset, "ALPHA-1b")))
        .await
        .unwrap();
    let (kind, e) = op.entity_event().await;
    assert_eq!(kind, EventType::Update);
    assert_eq!(e.aliases.unwrap().name, "ALPHA-1b");
}

#[tokio::test]
async fn a_subscriber_leaving_does_not_stop_the_others() {
    let addr = start().await;
    let mut sim = Client::connect(addr, ClientRole::Workload, "sim").await;
    let mut a = Client::connect(addr, ClientRole::Operator, "a").await;
    let mut b = Client::connect(addr, ClientRole::Operator, "b").await;
    a.subscribe(all()).await;
    b.subscribe(all()).await;

    sim.request(publish(entity("t1", Template::Track, "one")))
        .await
        .unwrap();
    assert_eq!(a.entity_event().await.0, EventType::Created);
    assert_eq!(b.entity_event().await.0, EventType::Created);

    drop(a);
    sim.request(publish(entity("t2", Template::Track, "two")))
        .await
        .unwrap();
    let (kind, e) = b.entity_event().await;
    assert_eq!((kind, e.entity_id.as_str()), (EventType::Created, "t2"));
}

fn hold_spec() -> TaskSpec {
    TaskSpec {
        spec: Some(task_spec::Spec::Hold(Hold {})),
    }
}

#[tokio::test]
async fn orders_reach_the_agent_and_stale_updates_are_refused() {
    let addr = start().await;
    let mut sim = Client::connect(addr, ClientRole::Workload, "sim").await;
    sim.subscribe(Subscribe {
        tasks: true,
        ..all()
    })
    .await;
    let mut op = Client::connect(addr, ClientRole::Operator, "browser").await;

    let id = op
        .request(Body::CreateTask(CreateTask {
            task_id: String::new(),
            deliver_before: None,
            parent_task_id: String::new(),
            team_id: String::new(),
            start_time: None,
            complete_before: None,
            leave_out: Vec::new(),
            plan: None,
            assignee_id: "a1".into(),
            spec: Some(hold_spec()),
            route: None,
            confirm_not_ready: false,
        }))
        .await
        .unwrap();
    assert_eq!(id, "task-1");

    let task = loop {
        if let Some(Down::TaskEvent(t)) = sim.recv_within(2000).await {
            assert_eq!(t.r#type(), EventType::Created);
            break t.task.unwrap();
        }
    };
    assert_eq!(task.status_version, 1);

    // The same version again is stale.
    let stale = sim
        .request(Body::UpdateTask(UpdateTask {
            task: Some(task.clone()),
        }))
        .await;
    assert!(stale.unwrap_err().contains("not newer"));

    let next = Task {
        status: TaskStatus::Sent as i32,
        status_version: 2,
        ..task
    };
    sim.request(Body::UpdateTask(UpdateTask { task: Some(next) }))
        .await
        .unwrap();
}

#[tokio::test]
async fn operators_may_only_publish_zones_tracks_and_points() {
    let addr = start().await;
    let mut op = Client::connect(addr, ClientRole::Operator, "browser").await;
    let asset = op
        .request(publish(entity("a1", Template::Asset, "ALPHA-1")))
        .await;
    assert_eq!(asset.unwrap_err(), "not allowed for this role");
    let zone = op
        .request(publish(entity("z1", Template::Geo, "Zone")))
        .await;
    assert_eq!(zone.unwrap(), "z1");
    // A mark, or a landing site (ROUTE_PLANNING_PLAN step 3.3), from the map's right-click menu.
    let point = op
        .request(publish(entity("poi-1", Template::Point, "LS-001")))
        .await;
    assert_eq!(point.unwrap(), "poi-1");
}

#[tokio::test]
async fn workloads_cannot_give_orders_or_acknowledge() {
    let addr = start().await;
    let mut sim = Client::connect(addr, ClientRole::Workload, "sim").await;
    let order = sim
        .request(Body::CreateTask(CreateTask {
            task_id: String::new(),
            deliver_before: None,
            parent_task_id: String::new(),
            team_id: String::new(),
            start_time: None,
            complete_before: None,
            leave_out: Vec::new(),
            plan: None,
            assignee_id: "a1".into(),
            spec: Some(hold_spec()),
            route: None,
            confirm_not_ready: false,
        }))
        .await;
    assert!(order.is_err());
    let ack = sim
        .request(Body::AcknowledgeAlert(AcknowledgeAlert {
            alert_id: "x".into(),
        }))
        .await;
    assert!(ack.is_err());
}

#[tokio::test]
async fn the_rate_limit_delays_but_the_latest_state_arrives() {
    let addr = start().await;
    let mut sim = Client::connect(addr, ClientRole::Workload, "sim").await;
    let mut op = Client::connect(addr, ClientRole::Operator, "browser").await;
    op.subscribe(Subscribe {
        rate_limit_ms: 500,
        ..all()
    })
    .await;

    for i in 1..=10 {
        sim.request(publish(entity("a1", Template::Asset, &format!("n{i}"))))
            .await
            .unwrap();
    }
    let mut seen = Vec::new();
    while let Some(m) = op.recv_within(1200).await {
        if let Down::EntityEvent(e) = m {
            seen.push(e.entity.unwrap().aliases.unwrap().name);
        }
    }
    assert!(seen.len() <= 2, "got {seen:?}");
    assert_eq!(seen.last().unwrap(), "n10");
}

#[tokio::test]
async fn components_not_asked_for_are_trimmed() {
    let addr = start().await;
    let mut sim = Client::connect(addr, ClientRole::Workload, "sim").await;
    let mut op = Client::connect(addr, ClientRole::Operator, "browser").await;
    op.subscribe(Subscribe {
        components: vec!["location".into()],
        ..all()
    })
    .await;
    let mut e = entity("a1", Template::Asset, "ALPHA-1");
    e.provenance = Some(Provenance::default());
    sim.request(publish(e)).await.unwrap();

    let (_, got) = op.entity_event().await;
    assert!(got.location.is_some());
    assert!(got.health.is_none());
    assert!(got.aliases.is_none());
    assert_eq!(got.entity_id, "a1");
}

#[tokio::test]
async fn alerts_flow_and_acknowledgement_sticks() {
    let addr = start().await;
    let mut sim = Client::connect(addr, ClientRole::Workload, "sim").await;
    let mut op = Client::connect(addr, ClientRole::Operator, "browser").await;
    op.subscribe(Subscribe {
        alerts: true,
        ..all()
    })
    .await;
    let alert = Alert {
        alert_id: "alert-1".into(),
        ..Default::default()
    };
    sim.request(Body::PublishAlert(PublishAlert {
        alert: Some(alert.clone()),
    }))
    .await
    .unwrap();
    op.request(Body::AcknowledgeAlert(AcknowledgeAlert {
        alert_id: "alert-1".into(),
    }))
    .await
    .unwrap();
    sim.request(Body::PublishAlert(PublishAlert { alert: Some(alert) }))
        .await
        .unwrap();

    let mut last = None;
    while let Some(m) = op.recv_within(300).await {
        if let Down::AlertEvent(a) = m {
            last = a.alert;
        }
    }
    assert!(last.unwrap().acknowledged);
}

#[tokio::test]
async fn a_silent_asset_goes_offline_and_comes_back_when_it_publishes() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let node = Node::new("test");
    c2_node::node::spawn_link_watch(node.clone(), Duration::from_millis(200));
    tokio::spawn(c2_node::server::serve(listener, node));

    let mut sim = Client::connect(addr, ClientRole::Workload, "sim").await;
    let mut op = Client::connect(addr, ClientRole::Operator, "browser").await;
    op.subscribe(all()).await;

    let online = || {
        let mut e = entity("a1", Template::Asset, "ALPHA-1");
        e.health = Some(Health {
            connection_status: ConnectionStatus::Online as i32,
            ..Default::default()
        });
        e
    };
    let link = |e: &Entity| e.health.as_ref().unwrap().connection_status();

    sim.request(publish(online())).await.unwrap();
    let (kind, e) = op.entity_event().await;
    assert_eq!(
        (kind, link(&e)),
        (EventType::Created, ConnectionStatus::Online)
    );

    let (kind, e) = op.entity_event().await;
    assert_eq!(
        (kind, link(&e)),
        (EventType::Update, ConnectionStatus::Offline)
    );

    sim.request(publish(online())).await.unwrap();
    let (kind, e) = op.entity_event().await;
    assert_eq!(
        (kind, link(&e)),
        (EventType::Update, ConnectionStatus::Online)
    );
}

#[tokio::test]
async fn an_order_the_agent_brings_is_named_by_the_node() {
    let addr = start().await;
    let mut sim = Client::connect(addr, ClientRole::Workload, "sim").await;
    let brought = |id: &str| Task {
        task_id: id.into(),
        assignee_id: "g4".into(),
        spec: Some(hold_spec()),
        status: TaskStatus::Created as i32,
        status_version: 1,
        ..Default::default()
    };
    let first = sim
        .request(Body::UpdateTask(UpdateTask {
            task: Some(brought("opening-1")),
        }))
        .await
        .unwrap();
    assert_eq!(first, "test-task-1");
    // The sim restarting registers its opening order again; it doesn't collide.
    let second = sim
        .request(Body::UpdateTask(UpdateTask {
            task: Some(brought("opening-1")),
        }))
        .await
        .unwrap();
    assert_eq!(second, "test-task-2");
}

/// A plain HTTP GET, for the object route: the status line and the body.
async fn http_get(addr: SocketAddr, path: &str) -> (String, Vec<u8>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut s = TcpStream::connect(addr).await.unwrap();
    s.write_all(format!("GET {path} HTTP/1.0\r\nHost: test\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut all = Vec::new();
    s.read_to_end(&mut all).await.unwrap();
    let split = all.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&all[..split]).to_string();
    (head, all[split + 4..].to_vec())
}

#[tokio::test]
async fn a_picture_put_over_the_api_is_served_by_its_hash() {
    use c2_node::pb::PutObject;
    let addr = start().await;
    let mut sim = Client::connect(addr, ClientRole::Workload, "sim").await;
    let jpeg = b"\xff\xd8\xff\xe0 not really a jpeg".to_vec();
    let id = sim
        .request(Body::PutObject(PutObject {
            data: jpeg.clone(),
            content_type: "image/jpeg".into(),
        }))
        .await
        .unwrap();
    assert_eq!(id, c2_node::objects::id_of(&jpeg));

    let (head, body) = http_get(addr, &format!("/objects/{id}")).await;
    assert!(
        head.starts_with("HTTP/1.0 200") || head.starts_with("HTTP/1.1 200"),
        "{head}"
    );
    assert!(
        head.to_lowercase().contains("content-type: image/jpeg"),
        "{head}"
    );
    assert_eq!(body, jpeg);

    let (head, _) = http_get(addr, &format!("/objects/{}", "0".repeat(64))).await;
    assert!(head.contains(" 404"), "{head}");
    let refused = sim
        .request(Body::PutObject(PutObject {
            data: b"<svg/>".to_vec(),
            content_type: "image/svg+xml".into(),
        }))
        .await;
    assert!(refused.is_err());
}

/// The next agent message: a request for the agent, an event for an operator, or presence.
async fn next_agent(c: &mut Client) -> Down {
    loop {
        match c.recv_within(2000).await.expect("nothing arrived") {
            m @ (Down::AgentRequest(_) | Down::AgentEvent(_) | Down::AgentPresence(_)) => return m,
            _ => {}
        }
    }
}

#[tokio::test]
async fn an_operators_ask_reaches_the_agent_and_its_answer_only_the_asker() {
    let addr = start().await;
    let mut op = Client::connect(addr, ClientRole::Operator, "browser").await;
    op.subscribe(Subscribe::default()).await;
    // No agent yet: said on subscribing, and an ask is refused.
    assert!(matches!(next_agent(&mut op).await, Down::AgentPresence(p) if !p.up));
    let ask = |text: &str| {
        Body::AgentAsk(AgentAsk {
            conversation_id: String::new(),
            text: text.into(),
            mode: 0,
            node_id: String::new(),
        })
    };
    assert_eq!(
        op.request(ask("hello")).await.unwrap_err(),
        "No agent serves this node"
    );

    let mut agent = Client::connect(addr, ClientRole::Agent, "agent").await;
    agent.subscribe(Subscribe::default()).await;
    assert!(
        matches!(next_agent(&mut op).await, Down::AgentPresence(p) if p.up && p.model == "script")
    );
    // One agent a node: a second is turned away.
    let (mut ws, _) = connect_async(format!("ws://{addr}/api")).await.unwrap();
    let hello = ClientMessage {
        request_id: String::new(),
        body: Some(Body::Hello(Hello {
            role: ClientRole::Agent as i32,
            name: "agent-2".into(),
            ..Default::default()
        })),
        on_behalf_of: String::new(),
    };
    ws.send(Message::Binary(hello.encode_to_vec().into()))
        .await
        .unwrap();
    let mut turned_away = false;
    while let Some(Ok(m)) = ws.next().await {
        if let Message::Binary(b) = m
            && let Some(Down::Rejected(r)) = ServerMessage::decode(&b[..]).unwrap().body
        {
            turned_away = r.reason.contains("already serves this node");
        }
    }
    assert!(turned_away);

    // A second operator never sees the first's conversation.
    let mut other = Client::connect(addr, ClientRole::Operator, "other").await;
    other.subscribe(Subscribe::default()).await;
    assert!(matches!(
        next_agent(&mut other).await,
        Down::AgentPresence(_)
    ));

    let id = op.request(ask("What needs my attention?")).await.unwrap();
    assert!(matches!(next_agent(&mut op).await,
        Down::AgentEvent(e) if e.kind() == AgentEventKind::Asked && e.text == "What needs my attention?"));
    let r = loop {
        if let Down::AgentRequest(r) = next_agent(&mut agent).await {
            break r;
        }
    };
    assert_eq!(
        (r.conversation_id.as_str(), r.asker.as_str()),
        (id.as_str(), "test/browser")
    );

    let answer = AgentEvent {
        conversation_id: id.clone(),
        asker: r.asker.clone(),
        kind: AgentEventKind::Answer as i32,
        text: "Nothing: all quiet.".into(),
        ..Default::default()
    };
    agent
        .request(Body::AgentReport(AgentReport {
            event: Some(answer),
            jobs: None,
        }))
        .await
        .unwrap();
    assert!(matches!(next_agent(&mut op).await,
        Down::AgentEvent(e) if e.kind() == AgentEventKind::Answer && e.time_ms > 0));
    assert!(other.recv_within(300).await.is_none());

    // The agent only looks: it can't publish, order or ask.
    let refused = agent
        .request(publish(entity("x", Template::Asset, "X")))
        .await;
    assert_eq!(
        refused.unwrap_err(),
        "An agent changes things only for an operator"
    );
    assert!(agent.request(ask("hi")).await.is_err());

    // For an operator, it may make a zone, recorded as both of them; not an asset, never an Engage.
    agent.acting_for = "test/browser".into();
    let zone = Entity {
        no_expiry: true,
        ..entity("z-1", Template::Geo, "NO-FLY")
    };
    agent.request(publish(zone)).await.unwrap();
    let refused = agent
        .request(publish(entity("x", Template::Asset, "X")))
        .await;
    assert_eq!(
        refused.unwrap_err(),
        "An agent may only make zones, teams and rules"
    );
    let engage = Body::CreateTask(CreateTask {
        assignee_id: "a1".into(),
        spec: Some(TaskSpec {
            spec: Some(task_spec::Spec::Engage(Default::default())),
        }),
        ..Default::default()
    });
    assert_eq!(
        agent.request(engage).await.unwrap_err(),
        "Engage is the operator's alone"
    );

    // The asker's decision on a proposal reaches the agent, saying who decided.
    let decide = Body::AgentDecide(c2_node::pb::AgentDecide {
        conversation_id: id.clone(),
        proposal_id: "p-1".into(),
        approve: true,
        note: String::new(),
        node_id: String::new(),
    });
    op.request(decide).await.unwrap();
    let decision = loop {
        if let Some(Down::AgentDecision(d)) = agent.recv_within(2000).await {
            break d;
        }
    };
    assert_eq!(
        (
            decision.proposal_id.as_str(),
            decision.decider.as_str(),
            decision.approve
        ),
        ("p-1", "test/browser", true)
    );

    // When it leaves, operators hear so.
    drop(agent);
    assert!(matches!(next_agent(&mut op).await, Down::AgentPresence(p) if !p.up));
}

#[tokio::test]
async fn an_askers_jobs_reach_only_them_and_wait_for_a_client_that_comes_later() {
    let addr = start().await;
    let mut agent = Client::connect(addr, ClientRole::Agent, "agent").await;
    agent.subscribe(Subscribe::default()).await;
    let mut other = Client::connect(addr, ClientRole::Operator, "other").await;
    other.subscribe(Subscribe::default()).await;
    let jobs = AgentJobs {
        node_id: String::new(),
        asker: "test/browser".into(),
        jobs: vec![AgentJob {
            conversation_id: "conv-1".into(),
            ask: "Hawk searches AO, then bring them home".into(),
            state: AgentJobState::Waiting as i32,
            text: "HAWK's order to end".into(),
            since_ms: 1,
            proposal_id: String::new(),
            ..Default::default()
        }],
    };
    agent
        .request(Body::AgentReport(AgentReport {
            event: None,
            jobs: Some(jobs.clone()),
        }))
        .await
        .unwrap();
    // The asker's browser, opened after: it hears the jobs as it subscribes.
    let mut op = Client::connect(addr, ClientRole::Operator, "browser").await;
    op.subscribe(Subscribe::default()).await;
    let heard = loop {
        match op.recv_within(2000).await.expect("no jobs") {
            Down::AgentJobs(j) => break j,
            _ => {}
        }
    };
    // Saying whose agent holds them.
    let held = AgentJobs {
        node_id: "test".into(),
        ..jobs.clone()
    };
    assert_eq!(heard, held);
    while let Some(m) = other.recv_within(300).await {
        assert!(
            !matches!(m, Down::AgentJobs(_)),
            "another operator heard the jobs"
        );
    }
    // The asker steers a job: the agent hears it, with who sent it.
    let steer = c2_node::pb::AgentSteer {
        conversation_id: "conv-1".into(),
        stop: true,
        stop_orders: true,
        ..Default::default()
    };
    op.request(Body::AgentSteer(steer)).await.unwrap();
    let heard = loop {
        if let Down::AgentSteer(s) = agent.recv_within(2000).await.expect("no steer") {
            break s;
        }
    };
    assert_eq!(
        (
            heard.conversation_id.as_str(),
            heard.by.as_str(),
            heard.stop_orders
        ),
        ("conv-1", "test/browser", true)
    );
    // Gone with the agent.
    drop(agent);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let mut late = Client::connect(addr, ClientRole::Operator, "browser").await;
    late.subscribe(Subscribe::default()).await;
    while let Some(m) = late.recv_within(300).await {
        assert!(
            !matches!(m, Down::AgentJobs(_)),
            "jobs outlived their agent"
        );
    }
    let refused = late
        .request(Body::AgentSteer(Default::default()))
        .await
        .unwrap_err();
    assert_eq!(refused, "No agent serves this node");
}

#[tokio::test]
async fn an_agent_is_held_to_what_its_model_is_qualified_for() {
    let addr = start().await;
    let ask = |mode: AgentMode| {
        Body::AgentAsk(AgentAsk {
            conversation_id: String::new(),
            text: "hello".into(),
            mode: mode as i32,
            node_id: String::new(),
        })
    };
    let zone = || {
        publish(Entity {
            no_expiry: true,
            ..entity("z-1", Template::Geo, "NO-FLY")
        })
    };

    // Unqualified, it may only look: operators hear so, and its changes are refused.
    let mut op = Client::connect(addr, ClientRole::Operator, "browser").await;
    op.subscribe(Subscribe::default()).await;
    assert!(matches!(next_agent(&mut op).await, Down::AgentPresence(p) if !p.up));
    let mut agent = Client::connect_as(
        addr,
        ClientRole::Agent,
        "agent",
        AgentAuthority::Unspecified,
    )
    .await;
    agent.subscribe(Subscribe::default()).await;
    assert!(matches!(next_agent(&mut op).await,
        Down::AgentPresence(p) if p.up && p.authority() == AgentAuthority::Look));
    agent.acting_for = "test/browser".into();
    assert_eq!(
        agent.request(zone()).await.unwrap_err(),
        "This agent may only look"
    );
    drop(agent);
    assert!(matches!(next_agent(&mut op).await, Down::AgentPresence(p) if !p.up));

    // Qualified to propose: it may change things, but every ask reaches it as Ask each.
    let mut agent =
        Client::connect_as(addr, ClientRole::Agent, "agent", AgentAuthority::Propose).await;
    agent.subscribe(Subscribe::default()).await;
    assert!(matches!(next_agent(&mut op).await,
        Down::AgentPresence(p) if p.authority() == AgentAuthority::Propose));
    op.request(ask(AgentMode::Own)).await.unwrap();
    loop {
        if let Down::AgentRequest(r) = next_agent(&mut agent).await {
            assert_eq!(r.mode(), AgentMode::Each);
            break;
        }
    }
    agent.acting_for = "test/browser".into();
    agent.request(zone()).await.unwrap();
    drop(agent);
    // Past the echo of its ask.
    loop {
        if let Down::AgentPresence(p) = next_agent(&mut op).await {
            assert!(!p.up);
            break;
        }
    }

    // Qualified to act: the operator's mode goes through as they picked it.
    let mut agent = Client::connect(addr, ClientRole::Agent, "agent").await;
    agent.subscribe(Subscribe::default()).await;
    op.request(ask(AgentMode::Own)).await.unwrap();
    loop {
        if let Down::AgentRequest(r) = next_agent(&mut agent).await {
            assert_eq!(r.mode(), AgentMode::Own);
            break;
        }
    }
}

/// What a query answers, or why not.
async fn query(c: &mut Client, q: c2_node::pb::query::Body) -> Result<c2_node::pb::QueryReply, String> {
    c.next += 1;
    let id = format!("r{}", c.next);
    c.send(&id, Body::Query(c2_node::pb::Query { body: Some(q) })).await;
    loop {
        match c.read_wire().await.expect("connection closed") {
            Down::QueryReply(r) if r.request_id == id => return Ok(r),
            Down::Rejected(r) if r.request_id == id => return Err(r.reason),
            other => c.backlog.push_back(other),
        }
    }
}

#[tokio::test]
async fn an_order_carries_its_plan_and_route_and_names_only_what_exists() {
    use c2_node::pb::{LatLon, MoveTo, PlanRequest, Position, RoutePreset, TaskCatalog};
    let addr = start().await;
    let mut sim = Client::connect(addr, ClientRole::Workload, "sim").await;
    sim.subscribe(Subscribe { tasks: true, ..all() }).await;
    let mut op = Client::connect(addr, ClientRole::Operator, "browser").await;

    // The table, for screens and the agent.
    let table = query(&mut op, c2_node::pb::query::Body::RouteSettings(Default::default()))
        .await
        .unwrap()
        .route_settings
        .unwrap();
    let floor = table.settings.iter().find(|s| s.key == "floor").unwrap();
    assert_eq!((floor.unit.as_str(), floor.number_defaults["contested"]), ("m AGL", 60.0));
    assert_eq!(table.presets.len(), 4);

    // 5,800 m above sea level, published above the ellipsoid as a position is; the route comes back at sea level.
    let mut a1 = entity("a1", Template::Asset, "ALPHA-1");
    a1.location = Some(Location {
        position: Some(Position { lat_deg: 31.05, lon_deg: -7.9, alt_hae_m: c2_node::heights::hae(31.05, -7.9, 5800.0) }),
        ..Default::default()
    });
    a1.task_catalog = Some(TaskCatalog {
        task_types: vec![c2_node::pb::TaskType::MoveTo as i32],
        cruise_mps: 56.0,
        ..Default::default()
    });
    sim.request(publish(a1)).await.unwrap();

    let order = |plan: Option<PlanRequest>| {
        Body::CreateTask(CreateTask {
            assignee_id: "a1".into(),
            spec: Some(TaskSpec {
                spec: Some(task_spec::Spec::MoveTo(MoveTo {
                    point: Some(LatLon { lat_deg: 31.06, lon_deg: -7.95 }),
                })),
            }),
            plan,
            ..Default::default()
        })
    };
    let plan = |preset: &str, settings: &[(&str, f64)]| PlanRequest {
        preset: preset.into(),
        settings: settings.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
        ..Default::default()
    };
    // A typo, a value out of bounds and a preset nobody saved are refused, with what is wrong.
    assert_eq!(op.request(order(Some(plan("range", &[("flor", 100.0)])))).await.unwrap_err(), "Unknown setting: flor");
    assert_eq!(
        op.request(order(Some(plan("range", &[("terrain_clearance", 10.0)])))).await.unwrap_err(),
        "terrain_clearance: 10 is outside 30–2000 m"
    );
    assert_eq!(op.request(order(Some(plan("preset-x", &[])))).await.unwrap_err(), "Unknown preset: preset-x");

    // An order from an older client is Auto, and Auto with nothing in the way is Range: the direct line.
    op.request(order(None)).await.unwrap();
    let task = loop {
        if let Some(Down::TaskEvent(t)) = sim.recv_within(2000).await {
            break t.task.unwrap();
        }
    };
    assert_eq!(task.plan.as_ref().unwrap().preset, "auto");
    let route = task.route.as_ref().unwrap();
    assert_eq!(route.preset, "range");
    assert_eq!(route.points.len(), 2);
    let b = route.points[1].at.as_ref().unwrap();
    assert_eq!((b.lat_deg, b.lon_deg), (31.06, -7.95));
    assert!((b.alt_m - 5800.0).abs() < 1e-6, "{}", b.alt_m);
    assert_eq!(route.points[1].airspeed_mps, 56.0);
    assert_eq!(route.settings_used["floor"], 300.0);

    // A saved preset any order may name; its own settings over its base's, and the order's over those.
    op.request(publish(Entity {
        entity_id: "preset-night".into(),
        ontology: Some(Ontology { template: Template::Preset as i32, ..Default::default() }),
        route_preset: Some(RoutePreset {
            name: "Night low".into(),
            base: "contested".into(),
            settings: [("floor".to_string(), 45.0)].into(),
            choices: Default::default(),
        }),
        ..Default::default()
    }))
    .await
    .unwrap();
    op.request(order(Some(plan("preset-night", &[("cost_index", 1.0)])))).await.unwrap();
    let task = loop {
        if let Some(Down::TaskEvent(t)) = sim.recv_within(2000).await
            && t.task.as_ref().is_some_and(|t| t.plan.as_ref().is_some_and(|p| p.preset == "preset-night"))
        {
            break t.task.unwrap();
        }
    };
    let used = &task.route.as_ref().unwrap().settings_used;
    assert_eq!((used["floor"], used["cost_index"], used["threat_buffer"]), (45.0, 1.0, 1000.0));

    // The agent's report can't change what the node planned.
    let mut report = task.clone();
    report.status = TaskStatus::Sent as i32;
    report.status_version += 1;
    report.route = None;
    report.plan = None;
    sim.request(Body::UpdateTask(UpdateTask { task: Some(report) })).await.unwrap();
    let kept = loop {
        if let Some(Down::TaskEvent(t)) = sim.recv_within(2000).await
            && t.task.as_ref().is_some_and(|t| t.status == TaskStatus::Sent as i32)
        {
            break t.task.unwrap();
        }
    };
    assert_eq!(kept.plan, task.plan);
    assert_eq!(kept.route, task.route);

    // A preset needs a name and settings that exist.
    let bad = op
        .request(publish(Entity {
            entity_id: "preset-bad".into(),
            ontology: Some(Ontology { template: Template::Preset as i32, ..Default::default() }),
            route_preset: Some(RoutePreset { name: "Bad".into(), base: "range".into(), settings: [("flor".to_string(), 1.0)].into(), choices: Default::default() }),
            ..Default::default()
        }))
        .await;
    assert_eq!(bad.unwrap_err(), "Unknown setting: flor");
}

/// ROUTE_PLANNING_PLAN step 5.2: the agent plans and sweeps without giving anything, each route judged against its
/// authority; an order it gives again on a person's plan answers to what that person set.
#[tokio::test]
async fn an_agents_plans_are_judged_and_a_persons_order_is_its_base() {
    use c2_node::pb::{LatLon, MoveTo, PlanRequest, PlanRoute, PlanSweep, Position, SweepAxis, TaskCatalog, query::Body as Q};
    let addr = start().await;
    let mut sim = Client::connect(addr, ClientRole::Workload, "sim").await;
    sim.subscribe(Subscribe { tasks: true, ..all() }).await;
    let mut op = Client::connect(addr, ClientRole::Operator, "browser").await;
    let mut agent = Client::connect(addr, ClientRole::Agent, "agent").await;
    agent.acting_for = "test/browser".into();

    let mut a1 = entity("a1", Template::Asset, "ALPHA-1");
    a1.ontology.as_mut().unwrap().specific_type = "delta-vtol".into();
    a1.location = Some(Location {
        position: Some(Position { lat_deg: 31.72, lon_deg: -7.85, alt_hae_m: c2_node::heights::hae(31.72, -7.85, 1000.0) }),
        ..Default::default()
    });
    a1.task_catalog = Some(TaskCatalog { task_types: vec![c2_node::pb::TaskType::MoveTo as i32], cruise_mps: 56.0, ..Default::default() });
    sim.request(publish(a1)).await.unwrap();

    let to = LatLon { lat_deg: 31.72, lon_deg: -7.6 };
    let plan = |settings: &[(&str, f64)]| PlanRequest {
        preset: "range".into(),
        settings: settings.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
        ..Default::default()
    };
    let route = |p: PlanRequest| Q::PlanRoute(PlanRoute { asset_id: "a1".into(), to: Some(to.clone()), plan: Some(p), task_id: String::new() });

    // Within its authority: planned, nothing said against it. A floor below Range's: planned all the same (a query
    // changes nothing), and marked as a person's to give. An operator's plan is never judged.
    let r = query(&mut agent, route(plan(&[("cost_index", 1.0)]))).await.unwrap().route.unwrap();
    assert!(r.cost.is_some() && r.points.len() > 1, "{r:?}");
    assert_eq!(r.authority, "");
    let low = query(&mut agent, route(plan(&[("floor", 100.0)]))).await.unwrap().route.unwrap();
    assert_eq!(low.authority, "floor: 100 m AGL loosens the order's 300 m AGL; an agent may only tighten it");
    assert_eq!(query(&mut op, route(plan(&[("floor", 100.0)]))).await.unwrap().route.unwrap().authority, "");

    // A sweep over the floor: each route marked by its own value.
    let s = query(
        &mut agent,
        Q::PlanSweep(PlanSweep {
            asset_id: "a1".into(),
            to: Some(to.clone()),
            plan: Some(plan(&[])),
            axes: vec![SweepAxis { setting: "floor".into(), from: 100.0, to: 500.0, steps: 3 }],
            task_id: String::new(),
        }),
    )
    .await
    .unwrap()
    .sweep
    .unwrap();
    let all: Vec<_> = s.routes.iter().chain(&s.dominated).collect();
    assert_eq!(all.len(), 3, "{s:?}");
    for o in all {
        assert_eq!(o.authority.is_empty(), o.settings["floor"] >= 300.0, "{} {}", o.label, o.authority);
    }

    // A person's order with a floor of 150: the agent may give it again on that plan, but not lower.
    let order = |p: PlanRequest| {
        Body::CreateTask(CreateTask {
            assignee_id: "a1".into(),
            spec: Some(TaskSpec { spec: Some(task_spec::Spec::MoveTo(MoveTo { point: Some(to.clone()) })) }),
            plan: Some(p),
            ..Default::default()
        })
    };
    op.request(order(plan(&[("floor", 150.0)]))).await.unwrap();
    let mut live = false;
    for _ in 0..50 {
        if let Some(Down::TaskEvent(t)) = sim.recv_within(2000).await
            && t.task.as_ref().is_some_and(|t| t.route.is_some())
        {
            live = true;
            break;
        }
    }
    assert!(live, "the person's order planned");
    agent.request(order(plan(&[("floor", 150.0), ("cost_index", 2.0)]))).await.unwrap();
    // Now its own order stands in the person's place: its base is Range as it stands again.
    assert_eq!(
        agent.request(order(plan(&[("floor", 150.0), ("cost_index", 1.0)]))).await.unwrap_err(),
        "floor: 150 m AGL loosens the order's 300 m AGL; an agent may only tighten it"
    );
    // exposure_mode stays a person's.
    let mut p = plan(&[]);
    p.choices.insert("exposure_mode".into(), "minimise".into());
    assert_eq!(agent.request(order(p)).await.unwrap_err(), "exposure_mode is a person's to set: exposure_mode stays avoid");
}
