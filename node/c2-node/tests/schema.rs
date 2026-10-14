//! The Rust types and the frontend's generated TypeScript read the same bytes the same way.

use c2_node::pb::{Entity, Environment, HealthStatus, OperationalState, Template};
use prost::Message;

/// ALPHA-1 as the demo opens, encoded by the frontend (`assetToEntity`, protobuf-es).
const ALPHA_1: &[u8] = include_bytes!("fixtures/alpha-1.entity.bin");

#[test]
fn decodes_an_asset_encoded_by_the_frontend() {
    let e = Entity::decode(ALPHA_1).expect("valid Entity");
    assert_eq!(e.entity_id, "a1");
    assert!(e.is_live);
    assert_eq!(e.aliases.as_ref().unwrap().name, "ALPHA-1");

    let ontology = e.ontology.as_ref().unwrap();
    assert_eq!(ontology.template(), Template::Asset);
    assert_eq!(e.mil_view.as_ref().unwrap().environment(), Environment::Air);

    let position = e.location.as_ref().unwrap().position.as_ref().unwrap();
    assert!((position.lat_deg - 31.0509).abs() < 1e-9);
    assert!((position.alt_hae_m - 5800.0).abs() < 1e-9);

    assert_eq!(e.health.as_ref().unwrap().status(), HealthStatus::Healthy);
    let sensor = &e.sensors.as_ref().unwrap().sensors[0];
    assert_eq!(sensor.operational_state(), OperationalState::Operational);
    assert_eq!(sensor.field_of_view.as_ref().unwrap().max_range_m, 2000.0);
    assert_eq!(
        e.provenance
            .as_ref()
            .unwrap()
            .source_update_time
            .as_ref()
            .unwrap()
            .node_id,
        "sim"
    );

    // And back to the same bytes: nothing the frontend wrote was dropped or reordered.
    assert_eq!(e.encode_to_vec(), ALPHA_1);
}
