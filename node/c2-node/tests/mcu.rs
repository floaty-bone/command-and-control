//! The node and a flight controller end to end: a stand-in flight controller on a socket, the way `mcu-sitl`
//! serves the link, reporting State and taking what the node sends.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use c2_node::mcu::log::ControllerLog;
use c2_node::mcu::wire::{self, Contingency, Frame, Message, Mode, Reader, Vec3};
use c2_node::mcu::{Home, Mcu, guard, link};
use c2_node::node::Node;
use c2_node::pb::client_message::Body as Request;
use c2_node::pb::{
    Aliases, ClientRole, ContingencyAction, Entity, HealthStatus, Ontology, Point4, Position,
    PublishEntity, ResumeMission, Route, RoutePoint, SendSetpoint, SetContingency, SetpointMode,
    StoredRoute, Task, TaskStatus, Template,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

const HOME: Home = Home {
    lat: 31.0536,
    lon: -7.9018,
    alt: 5000.0,
};

/// What the stand-in flight controller heard, as it heard it.
type Heard = mpsc::UnboundedReceiver<Message>;

/// Serves one connection: State at 25 Hz with `contingency`, and everything heard passed on. Given a vehicle, it
/// also says it runs that vehicle's firmware (once a second) and reports its controller (12 times a second).
async fn flight_controller(
    socket: TcpStream,
    contingency: Contingency,
    vehicle: Option<&'static str>,
    heard: mpsc::UnboundedSender<Message>,
) {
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
    let (mut seq, mut tick) = (0, 0);
    while !reader.is_finished() {
        tick += 1;
        let state = wire::State {
            mode: Mode::Hold,
            contingency,
            armed: Contingency::Return,
            position: Vec3 {
                e: 100.0,
                n: 0.0,
                u: 300.0,
            },
            velocity: Vec3 {
                e: 3.0,
                n: 4.0,
                u: 0.0,
            },
            heading_deg: 90.0,
            battery_pct: 61,
            last_seq: 0,
            uptime_ms: tick * 40,
        };
        let mut messages = vec![Message::State(state)];
        if let Some(v) = vehicle {
            if tick % 25 == 1 {
                messages.push(Message::Identity(wire::Identity {
                    vehicle: wire::name(v),
                    board: wire::name("pc"),
                }));
            }
            if tick % 2 == 0 {
                messages.push(Message::ControllerReport(wire::ControllerReport {
                    uptime_ms: tick * 40,
                    solve_us_max: 350,
                    iterations: 60,
                    residual: 0.01,
                    flags: wire::report::CONVERGED,
                    channels: [12.0, 5.0, 1.0, 0.0],
                }));
            }
        }
        for message in messages {
            seq += 1;
            if wr
                .write_all(&wire::encode(&Frame {
                    session: 7,
                    seq,
                    message,
                }))
                .await
                .is_err()
            {
                return;
            }
        }
        tokio::time::sleep(Duration::from_millis(40)).await;
    }
}

async fn node_flying(contingency: Contingency) -> (Arc<Node>, Heard, TcpListener) {
    node_flying_firmware(contingency, None, None, None).await
}

/// The node expecting `expect`'s firmware and logging to `log`, flown by a stand-in that says it runs `vehicle`'s.
async fn node_flying_firmware(
    contingency: Contingency,
    expect: Option<&str>,
    vehicle: Option<&'static str>,
    log: Option<&Path>,
) -> (Arc<Node>, Heard, TcpListener) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let node = Node::new("asset-1");
    let (mut mcu, commands) = Mcu::new("a2", HOME);
    mcu.expected_vehicle = expect.map(String::from);
    mcu.log = log.map(|p| ControllerLog::open(p).unwrap());
    node.state.lock().await.mcu = Some(mcu);
    // The owner publishes the asset first, as the simulator does.
    let asset = Entity {
        entity_id: "a2".into(),
        is_live: true,
        ontology: Some(Ontology {
            template: Template::Asset as i32,
            ..Default::default()
        }),
        aliases: Some(Aliases {
            name: "BRAVO-2".into(),
            ..Default::default()
        }),
        ..Default::default()
    };
    node.apply(
        ClientRole::Workload,
        "asset-1/sim",
        Request::PublishEntity(PublishEntity {
            entity: Some(asset),
        }),
    )
    .await
    .unwrap();
    link::spawn(
        node.clone(),
        format!("tcp:{addr}").parse().unwrap(),
        commands,
    );
    let (socket, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept())
        .await
        .unwrap()
        .unwrap();
    let (tx, rx) = mpsc::unbounded_channel();
    tokio::spawn(flight_controller(socket, contingency, vehicle, tx));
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
    panic!(
        "the asset never got there: {:?}",
        node.state.lock().await.store.get("a2")
    );
}

/// The next message heard that isn't a heartbeat.
async fn next_order(heard: &mut Heard) -> Message {
    loop {
        let m = tokio::time::timeout(Duration::from_secs(2), heard.recv())
            .await
            .expect("an order in time")
            .unwrap();
        if !matches!(m, Message::Heartbeat { .. }) {
            return m;
        }
    }
}

fn setpoint(alt: f64) -> Request {
    Request::SendSetpoint(SendSetpoint {
        entity_id: "a2".into(),
        mode: SetpointMode::Position as i32,
        position: Some(Position {
            lat_deg: 31.06,
            lon_deg: -7.90,
            alt_hae_m: alt,
        }),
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
    assert_eq!(
        e.aliases.unwrap().name,
        "BRAVO-2",
        "the owner's components stay"
    );
    assert_eq!(
        e.provenance.unwrap().integration_name,
        "asset-1/sim",
        "and so does its owner"
    );

    // The heartbeat runs at 10 Hz.
    let start = tokio::time::Instant::now();
    let mut beats = 0;
    while start.elapsed() < Duration::from_millis(1000) {
        if let Ok(Some(Message::Heartbeat { .. })) =
            tokio::time::timeout(Duration::from_millis(200), heard.recv()).await
        {
            beats += 1;
        }
    }
    assert!((8..=12).contains(&beats), "{beats} heartbeats in a second");
}

#[tokio::test]
async fn setpoints_are_checked_then_sent() {
    let (node, mut heard, _l) = node_flying(Contingency::None).await;
    until(&node, |e| e.autopilot.as_ref().is_some_and(|a| a.connected)).await;

    let why = node
        .apply(ClientRole::Workload, "asset-1/sim", setpoint(5600.0))
        .await
        .unwrap_err();
    assert!(why.contains("600 m above home"), "{why}");
    node.apply(ClientRole::Workload, "asset-1/sim", setpoint(5100.0))
        .await
        .unwrap();
    // The refused one never went down the wire: the first order heard is the good one.
    let Message::Setpoint(sp) = next_order(&mut heard).await else {
        panic!("not a setpoint")
    };
    assert_eq!(sp.mode, Mode::Position);
    assert!((sp.position.u - 100.0).abs() < 1e-3);

    // Only workloads plan; only operators arm and resume.
    assert!(
        node.apply(ClientRole::Operator, "asset-1/browser", setpoint(5100.0))
            .await
            .is_err()
    );
    let arm = Request::SetContingency(SetContingency {
        entity_id: "a2".into(),
        action: ContingencyAction::Loiter as i32,
    });
    assert!(
        node.apply(ClientRole::Workload, "asset-1/sim", arm.clone())
            .await
            .is_err()
    );
    node.apply(ClientRole::Operator, "asset-1/browser", arm)
        .await
        .unwrap();
    assert_eq!(
        next_order(&mut heard).await,
        Message::ArmContingency(Contingency::Loiter)
    );
    let resume = Request::ResumeMission(ResumeMission {
        entity_id: "a2".into(),
    });
    assert_eq!(
        node.apply(ClientRole::Operator, "asset-1/browser", resume)
            .await
            .unwrap_err(),
        "Not flying a contingency"
    );

    let other = Request::SendSetpoint(SendSetpoint {
        entity_id: "a1".into(),
        ..Default::default()
    });
    assert_eq!(
        node.apply(ClientRole::Workload, "asset-1/sim", other)
            .await
            .unwrap_err(),
        "Not flown by a flight controller"
    );
}

#[tokio::test]
async fn in_a_contingency_only_resume_gets_through() {
    let (node, mut heard, _l) = node_flying(Contingency::Return).await;
    let e = until(&node, |e| e.autopilot.as_ref().is_some_and(|a| a.connected)).await;
    assert_eq!(
        e.autopilot.unwrap().contingency(),
        ContingencyAction::Return
    );
    let health = e.health.unwrap();
    assert_eq!(health.status(), HealthStatus::Warn);
    assert!(health.components.iter().any(|c| c.message == "Contingency"));

    let why = node
        .apply(ClientRole::Workload, "asset-1/sim", setpoint(5100.0))
        .await
        .unwrap_err();
    assert_eq!(why, "Contingency active: resume first");
    // Nor does an order.
    let order = Request::CreateTask(c2_node::pb::CreateTask {
        task_id: String::new(),
        deliver_before: None,
        parent_task_id: String::new(),
        team_id: String::new(),
        start_time: None,
        complete_before: None,
        leave_out: Vec::new(),
        plan: None,
        assignee_id: "a2".into(),
        spec: Some(c2_node::pb::TaskSpec {
            spec: Some(c2_node::pb::task_spec::Spec::ReturnToBase(
                Default::default(),
            )),
        }),
        route: None,
        confirm_not_ready: false,
    });
    let why = node
        .apply(ClientRole::Operator, "asset-1/browser", order)
        .await
        .unwrap_err();
    assert_eq!(why, "Contingency active: resume first");
    node.apply(
        ClientRole::Operator,
        "asset-1/browser",
        Request::ResumeMission(ResumeMission {
            entity_id: "a2".into(),
        }),
    )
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
    let e = until(&node, |e| {
        e.autopilot.as_ref().is_some_and(|a| !a.connected)
    })
    .await;
    assert_eq!(e.health.unwrap().status(), HealthStatus::Fail);
    assert!(e.location.is_some(), "the last position stays");
    let why = node
        .apply(ClientRole::Workload, "asset-1/sim", setpoint(5100.0))
        .await
        .unwrap_err();
    assert_eq!(why, "No contact with the flight controller");

    // The node dials again by itself.
    let (socket, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept())
        .await
        .unwrap()
        .unwrap();
    let (tx, _rx) = mpsc::unbounded_channel();
    tokio::spawn(flight_controller(socket, Contingency::None, None, tx));
    until(&node, |e| e.autopilot.as_ref().is_some_and(|a| a.connected)).await;
}

#[tokio::test]
async fn the_controllers_reports_are_logged() {
    let dir = std::env::temp_dir().join(format!("c2-mcu-log-{}", std::process::id()));
    let path = dir.join("mcu-a2.csv");
    let _ = std::fs::remove_dir_all(&dir);
    let (node, _heard, _l) = node_flying_firmware(
        Contingency::None,
        Some("quadcopter"),
        Some("quadcopter"),
        Some(&path),
    )
    .await;
    until(&node, |e| e.autopilot.as_ref().is_some_and(|a| a.connected)).await;
    tokio::time::sleep(Duration::from_millis(1000)).await;
    // The right firmware: orders go through.
    node.apply(ClientRole::Workload, "asset-1/sim", setpoint(5100.0))
        .await
        .unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some(c2_node::mcu::log::HEADER));
    let rows: Vec<Vec<&str>> = lines.map(|l| l.split(',').collect()).collect();
    assert!(rows.len() >= 8, "{} rows in a second", rows.len());
    let last = rows.last().unwrap();
    assert_eq!(&last[1..3], ["quadcopter", "pc"]);
    assert_eq!(&last[4..10], ["350", "60", "0.01", "1", "0", "0"]);
    assert_eq!(&last[10..], ["12", "5", "1", "0"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn another_vehicles_firmware_is_refused() {
    let (node, mut heard, _l) = node_flying_firmware(
        Contingency::None,
        Some("quadcopter"),
        Some("helicopter"),
        None,
    )
    .await;
    let e = until(&node, |e| {
        e.health.as_ref().is_some_and(|h| {
            h.components
                .iter()
                .any(|c| c.message == "Firmware for helicopter")
        })
    })
    .await;
    assert_eq!(e.health.unwrap().status(), HealthStatus::Fail);
    let why = node
        .apply(ClientRole::Workload, "asset-1/sim", setpoint(5100.0))
        .await
        .unwrap_err();
    assert_eq!(
        why,
        "The flight controller runs firmware for helicopter, not quadcopter"
    );
    // The heartbeat goes on, so it doesn't fly a contingency on top; nothing else is sent.
    let mut beats = 0;
    while let Ok(Some(m)) = tokio::time::timeout(Duration::from_millis(500), heard.recv()).await {
        assert!(matches!(m, Message::Heartbeat { .. }), "{m:?}");
        beats += 1;
        if beats == 5 {
            break;
        }
    }
    assert_eq!(beats, 5);
}

#[tokio::test]
async fn nothing_but_the_heartbeat_until_the_firmware_says_what_it_is() {
    let (node, _heard, _l) =
        node_flying_firmware(Contingency::None, Some("quadcopter"), None, None).await;
    until(&node, |e| e.autopilot.as_ref().is_some_and(|a| a.connected)).await;
    let why = node
        .apply(ClientRole::Workload, "asset-1/sim", setpoint(5100.0))
        .await
        .unwrap_err();
    assert_eq!(
        why,
        "The flight controller hasn't said which firmware it runs yet"
    );
}

/// The guard frames of the next upload heard, `GuardBegin` to `GuardEnd`.
async fn next_upload(heard: &mut Heard, within: Duration) -> Vec<Message> {
    let deadline = tokio::time::Instant::now() + within;
    let mut out: Vec<Message> = Vec::new();
    loop {
        let m = tokio::time::timeout_at(deadline, heard.recv())
            .await
            .expect("an upload in time")
            .unwrap();
        match m {
            Message::GuardBegin(_) => out = vec![m],
            Message::GuardEnd { .. } if !out.is_empty() => {
                out.push(m);
                return out;
            }
            Message::Heartbeat { .. } => {}
            _ if !out.is_empty() => out.push(m),
            _ => {}
        }
    }
}

fn order(version: u64, points: &[(f64, f64)]) -> Task {
    let at = |&(lat, lon): &(f64, f64)| RoutePoint {
        at: Some(Point4 {
            lat_deg: lat,
            lon_deg: lon,
            alt_m: 5200.0,
            time_ms: 0,
        }),
        airspeed_mps: 12.0,
        min_safe_alt_m: 5100.0,
        ..Default::default()
    };
    Task {
        task_id: "t-1".into(),
        assignee_id: "a2".into(),
        status: TaskStatus::Executing as i32,
        status_version: version,
        route: Some(Route {
            points: points.iter().map(at).collect(),
            stored: vec![StoredRoute {
                kind: "back".into(),
                points: vec![at(points.last().unwrap()), at(&(HOME.lat, HOME.lon))],
                ..Default::default()
            }],
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[tokio::test]
async fn the_route_and_its_guard_data_go_down_and_again_on_every_change() {
    let (node, mut heard, _l) = node_flying(Contingency::None).await;
    until(&node, |e| e.autopilot.as_ref().is_some_and(|a| a.connected)).await;
    guard::spawn(node.clone());
    node.state
        .lock()
        .await
        .tasks
        .mirror(order(1, &[(31.0536, -7.9018), (31.06, -7.90), (31.07, -7.89)]));

    let up = next_upload(&mut heard, Duration::from_secs(5)).await;
    let Message::GuardBegin(b) = up[0] else { panic!("{:?}", up[0]) };
    assert_eq!((b.legs, b.lost_legs, b.fences, b.sites), (3, 2, 0, 0));
    assert_eq!(b.lost_kind, wire::LostKind::Back);
    assert_eq!(up.len(), 1 + 3 + 2 + 1, "begin, the legs, end: {up:?}");
    let legs: Vec<wire::GuardLeg> = up
        .iter()
        .filter_map(|m| match m {
            Message::GuardLeg(l) => Some(*l),
            _ => None,
        })
        .collect();
    assert!(legs.iter().all(|l| l.id == b.id));
    let main: Vec<_> = legs.iter().filter(|l| l.route == wire::LegRoute::Main).collect();
    assert!(main[0].end.e.abs() < 0.5 && main[0].end.n.abs() < 0.5, "from home: {:?}", main[0]);
    assert!((main[2].end.n - 1822.6).abs() < 5.0, "{:?}", main[2]);
    assert!(main.iter().all(|l| l.airspeed == 12.0));

    // Not held: sent again.
    let again = next_upload(&mut heard, Duration::from_secs(5)).await;
    let Message::GuardBegin(b2) = again[0] else { panic!() };
    assert_eq!(b2.legs, 3);

    // Held: nothing more until the route changes.
    node.state.lock().await.mcu.as_mut().unwrap().guard = Some(wire::GuardStatus {
        held: b2.id,
        legs: 3,
        lost_legs: 2,
        fences: 0,
        sites: 0,
        refused: 0,
        why: wire::GuardWhy::None,
    });
    let quiet = tokio::time::timeout(Duration::from_secs(4), next_upload(&mut heard, Duration::from_secs(10))).await;
    assert!(quiet.is_err(), "sent again though held");
    node.state.lock().await.tasks.mirror(order(
        2,
        &[(31.0536, -7.9018), (31.06, -7.90), (31.07, -7.89), (31.075, -7.88)],
    ));
    let changed = next_upload(&mut heard, Duration::from_secs(5)).await;
    let Message::GuardBegin(b3) = changed[0] else { panic!() };
    assert_eq!(b3.legs, 4);
    assert_ne!(b3.id, b2.id);
}
