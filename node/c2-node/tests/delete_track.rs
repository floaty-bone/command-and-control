//! A track an operator placed by hand (a MAN-xx) is any operator's to delete, not only the screen's that placed it;
//! a sensor's track stays its sensor's.

use ClientRole::{Operator, Workload};
use c2_node::node::Node;
use c2_node::pb::{
    Aliases, ClientRole, DeleteEntity, Entity, Ontology, PublishEntity, Template,
    client_message::Body,
};

fn track(id: &str) -> Entity {
    Entity {
        entity_id: id.into(),
        is_live: true,
        no_expiry: true,
        ontology: Some(Ontology {
            template: Template::Track as i32,
            ..Default::default()
        }),
        aliases: Some(Aliases {
            name: id.to_uppercase(),
            ..Default::default()
        }),
        ..Default::default()
    }
}

fn publish(e: Entity) -> Body {
    Body::PublishEntity(PublishEntity { entity: Some(e) })
}

fn delete(id: &str) -> Body {
    Body::DeleteEntity(DeleteEntity {
        entity_id: id.into(),
    })
}

#[tokio::test]
async fn any_operator_deletes_a_hand_placed_track_but_not_a_sensors() {
    let node = Node::new("ops-1");
    node.apply(Operator, "ops-1/browser", publish(track("man-01")))
        .await
        .unwrap();
    node.apply(Workload, "ops-1/sim", publish(track("trk-1")))
        .await
        .unwrap();

    // Another operator's screen deletes the hand-placed one.
    node.apply(Operator, "ops-2/browser", delete("man-01"))
        .await
        .unwrap();
    assert!(node.state.lock().await.store.get("man-01").is_none());

    // A sensor's track: only its publisher removes it.
    assert!(node.apply(Operator, "ops-2/browser", delete("trk-1")).await.is_err());
    assert!(node.state.lock().await.store.get("trk-1").is_some());
    node.apply(Workload, "ops-1/sim", delete("trk-1")).await.unwrap();
    assert!(node.state.lock().await.store.get("trk-1").is_none());
}
