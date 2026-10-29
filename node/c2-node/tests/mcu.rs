//! The node and a flight controller end to end: a stand-in flight controller on a socket, the way `mcu-sitl`
//! serves the link, reporting State and taking what the node sends.

use std::sync::Arc;
use std::time::Duration;

use c2_node::mcu::wire::{self, Contingency, Frame, Message, Mode, Reader, Vec3};
use c2_node::mcu::{Home, Mcu, link};
use c2_node::node::Node;
use c2_node::pb::client_message::Body as Request;
use c2_node::pb::{
    Aliases, ClientRole, ContingencyAction, Entity, HealthStatus, Ontology, Position, PublishEntity,
    ResumeMission, SendSetpoint, SetContingency, SetpointMode, Template,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

const HOME: Home = Home { lat: 31.0536, lon: -7.9018, alt: 5000.0 };

/// What the stand-in flight controller heard, as it heard it.
type Heard = mpsc::UnboundedReceiver<Message>;

/// Serves one connection: State at 25 Hz from `position` with `contingency`, and everything heard passed on.
async fn flight_controller(socket: TcpStream, contingency: Contingency, heard: mpsc::UnboundedSender<Message>) {
    let (mut rd, mut wr) = socket.into_split();
    let reader = tokio::spawn(async move {
        let mut r = Reader::default();
        let mut buf = [0u8; 256];
        while let Ok(n) = rd.read(&mut buf).await {
            if n == 0 {
                break;
            }
            for &b in &buf[..n] {
                // Nobody listening any more is the test hanging up.
                if let Some(Ok(f)) = r.push(b)
                    && heard.send(f.message).is_err()
                {
                    return;
                }
            }
        }
    });
    let mut seq = 0;
    while !reader.is_finished() {
        seq += 1;
        let state = wire::State {
            mode: Mode::Hold,
            contingency,
            armed: Contingency::Return,
            position: Vec3 { e: 100.0, n: 0.0, u: 300.0 },
            velocity: Vec3 { e: 3.0, n: 4.0, u: 0.0 },
            heading_deg: 90.0,
            battery_pct: 61,
            last_seq: 0,
            uptime_ms: seq * 40,
        };
        let bytes = wire::encode(&Frame { session: 7, seq, message: Message::State(state) });
        if wr.write_all(&bytes).await.is_err() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
}

async fn node_flying(contingency: Contingency) -> (Arc<Node>, Heard, TcpListener) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let node = Node::new("asset-1");
    let (mcu, commands) = Mcu::new("a2", HOME);
    node.state.lock().await.mcu = Some(mcu);
    // The owner publishes the asset first, as the simulator does.
    let asset = Entity {
        entity_id: "a2".into(),
        is_live: true,
        ontology: Some(Ontology { template: Template::Asset as i32, ..Default::default() }),
        aliases: Some(Aliases { name: "BRAVO-2".into() }),
        ..Default::default()
    };
    node.apply(ClientRole::Workload, "asset-1/sim", Request::PublishEntity(PublishEntity { entity: Some(asset) }))
        .await
        .unwrap();
    link::spawn(node.clone(), format!("tcp:{addr}").parse().unwrap(), commands);
    let (socket, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept()).await.unwrap().unwrap();
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(flight_controller(socket, contingency, tx));
    (node, rx, listener)
}

/// Waits until the held asset satisfies `ok`.
async fn until(node: &Node, ok: impl Fn(&Entity) -> bool) -> Entity {
    for _ in 0..100 {
        if let Some(e) = node.state.lock().await.store.get("a2")
            && ok(&e)
        {
            return e;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("the asset never got there: {:?}", node.state.lock().await.store.get("a2"));
}

/// The next message heard that isn't a heartbeat.
async fn next_order(heard: &mut Heard) -> Message {
    loop {
        let m = tokio::time::timeout(Duration::from_secs(2), heard.recv()).await.expect("an order in time").unwrap();
        if !matches!(m, Message::Heartbeat { .. }) {
            return m;
        }
    }
}

fn setpoint(alt: f64) -> Request {
    Request::SendSetpoint(SendSetpoint {
        entity_id: "a2".into(),
        mode: SetpointMode::Position as i32,
        position: Some(Position { lat_deg: 31.06, lon_deg: -7.90, alt_hae_m: alt }),
        speed_limit_mps: 12.0,
        valid_for_ms: 1000,
        ..Default::default()
    })
}

#[tokio::test]
async fn the_asset_carries_what_the_flight_controller_reports() {
    let (node, mut heard, _l) = node_flying(Contingency::None).await;
    let e = until(&node, |e| e.autopilot.as_ref().is_some_and(|a| a.connected)).await;
    let p = e.location.unwrap().position.unwrap();
    assert!((p.alt_hae_m - 5300.0).abs() < 1e-3);
    assert!(p.lon_deg > HOME.lon, "100 m east of home");
    assert_eq!(e.power_state.unwrap().percent_remaining, 61.0);
    assert_eq!(e.aliases.unwrap().name, "BRAVO-2", "the owner's components stay");
    assert_eq!(e.provenance.unwrap().integration_name, "asset-1/sim", "and so does its owner");

    // The heartbeat runs at 10 Hz.
    let start = tokio::time::Instant::now();
    let mut beats = 0;
    while start.elapsed() < Duration::from_millis(1000) {
        if let Ok(Some(Message::Heartbeat { .. })) = tokio::time::timeout(Duration::from_millis(200), heard.recv()).await {
            beats += 1;
        }
    }
    assert!((8..=12).contains(&beats), "{beats} heartbeats in a second");
}

#[tokio::test]
async fn setpoints_are_checked_then_sent() {
    let (node, mut heard, _l) = node_flying(Contingency::None).await;
    until(&node, |e| e.autopilot.as_ref().is_some_and(|a| a.connected)).await;

    let why = node.apply(ClientRole::Workload, "asset-1/sim", setpoint(5600.0)).await.unwrap_err();
    assert!(why.contains("600 m above home"), "{why}");
    node.apply(ClientRole::Workload, "asset-1/sim", setpoint(5100.0)).await.unwrap();
    // The refused one never went down the wire: the first order heard is the good one.
    let Message::Setpoint(sp) = next_order(&mut heard).await else { panic!("not a setpoint") };
    assert_eq!(sp.mode, Mode::Position);
    assert!((sp.position.u - 100.0).abs() < 1e-3);

    // Only workloads plan; only operators arm and resume.
    assert!(node.apply(ClientRole::Operator, "asset-1/browser", setpoint(5100.0)).await.is_err());
    let arm = Request::SetContingency(SetContingency { entity_id: "a2".into(), action: ContingencyAction::Loiter as i32 });
    assert!(node.apply(ClientRole::Workload, "asset-1/sim", arm.clone()).await.is_err());
    node.apply(ClientRole::Operator, "asset-1/browser", arm).await.unwrap();
    assert_eq!(next_order(&mut heard).await, Message::ArmContingency(Contingency::Loiter));
    let resume = Request::ResumeMission(ResumeMission { entity_id: "a2".into() });
    assert_eq!(node.apply(ClientRole::Operator, "asset-1/browser", resume).await.unwrap_err(), "Not flying a contingency");

    let other = Request::SendSetpoint(SendSetpoint { entity_id: "a1".into(), ..Default::default() });
    assert_eq!(node.apply(ClientRole::Workload, "asset-1/sim", other).await.unwrap_err(), "Not flown by a flight controller");
}

#[tokio::test]
async fn in_a_contingency_only_resume_gets_through() {
    let (node, mut heard, _l) = node_flying(Contingency::Return).await;
    let e = until(&node, |e| e.autopilot.as_ref().is_some_and(|a| a.connected)).await;
    assert_eq!(e.autopilot.unwrap().contingency(), ContingencyAction::Return);
    let health = e.health.unwrap();
    assert_eq!(health.status(), HealthStatus::Warn);
    assert!(health.components.iter().any(|c| c.message == "Contingency"));

    let why = node.apply(ClientRole::Workload, "asset-1/sim", setpoint(5100.0)).await.unwrap_err();
    assert_eq!(why, "Contingency active: resume first");
    // Nor does an order.
    let order = Request::CreateTask(c2_node::pb::CreateTask {
        assignee_id: "a2".into(),
        spec: Some(c2_node::pb::TaskSpec {
            spec: Some(c2_node::pb::task_spec::Spec::ReturnToBase(Default::default())),
        }),
    });
    let why = node.apply(ClientRole::Operator, "asset-1/browser", order).await.unwrap_err();
    assert_eq!(why, "Contingency active: resume first");
    node.apply(ClientRole::Operator, "asset-1/browser", Request::ResumeMission(ResumeMission { entity_id: "a2".into() }))
        .await
        .unwrap();
    assert_eq!(next_order(&mut heard).await, Message::Resume);
}

#[tokio::test]
async fn losing_the_flight_controller_shows_and_the_link_comes_back() {
    let (node, heard, listener) = node_flying(Contingency::None).await;
    until(&node, |e| e.autopilot.as_ref().is_some_and(|a| a.connected)).await;
    // The stand-in hangs up.
    drop(heard);
    let e = until(&node, |e| e.autopilot.as_ref().is_some_and(|a| !a.connected)).await;
    assert_eq!(e.health.unwrap().status(), HealthStatus::Fail);
    assert!(e.location.is_some(), "the last position stays");
    let why = node.apply(ClientRole::Workload, "asset-1/sim", setpoint(5100.0)).await.unwrap_err();
    assert_eq!(why, "No contact with the flight controller");

    // The node dials again by itself.
    let (socket, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept()).await.unwrap().unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    tokio::spawn(flight_controller(socket, Contingency::None, tx));
    until(&node, |e| e.autopilot.as_ref().is_some_and(|a| a.connected)).await;
}
