//! Cursor-on-Target over TCP end to end: a client connected to `cot::serve` the way a TAK client
//! would be.

use std::time::Duration;

use c2_node::node::Node;
use c2_node::pb::client_message::Body as Request;
use c2_node::pb::{
    Aliases, ClientRole, DeleteEntity, Disposition, Entity, Location, MilView, Ontology,
    PlatformType, Position, PublishEntity, Template,
};
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;

fn track(id: &str, lat: f64) -> Request {
    Request::PublishEntity(PublishEntity {
        entity: Some(Entity {
            entity_id: id.into(),
            is_live: true,
            ontology: Some(Ontology {
                template: Template::Track as i32,
                platform_type: PlatformType::Car as i32,
                ..Default::default()
            }),
            aliases: Some(Aliases { name: id.to_uppercase() }),
            mil_view: Some(MilView {
                disposition: Disposition::Hostile as i32,
                ..Default::default()
            }),
            location: Some(Location {
                position: Some(Position {
                    lat_deg: lat,
                    lon_deg: -7.92,
                    alt_hae_m: 900.0,
                }),
                ..Default::default()
            }),
            ..Default::default()
        }),
    })
}

/// Reads until `want` complete events have come, and returns them.
async fn events(socket: &mut TcpStream, buf: &mut String, want: usize) -> Vec<String> {
    let mut chunk = [0u8; 4096];
    while buf.matches("</event>").count() < want {
        let n = tokio::time::timeout(Duration::from_secs(5), socket.read(&mut chunk))
            .await
            .expect("an event in time")
            .unwrap();
        assert!(n > 0, "the gateway hung up");
        buf.push_str(std::str::from_utf8(&chunk[..n]).unwrap());
    }
    let mut out = Vec::new();
    for _ in 0..want {
        let end = buf.find("</event>").unwrap() + "</event>".len();
        out.push(buf.drain(..end).collect());
    }
    out
}

#[tokio::test]
async fn a_tak_client_gets_the_picture_then_each_change() {
    let node = Node::new("gw-1");
    let workload = ClientRole::Workload;
    node.apply_here(workload, "sim", track("trk-1", 31.0)).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(c2_node::cot::serve(listener, node.clone()));

    let mut socket = TcpStream::connect(addr).await.unwrap();
    let mut buf = String::new();
    let first = events(&mut socket, &mut buf, 1).await;
    assert!(first[0].contains("uid=\"trk-1\" type=\"a-h-G-E-V\""), "{}", first[0]);
    assert!(first[0].contains("callsign=\"TRK-1\""), "{}", first[0]);

    // Give the client's subscription a moment, then move the track and take it away.
    tokio::time::sleep(Duration::from_millis(50)).await;
    node.apply_here(workload, "sim", track("trk-1", 31.1)).await.unwrap();
    let moved = events(&mut socket, &mut buf, 1).await;
    assert!(moved[0].contains("lat=\"31.1000000\""), "{}", moved[0]);

    let delete = Request::DeleteEntity(DeleteEntity { entity_id: "trk-1".into() });
    node.apply_here(workload, "sim", delete).await.unwrap();
    let gone = events(&mut socket, &mut buf, 1).await;
    let attr = |name: &str| {
        let at = gone[0].find(&format!(" {name}=\"")).unwrap() + name.len() + 3;
        gone[0][at..at + 24].to_string()
    };
    assert_eq!(attr("stale"), attr("time"), "a deleted entity goes out stale: {}", gone[0]);
}
