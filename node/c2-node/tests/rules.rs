//! Rules on one node: a track of this node's entering a watched zone sends its nearest asset that
//! can investigate, once per visit, with the rule as the order's author.

use ClientRole::{Operator, Workload};
use c2_node::node::Node;
use c2_node::pb::{
    Aliases, ClientRole, DeleteEntity, Entity, Environment, GeoShape, LatLon, Location, MilView,
    Ontology, PlatformType, Polygon, Position, PublishEntity, Rule, Task, TaskCatalog, TaskType,
    Template, client_message::Body, geo_shape, task_spec,
};

fn publish(e: Entity) -> Body {
    Body::PublishEntity(PublishEntity { entity: Some(e) })
}

fn at(lat: f64, lon: f64) -> Option<Location> {
    Some(Location {
        position: Some(Position {
            lat_deg: lat,
            lon_deg: lon,
            alt_hae_m: 0.0,
        }),
        ..Default::default()
    })
}

fn of(template: Template, id: &str, name: &str) -> Entity {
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
        ..Default::default()
    }
}

/// A square zone from 0° to 1° in both.
fn zone() -> Entity {
    let pt = |lat, lon| LatLon {
        lat_deg: lat,
        lon_deg: lon,
    };
    Entity {
        no_expiry: true,
        geo_shape: Some(GeoShape {
            shape: Some(geo_shape::Shape::Polygon(Polygon {
                points: vec![pt(0.0, 0.0), pt(0.0, 1.0), pt(1.0, 1.0), pt(1.0, 0.0)],
            })),
        }),
        ..of(Template::Geo, "z-1", "AO")
    }
}

fn asset(id: &str, lat: f64, air: bool, orders: &[TaskType]) -> Entity {
    Entity {
        location: at(lat, 0.5),
        mil_view: Some(MilView {
            environment: if air {
                Environment::Air
            } else {
                Environment::Land
            } as i32,
            ..Default::default()
        }),
        task_catalog: Some(TaskCatalog {
            task_types: orders.iter().map(|t| *t as i32).collect(),
            ..Default::default()
        }),
        ..of(Template::Asset, id, id)
    }
}

fn track(lat: f64, flies: bool) -> Entity {
    let mut t = Entity {
        location: at(lat, 0.5),
        ..of(Template::Track, "trk-1", "TRK-001")
    };
    if flies {
        t.ontology.as_mut().unwrap().platform_type = PlatformType::Uav as i32;
    }
    t
}

fn rule(enabled: bool, air_only: bool) -> Entity {
    Entity {
        rule: Some(Rule {
            zone_id: "z-1".into(),
            air_only,
            enabled,
            response: TaskType::Investigate as i32,
            ..Default::default()
        }),
        ..of(Template::Rule, "r-1", "")
    }
}

async fn orders(node: &Node) -> Vec<Task> {
    node.state.lock().await.tasks.all()
}

#[tokio::test]
async fn a_track_entering_a_watched_zone_sends_the_nearest_asset_that_can_go_once_a_visit() {
    let node = Node::new("asset-1");
    node.apply(Operator, "asset-1/browser", publish(zone()))
        .await
        .unwrap();
    let investigate = [TaskType::Investigate];
    // The nearer one can't investigate; the ground robot can't reach an aircraft; the far one can.
    for a in [
        asset("near", 0.45, true, &[TaskType::MoveTo]),
        asset("robot", 0.46, false, &investigate),
        asset("far", 0.1, true, &investigate),
    ] {
        node.apply(Workload, "asset-1/sim", publish(a))
            .await
            .unwrap();
    }
    node.apply(Operator, "asset-1/browser", publish(rule(true, false)))
        .await
        .unwrap();

    node.apply(Workload, "asset-1/sim", publish(track(1.5, true)))
        .await
        .unwrap();
    assert!(orders(&node).await.is_empty(), "outside the zone");

    node.apply(Workload, "asset-1/sim", publish(track(0.5, true)))
        .await
        .unwrap();
    let given = orders(&node).await;
    assert_eq!(given.len(), 1);
    assert_eq!(given[0].assignee_id, "far");
    assert!(matches!(
        given[0].spec.as_ref().and_then(|s| s.spec.as_ref()),
        Some(task_spec::Spec::Investigate(i)) if i.track_id == "trk-1" && i.track_name == "TRK-001"
    ));
    assert_eq!(given[0].history[0].by, "asset-1/rule:r-1");

    // Still inside: nothing more. Out and back in: again.
    node.apply(Workload, "asset-1/sim", publish(track(0.6, true)))
        .await
        .unwrap();
    assert_eq!(orders(&node).await.len(), 1);
    node.apply(Workload, "asset-1/sim", publish(track(1.5, true)))
        .await
        .unwrap();
    // Busy with the first, "far" isn't sent again; with no one else able, nothing goes.
    node.apply(Workload, "asset-1/sim", publish(track(0.5, true)))
        .await
        .unwrap();
    assert_eq!(orders(&node).await.len(), 1);

    // A ground track can be reached by the robot.
    let delete = Body::DeleteEntity(DeleteEntity {
        entity_id: "trk-1".into(),
    });
    node.apply(Workload, "asset-1/sim", delete).await.unwrap();
    node.apply(Workload, "asset-1/sim", publish(track(0.5, false)))
        .await
        .unwrap();
    let given = orders(&node).await;
    assert_eq!(given.len(), 2);
    assert_eq!(given[1].assignee_id, "robot");
}

#[tokio::test]
async fn a_rule_switched_off_or_filtered_out_sends_no_one() {
    let node = Node::new("asset-1");
    node.apply(Operator, "asset-1/browser", publish(zone()))
        .await
        .unwrap();
    let a = asset("far", 0.1, true, &[TaskType::Investigate]);
    node.apply(Workload, "asset-1/sim", publish(a))
        .await
        .unwrap();
    // Workloads may not set rules.
    assert!(
        node.apply(Workload, "asset-1/sim", publish(rule(true, false)))
            .await
            .is_err()
    );

    node.apply(Operator, "asset-1/browser", publish(rule(false, false)))
        .await
        .unwrap();
    node.apply(Workload, "asset-1/sim", publish(track(0.5, true)))
        .await
        .unwrap();
    assert!(orders(&node).await.is_empty(), "switched off");

    node.apply(Operator, "asset-1/browser", publish(rule(true, true)))
        .await
        .unwrap();
    node.apply(Workload, "asset-1/sim", publish(track(1.5, false)))
        .await
        .unwrap();
    node.apply(Workload, "asset-1/sim", publish(track(0.5, false)))
        .await
        .unwrap();
    assert!(
        orders(&node).await.is_empty(),
        "air only, and this one is on the ground"
    );
}

#[tokio::test]
async fn a_new_rule_leaves_tracks_already_inside_alone() {
    let node = Node::new("asset-1");
    node.apply(Operator, "asset-1/browser", publish(zone()))
        .await
        .unwrap();
    let a = asset("far", 0.1, true, &[TaskType::Investigate]);
    node.apply(Workload, "asset-1/sim", publish(a))
        .await
        .unwrap();
    node.apply(Workload, "asset-1/sim", publish(track(0.5, true)))
        .await
        .unwrap();
    node.apply(Operator, "asset-1/browser", publish(rule(true, false)))
        .await
        .unwrap();
    node.apply(Workload, "asset-1/sim", publish(track(0.6, true)))
        .await
        .unwrap();
    assert!(
        orders(&node).await.is_empty(),
        "it was there before the rule"
    );
    node.apply(Workload, "asset-1/sim", publish(track(1.5, true)))
        .await
        .unwrap();
    node.apply(Workload, "asset-1/sim", publish(track(0.5, true)))
        .await
        .unwrap();
    assert_eq!(
        orders(&node).await.len(),
        1,
        "coming back in, it is sent for"
    );
}

fn named(responder: &str) -> Entity {
    let mut r = rule(true, false);
    r.rule.as_mut().unwrap().responder_id = responder.into();
    r
}

fn team(id: &str, members: &[&str]) -> Entity {
    Entity {
        team: Some(c2_node::pb::Team {
            member_ids: members.iter().map(|m| m.to_string()).collect(),
        }),
        ..of(Template::Team, id, "HAWK")
    }
}

#[tokio::test]
async fn a_rule_that_names_who_responds_sends_it_and_else_the_nearest_saying_why() {
    let node = Node::new("asset-1");
    node.apply(Operator, "asset-1/browser", publish(zone()))
        .await
        .unwrap();
    let investigate = [TaskType::Investigate];
    for a in [
        asset("near", 0.45, true, &investigate),
        asset("named", 0.1, true, &investigate),
    ] {
        node.apply(Workload, "asset-1/sim", publish(a))
            .await
            .unwrap();
    }
    node.apply(Operator, "asset-1/browser", publish(named("named")))
        .await
        .unwrap();
    node.apply(Workload, "asset-1/sim", publish(track(0.5, true)))
        .await
        .unwrap();
    let given = orders(&node).await;
    assert_eq!(given.len(), 1);
    assert_eq!(
        given[0].assignee_id, "named",
        "the one it names, not the nearest"
    );
    assert_eq!(given[0].history[0].detail, "");

    // Out and back: the named one is busy on the first track's order, so the nearest goes, and says why.
    node.apply(Workload, "asset-1/sim", publish(track(1.5, true)))
        .await
        .unwrap();
    node.apply(Workload, "asset-1/sim", publish(track(0.5, true)))
        .await
        .unwrap();
    let given = orders(&node).await;
    let second = given
        .iter()
        .find(|t| t.assignee_id == "near")
        .expect("the nearest went");
    assert_eq!(second.history[0].detail, "named busy, sent near");
}

#[tokio::test]
async fn a_rule_naming_a_team_sends_its_nearest_free_member() {
    let node = Node::new("asset-1");
    node.apply(Operator, "asset-1/browser", publish(zone()))
        .await
        .unwrap();
    let investigate = [TaskType::Investigate];
    for a in [
        asset("other", 0.5, true, &investigate),
        asset("m-far", 0.1, true, &investigate),
        asset("m-near", 0.3, true, &investigate),
    ] {
        node.apply(Workload, "asset-1/sim", publish(a))
            .await
            .unwrap();
    }
    node.apply(
        Operator,
        "asset-1/browser",
        publish(team("hawk", &["m-far", "m-near"])),
    )
    .await
    .unwrap();
    node.apply(Operator, "asset-1/browser", publish(named("hawk")))
        .await
        .unwrap();
    node.apply(Workload, "asset-1/sim", publish(track(0.5, true)))
        .await
        .unwrap();
    let given = orders(&node).await;
    assert_eq!(given.len(), 1);
    assert_eq!(
        given[0].assignee_id, "m-near",
        "the team's nearest, not the nearest overall"
    );
}

#[tokio::test]
async fn a_rule_with_no_asset_able_raises_an_alert_cleared_when_the_track_leaves() {
    let node = Node::new("asset-1");
    node.apply(Operator, "asset-1/browser", publish(zone()))
        .await
        .unwrap();
    node.apply(
        Workload,
        "asset-1/sim",
        publish(asset("mover", 0.4, true, &[TaskType::MoveTo])),
    )
    .await
    .unwrap();
    node.apply(Operator, "asset-1/browser", publish(rule(true, false)))
        .await
        .unwrap();
    node.apply(Workload, "asset-1/sim", publish(track(0.5, true)))
        .await
        .unwrap();
    assert!(orders(&node).await.is_empty());
    let alerts = node.state.lock().await.alerts.all();
    assert_eq!(alerts.len(), 1);
    assert_eq!(alerts[0].rule, "Rule on AO");
    assert_eq!(alerts[0].detail, "No asset could investigate TRK-001");
    assert_eq!(alerts[0].subject_id, "trk-1");
    assert!(alerts[0].cleared_time.is_none());

    node.apply(Workload, "asset-1/sim", publish(track(1.5, true)))
        .await
        .unwrap();
    let alerts = node.state.lock().await.alerts.all();
    assert!(
        alerts[0].cleared_time.is_some(),
        "cleared once the track left"
    );
}

#[tokio::test]
async fn a_restart_remembers_what_the_rules_fired_for() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("asset-1.db");
    let investigate = [TaskType::Investigate];
    {
        let node = Node::open("asset-1", &path).unwrap();
        node.apply(Operator, "asset-1/browser", publish(zone()))
            .await
            .unwrap();
        node.apply(
            Workload,
            "asset-1/sim",
            publish(asset("a", 0.1, true, &investigate)),
        )
        .await
        .unwrap();
        node.apply(Operator, "asset-1/browser", publish(rule(true, false)))
            .await
            .unwrap();
        node.apply(Workload, "asset-1/sim", publish(track(0.5, true)))
            .await
            .unwrap();
        assert_eq!(orders(&node).await.len(), 1);
        // Its order ends, so it is free to go again if the rule were to fire.
        let id = orders(&node).await[0].task_id.clone();
        node.apply(
            Operator,
            "asset-1/browser",
            Body::CancelTask(c2_node::pb::CancelTask { task_id: id }),
        )
        .await
        .unwrap();
    }
    let node = Node::open("asset-1", &path).unwrap();
    // The track reports again from inside: the rule already fired for it, so no one is sent.
    node.apply(
        Workload,
        "asset-1/sim",
        publish(asset("a", 0.1, true, &investigate)),
    )
    .await
    .unwrap();
    node.apply(Workload, "asset-1/sim", publish(track(0.55, true)))
        .await
        .unwrap();
    assert_eq!(
        orders(&node).await.len(),
        1,
        "nothing sent again after the restart"
    );
    // Out and back in: it fires again.
    node.apply(Workload, "asset-1/sim", publish(track(1.5, true)))
        .await
        .unwrap();
    node.apply(Workload, "asset-1/sim", publish(track(0.5, true)))
        .await
        .unwrap();
    assert_eq!(orders(&node).await.len(), 2);
}
