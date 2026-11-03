//! Cursor-on-Target over TCP end to end: a client connected to `cot::serve` the way a TAK client
//! would be.

use std::time::Duration;

use c2_node::node::Node;
use c2_node::pb::client_message::Body as Request;
use c2_node::pb::{
    Aliases, ClientRole, DeleteEntity, Disposition, Entity, Location, MilView, Ontology,
    PlatformType, Position, PublishEntity, Template,
};
use std::sync::atomic::Ordering;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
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
            aliases: Some(Aliases {
                name: id.to_uppercase(),
                ..Default::default()
            }),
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
    node.apply_here(workload, "sim", track("trk-1", 31.0))
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(c2_node::cot::serve(listener, node.clone()));

    let mut socket = TcpStream::connect(addr).await.unwrap();
    let mut buf = String::new();
    let first = events(&mut socket, &mut buf, 1).await;
    assert!(
        first[0].contains("uid=\"trk-1\" type=\"a-h-G-E-V\""),
        "{}",
        first[0]
    );
    assert!(first[0].contains("callsign=\"TRK-1\""), "{}", first[0]);

    // Give the client's subscription a moment, then move the track and take it away.
    tokio::time::sleep(Duration::from_millis(50)).await;
    node.apply_here(workload, "sim", track("trk-1", 31.1))
        .await
        .unwrap();
    let moved = events(&mut socket, &mut buf, 1).await;
    assert!(moved[0].contains("lat=\"31.1000000\""), "{}", moved[0]);

    let delete = Request::DeleteEntity(DeleteEntity {
        entity_id: "trk-1".into(),
    });
    node.apply_here(workload, "sim", delete).await.unwrap();
    let gone = events(&mut socket, &mut buf, 1).await;
    let attr = |name: &str| {
        let at = gone[0].find(&format!(" {name}=\"")).unwrap() + name.len() + 3;
        gone[0][at..at + 24].to_string()
    };
    assert_eq!(
        attr("stale"),
        attr("time"),
        "a deleted entity goes out stale: {}",
        gone[0]
    );
}

/// A TAK user's own position, as ATAK sends it.
fn sa(lat: f64) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><event version="2.0" uid="ANDROID-1" type="a-f-G-U-C" how="h-e" time="2026-10-28T14:05:09Z" start="2026-10-28T14:05:09Z" stale="2099-01-01T00:00:00Z"><point lat="{lat}" lon="-7.9" hae="1500" ce="9999999.0" le="9999999.0"/><detail><contact callsign="VIPER"/></detail></event>"#
    )
}

/// Waits until `check` holds of the node, or fails after a few seconds.
async fn until(what: &str, mut check: impl AsyncFnMut() -> bool) {
    for _ in 0..100 {
        if check().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    panic!("{what} never happened");
}

#[tokio::test]
async fn a_tak_client_reports_itself_and_reclassifies_our_track() {
    let node = Node::new("gw-1");
    node.apply_here(ClientRole::Workload, "gw-1/sim", track("trk-1", 31.0))
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(c2_node::cot::serve(listener, node.clone()));
    let mut socket = TcpStream::connect(addr).await.unwrap();
    let mut buf = String::new();
    events(&mut socket, &mut buf, 1).await;

    // Its own position: a friendly asset the gateway owns, labelled with its callsign.
    socket.write_all(sa(31.2).as_bytes()).await.unwrap();
    let get = async |id: &str| node.state.lock().await.store.get(id);
    until("the TAK user appearing", async || {
        get("tak-ANDROID-1").await.is_some()
    })
    .await;
    let user = get("tak-ANDROID-1").await.unwrap();
    assert_eq!(user.aliases.unwrap().name, "VIPER");
    assert_eq!(user.provenance.unwrap().integration_name, "gw-1/cot");

    // It marks our track neutral, from somewhere else, under another name: only the
    // disposition changes, and the change is the client's.
    let edit = r#"<event version="2.0" uid="trk-1" type="a-n-G-E-V" how="h-e" time="2026-10-28T14:05:09Z" start="2026-10-28T14:05:09Z" stale="2099-01-01T00:00:00Z"><point lat="10" lon="10" hae="0" ce="9999999.0" le="9999999.0"/><detail><contact callsign="BOGUS"/></detail></event>"#;
    socket.write_all(edit.as_bytes()).await.unwrap();
    until("the track turning neutral", async || {
        get("trk-1").await.unwrap().mil_view.unwrap().disposition() == Disposition::Neutral
    })
    .await;
    let trk = get("trk-1").await.unwrap();
    assert_eq!(trk.location.unwrap().position.unwrap().lat_deg, 31.0);
    assert_eq!(trk.aliases.unwrap().name, "TRK-1");
    let by = &trk.overrides.unwrap().overrides[0];
    assert_eq!(
        by.provenance.as_ref().unwrap().integration_name,
        "gw-1/cot:VIPER"
    );

    // Every TAK client is told; the user itself never comes back to it.
    let told = events(&mut socket, &mut buf, 1).await;
    assert!(
        told[0].contains("uid=\"trk-1\" type=\"a-n-G-E-V\""),
        "{}",
        told[0]
    );

    // The track sent back as it now is changes nothing; an oversized event is dropped and
    // counted, and the connection carries on.
    socket.write_all(told[0].as_bytes()).await.unwrap();
    let huge = format!(
        "<event uid=\"x\" type=\"a-f-G-U-C\">{}</event>",
        " ".repeat(70_000)
    );
    socket.write_all(huge.as_bytes()).await.unwrap();
    socket.write_all(sa(31.3).as_bytes()).await.unwrap();
    until("the TAK user moving", async || {
        let user = get("tak-ANDROID-1").await.unwrap();
        user.location.unwrap().position.unwrap().lat_deg == 31.3
    })
    .await;
    assert_eq!(node.bridge_rejected.load(Ordering::Relaxed), 1);
    let trk = get("trk-1").await.unwrap();
    assert_eq!(trk.overrides.unwrap().overrides.len(), 1);
    assert!(!buf.contains("tak-ANDROID-1"), "{buf}");
}
