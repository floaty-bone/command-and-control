//! Cursor-on-Target out (§11): a gateway shows the live picture to TAK clients (ATAK, WinTAK,
//! iTAK) with no TAK server between. Every asset and track goes out as a CoT event: over TCP to
//! each connected client, the whole picture at once and then every change, and optionally as
//! situational awareness over UDP multicast every 5 s, which is what TAK clients on the same
//! network listen for by default.
//!
//! Zones aren't sent yet; CoT shapes are a later step.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use prost_types::Timestamp;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::broadcast::error::RecvError;

use crate::node::{Event, Node};
use crate::pb::{Disposition, Entity, Environment, PlatformType, Template};
use crate::store::ChangeKind;

/// TAK's default port for streaming CoT over TCP.
pub const TCP_PORT: u16 = 8087;
/// TAK's default situational-awareness multicast group.
pub const MULTICAST: (Ipv4Addr, u16) = (Ipv4Addr::new(239, 2, 3, 1), 6969);
const SA_EVERY: Duration = Duration::from_secs(5);
/// How long a TAK client keeps showing something that carries no expiry of its own.
const STALE_MS: i64 = 60_000;
/// What a bridge stamps on entities it brings in. A bridge never sends those back out.
pub const INTEGRATION: &str = "cot";

/// The CoT type for an asset or track, such as `a-f-A-M-F-Q` for a friendly UAV or `a-h-G` for a
/// hostile ground track. None for anything else, which isn't sent.
pub fn cot_type(e: &Entity) -> Option<String> {
    let ontology = e.ontology.as_ref()?;
    if !matches!(ontology.template(), Template::Asset | Template::Track) {
        return None;
    }
    let view = e.mil_view.unwrap_or_default();
    let affiliation = match view.disposition() {
        Disposition::Friendly => "f",
        Disposition::AssumedFriendly => "a",
        Disposition::Hostile => "h",
        Disposition::Suspicious => "s",
        Disposition::Neutral => "n",
        Disposition::Pending => "p",
        Disposition::Unknown | Disposition::Unspecified => "u",
    };
    let platform = ontology.platform_type();
    let dimension = match view.environment() {
        Environment::Air => "A",
        Environment::Surface => "S",
        Environment::SubSurface => "U",
        Environment::Land => "G",
        Environment::Unspecified => match platform {
            PlatformType::Uav => "A",
            PlatformType::SurfaceVessel => "S",
            _ => "G",
        },
    };
    // The function, where the platform says one: a military drone, a ground vehicle, infantry.
    let function = match (dimension, platform) {
        ("A", PlatformType::Uav) => "-M-F-Q",
        ("G", PlatformType::Vehicle | PlatformType::Car) => "-E-V",
        ("G", PlatformType::Person) => "-U-C-I",
        _ => "",
    };
    Some(format!("a-{affiliation}-{dimension}{function}"))
}

/// The CoT event for `e` as of `now_ms`, or None if it isn't an asset or track, has no position,
/// or came in over CoT. An entity that is gone goes out already stale, so clients drop it at once.
pub fn event(e: &Entity, now_ms: i64) -> Option<String> {
    let kind = cot_type(e)?;
    let provenance = e.provenance.clone().unwrap_or_default();
    if provenance.integration_name == INTEGRATION {
        return None;
    }
    let location = e.location.as_ref()?;
    let p = location.position.as_ref()?;
    let start = provenance
        .source_update_time
        .map_or(now_ms, |t| t.physical_ms as i64);
    let stale = match &e.expiry_time {
        _ if !e.is_live => now_ms,
        Some(t) if !e.no_expiry => ms(t),
        _ => now_ms + STALE_MS,
    };
    let name = e.aliases.as_ref().map_or("", |a| a.name.as_str());
    let callsign = if name.is_empty() { &e.entity_id } else { name };
    Some(format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <event version=\"2.0\" uid=\"{uid}\" type=\"{kind}\" how=\"m-g\" time=\"{time}\" \
         start=\"{start}\" stale=\"{stale}\">\
         <point lat=\"{lat:.7}\" lon=\"{lon:.7}\" hae=\"{hae:.1}\" ce=\"9999999.0\" le=\"9999999.0\"/>\
         <detail><contact callsign=\"{callsign}\"/>\
         <track course=\"{course:.1}\" speed=\"{speed:.2}\"/></detail></event>",
        uid = escape(&e.entity_id),
        time = iso(now_ms),
        start = iso(start.min(now_ms)),
        stale = iso(stale.max(now_ms)),
        lat = p.lat_deg,
        lon = p.lon_deg,
        hae = p.alt_hae_m,
        callsign = escape(callsign),
        course = location.heading_deg.rem_euclid(360.0),
        speed = location.speed_mps.max(0.0),
    ))
}

/// `2026-10-28T14:05:10.123Z`, as CoT writes times.
fn iso(ms: i64) -> String {
    let t = time::OffsetDateTime::from_unix_timestamp(ms.div_euclid(1000))
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        t.year(),
        t.month() as u8,
        t.day(),
        t.hour(),
        t.minute(),
        t.second(),
        ms.rem_euclid(1000)
    )
}

fn ms(t: &Timestamp) -> i64 {
    t.seconds * 1_000 + i64::from(t.nanos) / 1_000_000
}

fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// Serves CoT on `listener`: every client gets the picture, then each change as it happens.
pub async fn serve(listener: TcpListener, node: Arc<Node>) {
    loop {
        match listener.accept().await {
            Ok((socket, peer)) => {
                tokio::spawn(client(socket, peer, node.clone()));
            }
            Err(e) => tracing::warn!(error = %e, "CoT accept failed"),
        }
    }
}

async fn client(socket: TcpStream, peer: SocketAddr, node: Arc<Node>) {
    tracing::info!(%peer, "TAK client connected");
    let _ = socket.set_nodelay(true);
    let (mut read, mut write) = socket.into_split();
    let mut events = node.events.subscribe();
    let mut out = picture(&node).await;
    // What a client sends is read and set aside for now, so its pings never back up.
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        if !out.is_empty() {
            if write.write_all(out.as_bytes()).await.is_err() {
                break;
            }
            out.clear();
        }
        tokio::select! {
            event = events.recv() => match event {
                Ok(event) => {
                    if let Event::Entity(change) = &*event {
                        let mut e = change.entity.clone();
                        e.is_live &= change.kind != ChangeKind::Deleted;
                        out.extend(event_now(&e));
                    }
                }
                // Fell behind: start again from the whole picture.
                Err(RecvError::Lagged(_)) => out = picture(&node).await,
                Err(RecvError::Closed) => break,
            },
            n = read.read(&mut buf) => match n {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            },
        }
    }
    tracing::info!(%peer, "TAK client gone");
}

fn event_now(e: &Entity) -> Option<String> {
    event(e, Node::now_ms())
}

/// Every asset and track as CoT, one event after another.
async fn picture(node: &Node) -> String {
    let all = node.state.lock().await.store.snapshot();
    all.iter().filter_map(event_now).collect()
}

/// Sends the whole picture to TAK's multicast group every 5 s, one datagram per entity.
pub async fn multicast(node: Arc<Node>) -> std::io::Result<()> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
    socket.set_multicast_ttl_v4(1)?;
    let mut tick = tokio::time::interval(SA_EVERY);
    loop {
        tick.tick().await;
        let all = node.state.lock().await.store.snapshot();
        for event in all.iter().filter_map(event_now) {
            if let Err(e) = socket.send_to(event.as_bytes(), MULTICAST).await {
                tracing::warn!(error = %e, "CoT multicast failed");
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pb::{Aliases, Hlc, Location, MilView, Ontology, Position, Provenance};

    const NOW: i64 = 1_793_196_310_123; // 2026-10-28T14:05:10.123Z

    fn entity(template: Template, platform: PlatformType, d: Disposition) -> Entity {
        Entity {
            entity_id: "trk-1".into(),
            is_live: true,
            expiry_time: Some(Timestamp {
                seconds: (NOW + 30_000) / 1000,
                nanos: 0,
            }),
            provenance: Some(Provenance {
                source_node_id: "asset-1".into(),
                integration_name: "sim".into(),
                source_update_time: Some(Hlc {
                    physical_ms: (NOW - 500) as u64,
                    ..Default::default()
                }),
                ..Default::default()
            }),
            ontology: Some(Ontology {
                template: template as i32,
                platform_type: platform as i32,
                ..Default::default()
            }),
            aliases: Some(Aliases {
                name: "TRK-001".into(),
            }),
            mil_view: Some(MilView {
                disposition: d as i32,
                environment: Environment::Unspecified as i32,
            }),
            location: Some(Location {
                position: Some(Position {
                    lat_deg: 31.05,
                    lon_deg: -7.92,
                    alt_hae_m: 1200.0,
                }),
                heading_deg: -90.0,
                speed_mps: 12.5,
            }),
            ..Default::default()
        }
    }

    #[test]
    fn types_follow_disposition_and_platform() {
        use Disposition as D;
        use PlatformType as P;
        let cases = [
            (Template::Asset, P::Uav, D::Friendly, "a-f-A-M-F-Q"),
            (Template::Asset, P::Vehicle, D::Friendly, "a-f-G-E-V"),
            (Template::Track, P::Unspecified, D::Hostile, "a-h-G"),
            (Template::Track, P::Car, D::Hostile, "a-h-G-E-V"),
            (Template::Track, P::Person, D::Suspicious, "a-s-G-U-C-I"),
            (Template::Track, P::Unspecified, D::Unknown, "a-u-G"),
            (Template::Track, P::Unspecified, D::Unspecified, "a-u-G"),
            (Template::Track, P::Uav, D::Pending, "a-p-A-M-F-Q"),
            (Template::Track, P::SurfaceVessel, D::Neutral, "a-n-S"),
            (Template::Track, P::Animal, D::AssumedFriendly, "a-a-G"),
        ];
        for (template, platform, d, want) in cases {
            let got = cot_type(&entity(template, platform, d));
            assert_eq!(got.as_deref(), Some(want), "{template:?} {platform:?} {d:?}");
        }
        assert_eq!(
            cot_type(&entity(Template::Geo, P::Unspecified, D::Unknown)),
            None
        );
    }

    #[test]
    fn an_event_carries_place_time_and_motion() {
        let e = entity(Template::Track, PlatformType::Car, Disposition::Hostile);
        let xml = event(&e, NOW).unwrap();
        for part in [
            "uid=\"trk-1\"",
            "type=\"a-h-G-E-V\"",
            "time=\"2026-10-28T14:05:10.123Z\"",
            "start=\"2026-10-28T14:05:09.623Z\"",
            "stale=\"2026-10-28T14:05:40.000Z\"",
            "lat=\"31.0500000\" lon=\"-7.9200000\" hae=\"1200.0\"",
            "<contact callsign=\"TRK-001\"/>",
            "<track course=\"270.0\" speed=\"12.50\"/>",
        ] {
            assert!(xml.contains(part), "{part} missing from {xml}");
        }
    }

    #[test]
    fn a_deleted_entity_goes_out_stale() {
        let mut e = entity(Template::Track, PlatformType::Car, Disposition::Hostile);
        e.is_live = false;
        let xml = event(&e, NOW).unwrap();
        assert!(xml.contains("stale=\"2026-10-28T14:05:10.123Z\""), "{xml}");
    }

    #[test]
    fn names_are_escaped_and_bridged_entities_stay_home() {
        let mut e = entity(Template::Asset, PlatformType::Uav, Disposition::Friendly);
        e.aliases = Some(Aliases {
            name: "A&B \"<x>\"".into(),
        });
        let xml = event(&e, NOW).unwrap();
        assert!(xml.contains("callsign=\"A&amp;B &quot;&lt;x&gt;&quot;\""), "{xml}");

        e.provenance.as_mut().unwrap().integration_name = INTEGRATION.into();
        assert_eq!(event(&e, NOW), None);
        e.provenance = None;
        e.location = None;
        assert_eq!(event(&e, NOW), None, "no position, nothing to show");
    }
}
