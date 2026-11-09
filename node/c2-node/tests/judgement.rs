//! The node's judgement of orders (AGENT_PLAN step 1): it splits an order to a team between the
//! members that can take it, says who can take an order, and works out each asset's problems.

use ClientRole::{Operator, Workload};
use c2_node::node::Node;
use c2_node::pb::{
    Aliases, ClientRole, ComponentHealth, CreateTask, Entity, Environment, Health, HealthStatus,
    LatLon, Location, MilView, Ontology, Orbit, Position, PowerState, ProblemLevel, PublishEntity,
    Query, Task, TaskCatalog, TaskSpec, TaskType, Team, Template, WhoCan, client_message::Body,
    query, task_spec,
};

fn publish(e: Entity) -> Body {
    Body::PublishEntity(PublishEntity { entity: Some(e) })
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

fn asset(id: &str, lat: f64, cruise_mps: f64, power: f64) -> Entity {
    Entity {
        location: Some(Location {
            position: Some(Position {
                lat_deg: lat,
                ..Default::default()
            }),
            ..Default::default()
        }),
        mil_view: Some(MilView {
            environment: Environment::Air as i32,
            ..Default::default()
        }),
        task_catalog: Some(TaskCatalog {
            task_types: [TaskType::Orbit, TaskType::MoveTo, TaskType::ReturnToBase]
                .map(|t| t as i32)
                .into(),
            cruise_mps,
            orbit_radius_m: 800.0,
            ..Default::default()
        }),
        power_state: Some(PowerState {
            percent_remaining: power,
            runtime_s: 1800.0,
            ..Default::default()
        }),
        ..of(Template::Asset, id, &id.to_uppercase())
    }
}

fn team(members: &[&str]) -> Entity {
    Entity {
        no_expiry: true,
        team: Some(Team {
            member_ids: members.iter().map(|m| m.to_string()).collect(),
        }),
        ..of(Template::Team, "team-1", "HAWK")
    }
}

fn orbit() -> CreateTask {
    CreateTask {
        assignee_id: "team-1".into(),
        spec: Some(TaskSpec {
            spec: Some(task_spec::Spec::Orbit(Orbit {
                center: Some(LatLon::default()),
                radius_m: 500.0,
                ..Default::default()
            })),
        }),
        ..Default::default()
    }
}

async fn orders(node: &Node) -> Vec<Task> {
    node.state.lock().await.tasks.all()
}

#[tokio::test]
async fn an_order_to_a_team_is_split_by_the_node_and_says_who_was_left_out() {
    let node = Node::new("asset-1");
    for a in [
        asset("a", 0.01, 30.0, 90.0),
        asset("b", 0.02, 15.0, 90.0),
        asset("low", 0.03, 20.0, 10.0),
    ] {
        node.apply(Workload, "asset-1/sim", publish(a))
            .await
            .unwrap();
    }
    node.apply(
        Operator,
        "asset-1/browser",
        publish(team(&["a", "b", "low"])),
    )
    .await
    .unwrap();

    let (id, left) = node
        .order(Operator, "asset-1/browser", orbit())
        .await
        .unwrap();
    assert!(id.starts_with("team-asset-1-"));
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].asset_id, "low");
    assert_eq!(left[0].why, "Battery 10%: returning to base only");

    let shares = orders(&node).await;
    assert_eq!(shares.len(), 2);
    for (share, phase) in shares.iter().zip([0.0, 180.0]) {
        assert_eq!(share.parent_task_id, id);
        assert_eq!(share.team_id, "team-1");
        let Some(task_spec::Spec::Orbit(o)) = share.spec.as_ref().and_then(|s| s.spec.as_ref())
        else {
            panic!("not an orbit");
        };
        // One ring as wide as the widest member's, a lap at the slowest member's pace.
        assert_eq!(o.radius_m, 800.0);
        assert_eq!(o.phase_deg, phase);
        assert_eq!(
            o.lap_s,
            (2.0 * std::f64::consts::PI * 800.0 / 13.5).round() as u32
        );
    }

    // A member the order isn't for is left out, and the rest share it.
    let before = orders(&node).await.len();
    let (_, left) = node
        .order(
            Operator,
            "asset-1/browser",
            CreateTask {
                leave_out: vec!["b".into()],
                ..orbit()
            },
        )
        .await
        .unwrap();
    let whys: Vec<_> = left
        .iter()
        .map(|l| (l.asset_id.as_str(), l.why.as_str()))
        .collect();
    assert!(whys.contains(&("b", "Left out of this order")));
    assert!(whys.contains(&("low", "Battery 10%: returning to base only")));
    let new: Vec<_> = orders(&node).await.into_iter().skip(before).collect();
    assert!(new.iter().all(|t| t.assignee_id != "b"));

    // No one able: refused, saying why for each.
    node.apply(Operator, "asset-1/browser", publish(team(&["low"])))
        .await
        .unwrap();
    let refused = node
        .order(Operator, "asset-1/browser", orbit())
        .await
        .unwrap_err();
    assert_eq!(
        refused,
        "No one in HAWK can take this order: LOW (Battery 10%: returning to base only)"
    );
}

#[tokio::test]
async fn the_node_says_who_can_go_nearest_first() {
    let node = Node::new("asset-1");
    for a in [
        asset("far", 0.02, 20.0, 90.0),
        asset("near", 0.01, 20.0, 90.0),
        asset("low", 0.0, 20.0, 5.0),
    ] {
        node.apply(Workload, "asset-1/sim", publish(a))
            .await
            .unwrap();
    }
    let reply = node
        .query(Query {
            body: Some(query::Body::WhoCan(WhoCan {
                task_type: TaskType::MoveTo as i32,
                point: Some(LatLon::default()),
                ..Default::default()
            })),
        })
        .await
        .unwrap();
    let ids: Vec<(&str, &str)> = reply
        .candidates
        .iter()
        .map(|c| (c.asset_id.as_str(), c.why.as_str()))
        .collect();
    assert_eq!(
        ids,
        [
            ("near", ""),
            ("far", ""),
            ("low", "Battery 5%: returning to base only")
        ]
    );
    assert_eq!(reply.candidates[0].callsign, "NEAR");
    // 0.01° of latitude at the equator, 1,105.7 m on WGS-84, at 20 m/s.
    assert_eq!(reply.candidates[0].eta_s, 55);

    // Ordered anyway, it is refused by the node with the same reason, and no order is made.
    let order = CreateTask {
        assignee_id: "low".into(),
        ..orbit()
    };
    let refused = node
        .order(Operator, "asset-1/browser", order)
        .await
        .unwrap_err();
    assert_eq!(refused, "Battery 5%: returning to base only");
    assert!(orders(&node).await.is_empty());
}

#[tokio::test]
async fn the_node_serves_an_assets_problems_and_ignores_a_publishers() {
    let node = Node::new("asset-1");
    let mut a = asset("a", 0.0, 20.0, 21.0);
    a.health = Some(Health {
        components: vec![ComponentHealth {
            id: "battery".into(),
            name: "Battery".into(),
            health: HealthStatus::Warn as i32,
            message: "Low: 21%".into(),
        }],
        ..Default::default()
    });
    // Whatever the publisher claims is replaced by what the node works out.
    a.problems = Some(Default::default());
    node.apply(Workload, "asset-1/sim", publish(a))
        .await
        .unwrap();
    let served = node.state.lock().await.store.get("a").unwrap();
    let problems = served.problems.unwrap().problems;
    assert_eq!(problems.len(), 1);
    assert_eq!(problems[0].level(), ProblemLevel::Caution);
    assert_eq!(problems[0].detail, "Low: 21% · 30 min left");
}

#[tokio::test]
async fn an_order_for_later_moves_in_place_a_teams_shares_together_and_now_starts_it() {
    use c2_node::pb::{RescheduleTask, TaskStatus};
    use c2_node::tasks::{ms, timestamp};
    let node = Node::new("asset-1");
    for a in [asset("a", 0.01, 30.0, 90.0), asset("b", 0.02, 15.0, 90.0)] {
        node.apply(Workload, "asset-1/sim", publish(a))
            .await
            .unwrap();
    }
    node.apply(Operator, "asset-1/browser", publish(team(&["a", "b"])))
        .await
        .unwrap();
    let now = Node::now_ms();
    let hour = 3_600_000;
    let later = |start: i64| CreateTask {
        start_time: Some(timestamp(start)),
        ..orbit()
    };

    // More than 7 days ahead is refused, as an order and as a move.
    let far = node
        .order(Operator, "asset-1/browser", later(now + 8 * 24 * hour))
        .await
        .unwrap_err();
    assert_eq!(far, "More than 7 days ahead");

    let (team_order, _) = node
        .order(Operator, "asset-1/browser", later(now + hour))
        .await
        .unwrap();
    let before: Vec<Task> = orders(&node).await;
    assert!(before.iter().all(|t| t.status() == TaskStatus::Scheduled));

    // The team's order, named: both shares move, keeping their numbers.
    let move_to = |id: &str, start: Option<i64>| RescheduleTask {
        task_id: id.into(),
        start_time: start.map(timestamp),
        complete_before: None,
    };
    node.reschedule(
        Operator,
        "asset-1/browser",
        move_to(&team_order, Some(now + 2 * hour)),
    )
    .await
    .unwrap();
    let after = orders(&node).await;
    assert_eq!(after.len(), 2);
    for t in &after {
        assert_eq!(t.status(), TaskStatus::Scheduled);
        assert_eq!(ms(t.start_time.as_ref().unwrap()), now + 2 * hour);
        assert!(
            before
                .iter()
                .any(|b| b.task_id == t.task_id && b.name == t.name)
        );
        assert_eq!(t.history.last().unwrap().by, "asset-1/browser");
    }

    // One share moved to now starts at once; moved again, it is refused.
    let first = after[0].task_id.clone();
    node.reschedule(Operator, "asset-1/browser", move_to(&first, None))
        .await
        .unwrap();
    let started = orders(&node)
        .await
        .into_iter()
        .find(|t| t.task_id == first)
        .unwrap();
    assert_eq!(started.status(), TaskStatus::Created);
    let again = node
        .reschedule(
            Operator,
            "asset-1/browser",
            move_to(&first, Some(now + hour)),
        )
        .await
        .unwrap_err();
    assert_eq!(again, "It has started: stop it or give a new order");
}
