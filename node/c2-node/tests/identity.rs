//! Identity on the node (IDENTITY_PLAN step 3): a friend's IFF reply refuses Engage while it is fresh, and on a
//! track called hostile it raises one warning, cleared when either changes.

use ClientRole::{Operator, Workload};
use c2_node::node::Node;
use c2_node::pb::{
    Aliases, ClientRole, Disposition, Entity, Environment, InterrogationResponse, Location,
    MilView, Mode5, Ontology, OverrideEntity, PlatformType, Position, PublishEntity, Query,
    TaskCatalog, TaskType, Template, TransponderCodes, WhoCan, client_message::Body, query,
};

fn publish(e: Entity) -> Body {
    Body::PublishEntity(PublishEntity { entity: Some(e) })
}

fn at(lat: f64) -> Option<Location> {
    Some(Location {
        position: Some(Position {
            lat_deg: lat,
            ..Default::default()
        }),
        ..Default::default()
    })
}

fn striker() -> Entity {
    Entity {
        entity_id: "a1".into(),
        is_live: true,
        ontology: Some(Ontology {
            template: Template::Asset as i32,
            ..Default::default()
        }),
        aliases: Some(Aliases {
            name: "ALPHA-1".into(),
            ..Default::default()
        }),
        location: at(0.0),
        mil_view: Some(MilView {
            environment: Environment::Air as i32,
            ..Default::default()
        }),
        task_catalog: Some(TaskCatalog {
            task_types: vec![TaskType::Investigate as i32, TaskType::Engage as i32],
            cruise_mps: 40.0,
            ..Default::default()
        }),
        ..Default::default()
    }
}

/// The coalition UAV's track, as the sim publishes it: unclassified, with the reply heard `ago_ms` before now.
fn uav(ago_ms: i64) -> Entity {
    let heard = Node::now_ms() - ago_ms;
    Entity {
        entity_id: "trk-7".into(),
        is_live: true,
        ontology: Some(Ontology {
            template: Template::Track as i32,
            platform_type: PlatformType::Uav as i32,
            ..Default::default()
        }),
        aliases: Some(Aliases {
            name: "TRK-007".into(),
            ..Default::default()
        }),
        location: at(0.01),
        transponder_codes: Some(TransponderCodes {
            mode3: 4610,
            mode5: Some(Mode5 {
                mode5_interrogation_response: InterrogationResponse::Correct as i32,
                mode5_platform_id: 1207,
                ..Default::default()
            }),
            interrogated_time: Some(prost_types::Timestamp {
                seconds: heard / 1000,
                nanos: ((heard % 1000) * 1_000_000) as i32,
            }),
            interrogated_by: "a1".into(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

async fn why_not_engage(node: &Node) -> String {
    let reply = node
        .query(Query {
            body: Some(query::Body::WhoCan(WhoCan {
                task_type: TaskType::Engage as i32,
                track_id: "trk-7".into(),
                ..Default::default()
            })),
        })
        .await
        .unwrap();
    reply.candidates[0].why.clone()
}

async fn iff_alerts(node: &Node) -> Vec<c2_node::pb::Alert> {
    node.state
        .lock()
        .await
        .alerts
        .all()
        .into_iter()
        .filter(|a| a.rule == "Friendly IFF")
        .collect()
}

#[tokio::test]
async fn a_friends_reply_refuses_engage_and_on_a_hostile_track_raises_one_warning() {
    let node = Node::new("ops-1");
    node.apply(Workload, "ops-1/sim", publish(striker()))
        .await
        .unwrap();
    node.apply(Workload, "ops-1/sim", publish(uav(2_000)))
        .await
        .unwrap();

    // Fresh, a valid Mode 5 refuses Engage, whatever the track is called. Nothing is wrong yet: no alert.
    assert_eq!(why_not_engage(&node).await, "IFF: friend");
    assert!(iff_alerts(&node).await.is_empty());

    // Called hostile, by an operator: the next publish raises the warning, once however often it is published.
    let hostile = Entity {
        mil_view: Some(MilView {
            disposition: Disposition::Hostile as i32,
            ..Default::default()
        }),
        ..Default::default()
    };
    node.apply(
        Operator,
        "ops-1/browser",
        Body::OverrideEntity(OverrideEntity {
            entity_id: "trk-7".into(),
            field_path: "mil_view.disposition".into(),
            value: Some(hostile),
            ..Default::default()
        }),
    )
    .await
    .unwrap();
    for _ in 0..3 {
        node.apply(Workload, "ops-1/sim", publish(uav(1_000)))
            .await
            .unwrap();
    }
    let alerts = iff_alerts(&node).await;
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert_eq!(alerts[0].subject_name, "TRK-007");
    assert_eq!(alerts[0].detail, "friendly IFF on a hostile track");
    assert_eq!(alerts[0].level, c2_node::pb::AlertLevel::Warning as i32);
    assert!(alerts[0].cleared_time.is_none());
    assert_eq!(why_not_engage(&node).await, "IFF: friend");

    // The reply gone stale: Engage is the operator's call again, and the warning clears.
    node.apply(Workload, "ops-1/sim", publish(uav(60_000)))
        .await
        .unwrap();
    assert_eq!(why_not_engage(&node).await, "");
    let alerts = iff_alerts(&node).await;
    assert_eq!(alerts.len(), 1);
    assert!(
        alerts[0].cleared_time.is_some(),
        "cleared once the reply is stale"
    );

    // A friend's reply again is a new warning, not the old one brought back.
    node.apply(Workload, "ops-1/sim", publish(uav(0)))
        .await
        .unwrap();
    let alerts = iff_alerts(&node).await;
    assert_eq!(alerts.len(), 2);
    assert_eq!(
        alerts.iter().filter(|a| a.cleared_time.is_none()).count(),
        1
    );
}

#[tokio::test]
async fn a_classification_applied_from_iff_says_so() {
    let node = Node::new("ops-1");
    node.apply(Workload, "ops-1/sim", publish(uav(1_000)))
        .await
        .unwrap();
    let friend = Entity {
        mil_view: Some(MilView {
            disposition: Disposition::AssumedFriendly as i32,
            ..Default::default()
        }),
        ..Default::default()
    };
    node.apply(
        Operator,
        "ops-1/browser",
        Body::OverrideEntity(OverrideEntity {
            entity_id: "trk-7".into(),
            field_path: "mil_view.disposition".into(),
            value: Some(friend),
            reason: "iff".into(),
        }),
    )
    .await
    .unwrap();
    let st = node.state.lock().await;
    let decided = st.store.corrections_of("trk-7");
    assert_eq!(decided.len(), 1);
    assert_eq!(decided[0].2.derived_from, ["iff"]);
}

fn civil(code: u32) -> Entity {
    let mut e = uav(1_000);
    e.entity_id = "trk-9".into();
    e.aliases = Some(Aliases {
        name: "TRK-009".into(),
        ..Default::default()
    });
    let t = e.transponder_codes.as_mut().unwrap();
    t.mode3 = code;
    t.mode5 = Some(Mode5 {
        mode5_interrogation_response: InterrogationResponse::NoResponse as i32,
        ..Default::default()
    });
    e
}

fn flag(id: &str, path: &str, on: bool) -> Body {
    let indicators = c2_node::pb::Indicators {
        starred: on,
        exercise: on,
        emergency: on,
        ..Default::default()
    };
    Body::OverrideEntity(OverrideEntity {
        entity_id: id.into(),
        field_path: path.into(),
        value: Some(Entity {
            indicators: Some(indicators),
            ..Default::default()
        }),
        ..Default::default()
    })
}

async fn emergencies(node: &Node) -> Vec<c2_node::pb::Alert> {
    node.state
        .lock()
        .await
        .alerts
        .all()
        .into_iter()
        .filter(|a| a.rule == "Emergency")
        .collect()
}

#[tokio::test]
async fn a_squawk_raises_an_emergency_until_it_changes_and_an_operator_can_end_or_declare_one() {
    let node = Node::new("ops-1");
    node.apply(Workload, "ops-1/sim", publish(civil(7000)))
        .await
        .unwrap();
    assert!(emergencies(&node).await.is_empty());

    node.apply(Workload, "ops-1/sim", publish(civil(7700)))
        .await
        .unwrap();
    node.apply(Workload, "ops-1/sim", publish(civil(7700)))
        .await
        .unwrap();
    let a = emergencies(&node).await;
    assert_eq!(a.len(), 1, "raised once");
    assert_eq!(
        (a[0].subject_name.as_str(), a[0].detail.as_str()),
        ("TRK-009", "squawking 7700: emergency")
    );

    // Another emergency code: the same alert says so.
    node.apply(Workload, "ops-1/sim", publish(civil(7600)))
        .await
        .unwrap();
    let a = emergencies(&node).await;
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].detail, "squawking 7600: radio failure");

    // Back to 7000: cleared.
    node.apply(Workload, "ops-1/sim", publish(civil(7000)))
        .await
        .unwrap();
    assert!(emergencies(&node).await[0].cleared_time.is_some());

    // Squawking again, then ended by an operator: cleared on the next publish, though it still squawks.
    node.apply(Workload, "ops-1/sim", publish(civil(7700)))
        .await
        .unwrap();
    node.apply(
        Operator,
        "ops-1/browser",
        flag("trk-9", "indicators.emergency", false),
    )
    .await
    .unwrap();
    node.apply(Workload, "ops-1/sim", publish(civil(7700)))
        .await
        .unwrap();
    let a = emergencies(&node).await;
    assert_eq!(a.len(), 2);
    assert!(a.iter().all(|a| a.cleared_time.is_some()), "ended");

    // Declared on an asset that says nothing of it: the alert, and first on its problem line.
    node.apply(Workload, "ops-1/sim", publish(striker()))
        .await
        .unwrap();
    node.apply(
        Operator,
        "ops-1/browser",
        flag("a1", "indicators.emergency", true),
    )
    .await
    .unwrap();
    node.apply(Workload, "ops-1/sim", publish(striker()))
        .await
        .unwrap();
    let a = emergencies(&node).await;
    let declared = a.iter().find(|a| a.subject_id == "a1").expect("an alert");
    assert_eq!(declared.detail, "emergency declared");
    let problems = node
        .state
        .lock()
        .await
        .store
        .get("a1")
        .unwrap()
        .problems
        .unwrap();
    assert_eq!(problems.problems[0].what, "Emergency");
}

#[tokio::test]
async fn stars_and_exercise_are_overrides_any_operator_sees() {
    let node = Node::new("ops-1");
    node.apply(Workload, "ops-1/sim", publish(uav(1_000)))
        .await
        .unwrap();
    node.apply(
        Operator,
        "ops-1/browser",
        flag("trk-7", "indicators.starred", true),
    )
    .await
    .unwrap();
    node.apply(
        Operator,
        "ops-2/browser",
        flag("trk-7", "indicators.exercise", true),
    )
    .await
    .unwrap();
    // The publisher's next report doesn't undo them, and each is only what it says.
    node.apply(Workload, "ops-1/sim", publish(uav(500)))
        .await
        .unwrap();
    let i = node
        .state
        .lock()
        .await
        .store
        .get("trk-7")
        .unwrap()
        .indicators
        .unwrap();
    assert!(i.starred && i.exercise && !i.emergency);
    node.apply(
        Operator,
        "ops-1/browser",
        flag("trk-7", "indicators.starred", false),
    )
    .await
    .unwrap();
    let i = node
        .state
        .lock()
        .await
        .store
        .get("trk-7")
        .unwrap()
        .indicators
        .unwrap();
    assert!(!i.starred && i.exercise);
}
