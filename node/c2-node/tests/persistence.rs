//! What a restart keeps: zones, corrections, task history, alerts and task numbering.

use ClientRole::{Operator, Workload};
use c2_node::node::Node;
use c2_node::pb::{
    AcknowledgeAlert, Alert, ClientRole, CreateTask, DeleteEntity, Disposition, Entity, GeoShape,
    Hlc, Hold, LatLon, Location, MilView, Ontology, OverrideEntity, Polygon, Position, Provenance,
    PublishAlert, PublishEntity, Task, TaskSpec, TaskStatus, Template, UpdateTask,
    client_message::Body, geo_shape, task_spec,
};

fn stamp(ms: u64) -> Hlc {
    Hlc {
        physical_ms: ms,
        logical: 0,
        node_id: "peer".into(),
    }
}

fn track(update_ms: u64) -> Entity {
    Entity {
        entity_id: "trk-1".into(),
        is_live: true,
        ontology: Some(Ontology {
            template: Template::Track as i32,
            ..Default::default()
        }),
        location: Some(Location {
            position: Some(Position {
                lat_deg: 10.0,
                lon_deg: 10.0,
                alt_hae_m: 0.0,
            }),
            ..Default::default()
        }),
        provenance: Some(Provenance {
            source_update_time: Some(stamp(update_ms)),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn zone() -> Entity {
    let pt = |lat, lon| LatLon {
        lat_deg: lat,
        lon_deg: lon,
    };
    Entity {
        entity_id: "zone-1".into(),
        is_live: true,
        no_expiry: true,
        ontology: Some(Ontology {
            template: Template::Geo as i32,
            ..Default::default()
        }),
        geo_shape: Some(GeoShape {
            shape: Some(geo_shape::Shape::Polygon(Polygon {
                points: vec![pt(1.0, 1.0), pt(1.0, 2.0), pt(2.0, 2.0), pt(2.0, 1.0)],
            })),
        }),
        ..Default::default()
    }
}

fn hostile() -> Entity {
    Entity {
        mil_view: Some(MilView {
            disposition: Disposition::Hostile as i32,
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn hold() -> TaskSpec {
    TaskSpec {
        spec: Some(task_spec::Spec::Hold(Hold {})),
    }
}

fn publish(e: Entity) -> Body {
    Body::PublishEntity(PublishEntity { entity: Some(e) })
}

fn order() -> Body {
    Body::CreateTask(CreateTask {
        task_id: String::new(),
        deliver_before: None,
        parent_task_id: String::new(),
        team_id: String::new(),
        start_time: None,
        complete_before: None,
        leave_out: Vec::new(),
        plan: None,
        assignee_id: "a1".into(),
        spec: Some(hold()),
        route: None,
        confirm_not_ready: false,
    })
}

#[tokio::test]
async fn a_restart_keeps_what_it_should() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c2.db");

    {
        let node = Node::open("n1", &path).unwrap();
        node.apply(Operator, "n1/browser", publish(zone()))
            .await
            .unwrap();
        node.apply(Workload, "n1/sim", publish(track(1)))
            .await
            .unwrap();
        node.apply(
            Operator,
            "n1/browser",
            Body::OverrideEntity(OverrideEntity {
                entity_id: "trk-1".into(),
                field_path: "mil_view.disposition".into(),
                value: Some(hostile()),
                ..Default::default()
            }),
        )
        .await
        .unwrap();

        let id = node.apply(Operator, "n1/browser", order()).await.unwrap();
        assert_eq!(id, "task-1");
        let sent = Task {
            task_id: "task-1".into(),
            assignee_id: "a1".into(),
            status: TaskStatus::Executing as i32,
            status_version: 2,
            spec: Some(hold()),
            ..Default::default()
        };
        node.apply(
            Workload,
            "n1/sim",
            Body::UpdateTask(UpdateTask { task: Some(sent) }),
        )
        .await
        .unwrap();

        node.apply(
            Workload,
            "n1/sim",
            Body::PublishAlert(PublishAlert {
                alert: Some(Alert {
                    alert_id: "alert-1".into(),
                    ..Default::default()
                }),
            }),
        )
        .await
        .unwrap();
        node.apply(
            Operator,
            "n1/browser",
            Body::AcknowledgeAlert(AcknowledgeAlert {
                alert_id: "alert-1".into(),
            }),
        )
        .await
        .unwrap();
    }

    let node = Node::open("n1", &path).unwrap();
    {
        let st = node.state.lock().await;
        assert!(st.store.get("zone-1").is_some(), "zone is back");
        assert!(st.store.get("trk-1").is_none(), "tracks are not restored");
        let task = st.tasks.get("task-1").unwrap();
        assert_eq!(task.status(), TaskStatus::Executing);
        assert_eq!(task.status_version, 2);
        assert!(st.alerts.all()[0].acknowledged);
    }

    // The correction applies when the track is republished.
    node.apply(Workload, "n1/sim", publish(track(2)))
        .await
        .unwrap();
    {
        let st = node.state.lock().await;
        let seen = st.store.get("trk-1").unwrap();
        assert_eq!(seen.mil_view.unwrap().disposition(), Disposition::Hostile);
    }

    // Numbering continues past the restored tasks.
    let next = node.apply(Operator, "n1/browser", order()).await.unwrap();
    assert_eq!(next, "task-2");

    // The restored zone is still the operator's: a workload can't touch it, the operator can
    // rename it.
    let del = Body::DeleteEntity(DeleteEntity {
        entity_id: "zone-1".into(),
    });
    assert!(node.apply(Workload, "n1/sim", del).await.is_err());
    let mut renamed = zone();
    renamed.aliases = Some(c2_node::pb::Aliases {
        name: "Renamed".into(),
        ..Default::default()
    });
    node.apply(Operator, "n1/browser", publish(renamed))
        .await
        .unwrap();

    // A deleted zone stays deleted after another restart.
    node.apply(
        Operator,
        "n1/browser",
        Body::DeleteEntity(DeleteEntity {
            entity_id: "zone-1".into(),
        }),
    )
    .await
    .unwrap();
    drop(node);
    let node = Node::open("n1", &path).unwrap();
    assert!(node.state.lock().await.store.get("zone-1").is_none());
}

#[tokio::test]
async fn the_clock_never_goes_back_across_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c2.db");
    let before = {
        let node = Node::open("n1", &path).unwrap();
        let mut e = zone();
        // A stamp from a peer whose clock runs far ahead.
        e.provenance = Some(Provenance {
            source_update_time: Some(stamp(u64::MAX / 4)),
            ..Default::default()
        });
        node.apply(Operator, "n1/browser", publish(e))
            .await
            .unwrap();
        node.state.lock().await.clock.last()
    };
    let node = Node::open("n1", &path).unwrap();
    let after = node.state.lock().await.clock.now();
    assert_eq!(
        c2_node::hlc::compare(&before, &after),
        std::cmp::Ordering::Less
    );
}

#[tokio::test]
async fn within_finds_what_is_in_the_box() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("c2.db");
    {
        let node = Node::open("n1", &path).unwrap();
        node.apply(Operator, "n1/browser", publish(zone()))
            .await
            .unwrap();
        node.apply(Workload, "n1/sim", publish(track(1)))
            .await
            .unwrap();
        let st = node.state.lock().await;
        let db = &st.db;
        assert_eq!(db.within(0.5, 0.5, 2.5, 2.5).unwrap(), ["zone-1"]);
        assert!(db.within(40.0, 40.0, 41.0, 41.0).unwrap().is_empty());
        assert_eq!(db.within(9.0, 9.0, 11.0, 11.0).unwrap(), ["trk-1"]);
    }

    // After a restart the track's area went with the track; the zone's is back.
    let node = Node::open("n1", &path).unwrap();
    let st = node.state.lock().await;
    let db = &st.db;
    assert_eq!(db.within(0.0, 0.0, 50.0, 50.0).unwrap(), ["zone-1"]);
}

#[tokio::test]
async fn a_team_and_a_disbanded_one_survive_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("n.db");
    let team = |id: &str, name: &str, members: &[&str]| Entity {
        entity_id: id.into(),
        ontology: Some(Ontology {
            template: Template::Team as i32,
            ..Default::default()
        }),
        aliases: Some(c2_node::pb::Aliases {
            name: name.into(),
            ..Default::default()
        }),
        team: Some(c2_node::pb::Team {
            member_ids: members.iter().map(|m| m.to_string()).collect(),
        }),
        ..Default::default()
    };
    {
        let node = Node::open("n1", &path).unwrap();
        for e in [
            team("t-1", "HAWK", &["a2", "a7"]),
            team("t-2", "GONE", &["a1"]),
        ] {
            let publish = Body::PublishEntity(PublishEntity { entity: Some(e) });
            node.apply(Operator, "n1/browser", publish).await.unwrap();
        }
        let delete = Body::DeleteEntity(DeleteEntity {
            entity_id: "t-2".into(),
        });
        node.apply(Operator, "n1/browser", delete).await.unwrap();
    }
    let node = Node::open("n1", &path).unwrap();
    let st = node.state.lock().await;
    let hawk = st.store.get("t-1").expect("the team is back");
    assert_eq!(hawk.team.as_ref().unwrap().member_ids, ["a2", "a7"]);
    assert!(st.store.get("t-2").is_none());
    // The disbanded one's doc is kept, so its delete still travels.
    assert!(st.teams.get("t-2").is_some());
}
