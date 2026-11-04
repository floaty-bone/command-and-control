//! Cursor-on-Target (§11): a gateway shows the live picture to TAK clients (ATAK, WinTAK, iTAK)
//! with no TAK server between, and takes their positions and edits back. Every asset and track
//! goes out as a CoT event: over TCP to each connected client, the whole picture at once and then
//! every change, and optionally as situational awareness over UDP multicast every 5 s, which is
//! what TAK clients on the same network listen for by default.
//!
//! What a client sends on the same connection is untrusted (§10). Its own position becomes a
//! friendly asset the gateway owns; a new affiliation for one of our entities becomes a
//! disposition override. Everything else is dropped and counted.
//!
//! Zones aren't sent yet; CoT shapes are a later step.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use prost_types::Timestamp;
use quick_xml::XmlVersion;
use quick_xml::events::Event as Xml;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::broadcast::error::RecvError;

use crate::node::{Event, Node};
use crate::pb::client_message::Body as Request;
use crate::pb::{
    Aliases, AltIdType, AlternateId, ClientRole, Disposition, Entity, Environment, ErrorEllipse,
    Location, LocationUncertainty, MilView, Ontology, OverrideEntity, PlatformType,
    PointOfInterest, PointState, Position, PublishEntity, Template,
};
use crate::store::ChangeKind;

/// TAK's default port for streaming CoT over TCP.
pub const TCP_PORT: u16 = 8087;
/// TAK's default situational-awareness multicast group.
pub const MULTICAST: (Ipv4Addr, u16) = (Ipv4Addr::new(239, 2, 3, 1), 6969);
const SA_EVERY: Duration = Duration::from_secs(5);
/// How long a TAK client keeps showing something that carries no expiry of its own.
const STALE_MS: i64 = 60_000;
/// What CoT writes for an error nobody knows.
const UNKNOWN_CE: f64 = 9_999_999.0;
/// The client name a bridge publishes under, so what it brings in carries `<node>/cot` as its
/// provenance. A bridge never sends those back out.
pub const INTEGRATION: &str = "cot";
/// The largest event read from a client; a longer one is dropped unread.
pub const MAX_EVENT: usize = 64 * 1024;
/// How long a TAK user stays on the map after their own report says it is stale.
const TAK_GRACE_MS: i64 = 120_000;
/// What a TAK user becomes on our side: `tak-<uid>`.
pub const TAK_PREFIX: &str = "tak-";

/// Whether `e` came in over CoT, from this gateway or any other.
fn bridged(e: &Entity) -> bool {
    e.provenance
        .as_ref()
        .is_some_and(|p| p.integration_name.rsplit('/').next() == Some(INTEGRATION))
}

/// What a TAK point or user is called, and its uid in TAK kept as another name it goes by (IDENTITY_PLAN step 1).
fn tak_aliases(name: &str, uid: &str) -> Aliases {
    Aliases {
        name: name.chars().take(64).collect(),
        alternate_ids: vec![AlternateId {
            id: uid.chars().take(128).collect(),
            r#type: AltIdType::TakUid as i32,
        }],
    }
}

/// The CoT type for an asset or track, such as `a-f-A-M-F-Q` for a friendly UAV or `a-h-G` for a
/// hostile ground track. None for anything else, which isn't sent.
pub fn cot_type(e: &Entity) -> Option<String> {
    let ontology = e.ontology.as_ref()?;
    // A point of interest is a spot-map marker on a TAK screen.
    if ontology.template() == Template::Point {
        return Some("b-m-p-s-m".into());
    }
    if !matches!(ontology.template(), Template::Asset | Template::Track) {
        return None;
    }
    let view = e.mil_view.unwrap_or_default();
    let affiliation = affiliation(view.disposition());
    let platform = ontology.platform_type();
    let dimension = match view.environment() {
        Environment::Air => "A",
        Environment::Surface => "S",
        Environment::SubSurface => "U",
        Environment::Land => "G",
        Environment::Unspecified => match platform {
            PlatformType::Uav | PlatformType::Aircraft => "A",
            PlatformType::SurfaceVessel => "S",
            _ => "G",
        },
    };
    // The function, where the platform says one: a military drone, a ground vehicle, infantry.
    let function = match (dimension, platform) {
        ("A", PlatformType::Uav) => "-M-F-Q",
        // A civil fixed-wing aircraft.
        ("A", PlatformType::Aircraft) => "-C-F",
        ("G", PlatformType::Vehicle | PlatformType::Car) => "-E-V",
        ("G", PlatformType::Person) => "-U-C-I",
        _ => "",
    };
    Some(format!("a-{affiliation}-{dimension}{function}"))
}

/// The affiliation letter CoT gives a disposition: the second part of `a-h-G`.
fn affiliation(d: Disposition) -> &'static str {
    match d {
        Disposition::Friendly => "f",
        Disposition::AssumedFriendly => "a",
        Disposition::Hostile => "h",
        Disposition::Suspicious => "s",
        Disposition::Neutral => "n",
        Disposition::Pending => "p",
        Disposition::Unknown | Disposition::Unspecified => "u",
    }
}

/// The disposition an affiliation letter stands for. TAK's exercise letters, joker and faker,
/// are hostile in all but name.
fn disposition(letter: &str) -> Option<Disposition> {
    Some(match letter {
        "f" => Disposition::Friendly,
        "a" => Disposition::AssumedFriendly,
        "h" | "j" | "k" => Disposition::Hostile,
        "s" => Disposition::Suspicious,
        "n" => Disposition::Neutral,
        "p" => Disposition::Pending,
        "u" => Disposition::Unknown,
        _ => return None,
    })
}

/// The CoT event for `e` as of `now_ms`, or None if it isn't an asset or track, has no position,
/// or came in over CoT. An entity that is gone goes out already stale, so clients drop it at once.
pub fn event(e: &Entity, now_ms: i64) -> Option<String> {
    let kind = cot_type(e)?;
    if bridged(e) {
        return None;
    }
    let provenance = e.provenance.clone().unwrap_or_default();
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
         <point lat=\"{lat:.7}\" lon=\"{lon:.7}\" hae=\"{hae:.1}\" ce=\"{ce:.1}\" le=\"9999999.0\"/>\
         <detail><contact callsign=\"{callsign}\"/>\
         <track course=\"{course:.1}\" speed=\"{speed:.2}\"/></detail></event>",
        uid = escape(&e.entity_id),
        time = iso(now_ms),
        start = iso(start.min(now_ms)),
        stale = iso(stale.max(now_ms)),
        lat = p.lat_deg,
        lon = p.lon_deg,
        hae = p.alt_hae_m,
        // The ellipse's long semi-axis as the circle round it; TAK's "unknown" when there is none.
        ce = crate::uncertainty::at(e, now_ms).map_or(UNKNOWN_CE, |u| u.semi_major_m),
        callsign = escape(callsign),
        course = location.heading_deg.rem_euclid(360.0),
        speed = location.speed_mps.max(0.0),
    ))
}

/// `2026-10-28T14:05:10.123Z`, as CoT writes times.
pub(crate) fn iso(ms: i64) -> String {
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

/// What the bridge reads from an event a client sends: who, what, where and how it moves.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Report {
    pub uid: String,
    pub kind: String,
    pub stale_ms: Option<i64>,
    pub lat: f64,
    pub lon: f64,
    pub hae: f64,
    pub callsign: String,
    pub course: f64,
    pub speed: f64,
    /// The circle it is within, metres; None when the sender doesn't know.
    pub ce: Option<f64>,
}

/// Reads one event. None unless it is well-formed CoT: UTF-8 XML with an `event` root that has a
/// sensible uid and type, and a point on the Earth.
pub fn parse(xml: &[u8]) -> Option<Report> {
    let text = std::str::from_utf8(xml).ok()?;
    let mut reader = quick_xml::Reader::from_str(text);
    let mut r = Report::default();
    let (mut root, mut point) = (false, false);
    loop {
        let e = match reader.read_event().ok()? {
            Xml::Start(e) | Xml::Empty(e) => e,
            Xml::Eof => break,
            _ => continue,
        };
        let mut attrs = Vec::new();
        for a in e.attributes() {
            let a = a.ok()?;
            let value = a.normalized_value(XmlVersion::Implicit1_0).ok()?;
            attrs.push((a.key.as_ref().to_string(), value.into_owned()));
        }
        let get = |name: &str| {
            attrs
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
        };
        let num = |name: &str| get(name).and_then(|v| v.parse::<f64>().ok());
        match e.name().as_ref() {
            "event" if !root => {
                root = true;
                r.uid = get("uid")?.to_string();
                r.kind = get("type")?.to_string();
                r.stale_ms = get("stale").and_then(parse_iso);
            }
            _ if !root => return None,
            "point" => {
                point = true;
                r.lat = num("lat")?;
                r.lon = num("lon")?;
                r.hae = num("hae").filter(|h| h.abs() < 1e6).unwrap_or(0.0);
                r.ce = num("ce").filter(|c| *c > 0.0 && *c < UNKNOWN_CE);
            }
            "contact" => r.callsign = get("callsign").unwrap_or("").to_string(),
            "track" => {
                r.course = num("course").unwrap_or(0.0);
                r.speed = num("speed").unwrap_or(0.0);
            }
            _ => {}
        }
    }
    let sane =
        |s: &str, max: usize| !s.is_empty() && s.len() <= max && !s.chars().any(char::is_control);
    let placed = r.lat.abs() <= 90.0 && r.lon.abs() <= 180.0;
    (sane(&r.uid, 128) && sane(&r.kind, 64) && point && placed).then_some(r)
}

/// `2026-10-28T14:05:10.123Z` as milliseconds.
pub(crate) fn parse_iso(s: &str) -> Option<i64> {
    let t = time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).ok()?;
    i64::try_from(t.unix_timestamp_nanos() / 1_000_000).ok()
}

/// What an event from a client comes to.
#[derive(Debug, PartialEq)]
pub enum Inbound {
    /// The client's own position: a friendly asset to publish.
    Position(Entity),
    /// A new affiliation for one of our entities.
    Classify {
        entity_id: String,
        disposition: Disposition,
    },
    /// A keep-alive, or one of ours sent back as it is.
    Nothing,
}

/// What `r` means, given `ours`, the entity it names if we hold one. An error is a reason to drop
/// it: anything that is neither a TAK user's position nor an edit of ours.
pub fn take(r: &Report, ours: Option<&Entity>, now_ms: i64) -> Result<Inbound, &'static str> {
    // The protocol's own, such as the `t-x-c-t` ping.
    if r.kind.starts_with("t-x-") {
        return Ok(Inbound::Nothing);
    }
    // A marker a TAK user drops on the map (a spot or a waypoint) is a point of interest they marked; one of ours
    // sent back is nothing new.
    if ours.is_none() && (r.kind.starts_with("b-m-p-s-m") || r.kind.starts_with("b-m-p-w")) {
        let stale = r.stale_ms.unwrap_or(now_ms + STALE_MS).max(now_ms) + TAK_GRACE_MS;
        let name = if r.callsign.is_empty() {
            &r.uid
        } else {
            &r.callsign
        };
        return Ok(Inbound::Position(Entity {
            entity_id: format!("{TAK_PREFIX}{}", r.uid),
            is_live: true,
            expiry_time: Some(Timestamp {
                seconds: stale.div_euclid(1000),
                nanos: (stale.rem_euclid(1000) * 1_000_000) as i32,
            }),
            ontology: Some(Ontology {
                template: Template::Point as i32,
                ..Default::default()
            }),
            aliases: Some(tak_aliases(name, &r.uid)),
            location: Some(Location {
                position: Some(Position {
                    lat_deg: r.lat,
                    lon_deg: r.lon,
                    alt_hae_m: r.hae,
                }),
                ..Default::default()
            }),
            location_uncertainty: r.ce.map(|ce| LocationUncertainty {
                position_error_ellipse: Some(ErrorEllipse {
                    probability: 0.95,
                    semi_major_m: ce,
                    semi_minor_m: ce,
                    orientation_deg: 0.0,
                }),
            }),
            point_of_interest: Some(PointOfInterest {
                note: "Marked on TAK".into(),
                state: PointState::Open as i32,
                marked_by: name.chars().take(64).collect(),
                ..Default::default()
            }),
            ..Default::default()
        }));
    }
    let letter = r
        .kind
        .strip_prefix("a-")
        .and_then(|rest| rest.split('-').next())
        .ok_or("not a position report")?;
    if let Some(e) = ours {
        if bridged(e) {
            return Err("one of the bridge's own");
        }
        // Only the affiliation is taken: a client can't move, rename or retype what isn't its.
        let to = disposition(letter).ok_or("unknown affiliation")?;
        let held = e.mil_view.unwrap_or_default().disposition();
        if disposition(affiliation(held)) == Some(to) {
            return Ok(Inbound::Nothing);
        }
        return Ok(Inbound::Classify {
            entity_id: e.entity_id.clone(),
            disposition: to,
        });
    }
    // A TAK user's own report is a friendly ground unit, `a-f-G-U-C` and its refinements.
    if !r.kind.starts_with("a-f-G-U-C") {
        return Err("not a TAK user's position, nor one of ours");
    }
    let stale = r.stale_ms.unwrap_or(now_ms + STALE_MS).max(now_ms) + TAK_GRACE_MS;
    let name = if r.callsign.is_empty() {
        &r.uid
    } else {
        &r.callsign
    };
    Ok(Inbound::Position(Entity {
        entity_id: format!("{TAK_PREFIX}{}", r.uid),
        is_live: true,
        expiry_time: Some(Timestamp {
            seconds: stale.div_euclid(1000),
            nanos: (stale.rem_euclid(1000) * 1_000_000) as i32,
        }),
        ontology: Some(Ontology {
            template: Template::Asset as i32,
            platform_type: PlatformType::Person as i32,
            ..Default::default()
        }),
        aliases: Some(tak_aliases(name, &r.uid)),
        // Its own marking, as a NATO symbol (IDENTITY_PLAN step 5).
        symbology: Some(crate::pb::Symbology {
            mil_std_2525c: crate::symbology::from_cot(&r.kind),
        })
        .filter(|s| !s.mil_std_2525c.is_empty()),
        mil_view: Some(MilView {
            disposition: Disposition::Friendly as i32,
            environment: Environment::Land as i32,
        }),
        location: Some(Location {
            position: Some(Position {
                lat_deg: r.lat,
                lon_deg: r.lon,
                alt_hae_m: r.hae,
            }),
            heading_deg: if r.course.is_finite() {
                r.course.rem_euclid(360.0)
            } else {
                0.0
            },
            speed_mps: if r.speed.is_finite() {
                r.speed.max(0.0)
            } else {
                0.0
            },
        }),
        // CoT names no probability for its circle; it is read as ours.
        location_uncertainty: r.ce.map(|ce| LocationUncertainty {
            position_error_ellipse: Some(ErrorEllipse {
                probability: 0.95,
                semi_major_m: ce,
                semi_minor_m: ce,
                orientation_deg: 0.0,
            }),
        }),
        ..Default::default()
    }))
}

/// A piece of a client's stream: one event, or one too long to read.
#[derive(Debug, PartialEq)]
pub enum Frame {
    Event(Vec<u8>),
    Oversized,
}

/// Splits a client's byte stream into events, each ending at its `</event>`. An event that runs
/// past `MAX_EVENT` is reported once and skipped to its end, without being held.
#[derive(Default)]
pub struct Framer {
    buf: Vec<u8>,
    skipping: bool,
}

impl Framer {
    const END: &[u8] = b"</event>";

    pub fn push(&mut self, data: &[u8]) -> Vec<Frame> {
        self.buf.extend_from_slice(data);
        let mut out = Vec::new();
        while let Some(at) = self
            .buf
            .windows(Self::END.len())
            .position(|w| w == Self::END)
        {
            let event: Vec<u8> = self.buf.drain(..at + Self::END.len()).collect();
            if std::mem::take(&mut self.skipping) {
                continue;
            }
            out.push(match event.len() > MAX_EVENT {
                true => Frame::Oversized,
                false => Frame::Event(event),
            });
        }
        if self.buf.len() > MAX_EVENT {
            if !std::mem::replace(&mut self.skipping, true) {
                out.push(Frame::Oversized);
            }
            // Keep only what could be the start of the closing tag.
            let keep = Self::END.len() - 1;
            self.buf.drain(..self.buf.len() - keep);
        }
        out
    }
}

/// Acts on one piece of a client's stream. `who` is the client's callsign once it has reported
/// its own position, which is how its edits are audited.
async fn receive(node: &Node, frame: Frame, who: &mut String) {
    let report = match frame {
        Frame::Event(bytes) => parse(&bytes),
        Frame::Oversized => None,
    };
    let Some(r) = report else {
        return dropped(node, "", "malformed or oversized");
    };
    let ours = node.state.lock().await.store.get(&r.uid);
    let done = match take(&r, ours.as_ref(), Node::now_ms()) {
        Ok(Inbound::Nothing) => return,
        Ok(Inbound::Position(e)) => {
            if !r.callsign.is_empty() {
                *who = r.callsign.chars().filter(|c| *c != '/').take(64).collect();
            }
            let owner = format!("{}/{INTEGRATION}", node.node_id);
            let publish = Request::PublishEntity(PublishEntity { entity: Some(e) });
            node.apply_here(ClientRole::Workload, &owner, publish).await
        }
        Ok(Inbound::Classify {
            entity_id,
            disposition,
        }) => {
            // Applied here as the gateway's own, which its certificate lets it share (§11).
            let by = format!("{}/{INTEGRATION}:{who}", node.node_id);
            let value = Entity {
                mil_view: Some(MilView {
                    disposition: disposition as i32,
                    ..Default::default()
                }),
                ..Default::default()
            };
            let correct = Request::OverrideEntity(OverrideEntity {
                entity_id,
                field_path: "mil_view.disposition".into(),
                value: Some(value),
                ..Default::default()
            });
            node.apply_here(ClientRole::Operator, &by, correct).await
        }
        Err(why) => Err(why.to_string()),
    };
    if let Err(why) = done {
        dropped(node, &r.uid, &why);
    }
}

/// Counts an event dropped, where operators see it.
fn dropped(node: &Node, uid: &str, why: &str) {
    node.bridge_rejected.fetch_add(1, Ordering::Relaxed);
    tracing::debug!(uid, why, "CoT event dropped");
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
    let mut buf = vec![0u8; 16 * 1024];
    let mut framer = Framer::default();
    // Until the client reports its own position and callsign, its edits go down to its address.
    let mut who = peer.to_string();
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
                Ok(n) => {
                    for frame in framer.push(&buf[..n]) {
                        receive(&node, frame, &mut who).await;
                    }
                }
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
                ..Default::default()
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
            assert_eq!(
                got.as_deref(),
                Some(want),
                "{template:?} {platform:?} {d:?}"
            );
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
    fn its_error_goes_out_as_the_circle_round_its_ellipse() {
        let mut e = entity(Template::Track, PlatformType::Car, Disposition::Hostile);
        assert!(event(&e, NOW).unwrap().contains("ce=\"9999999.0\""));
        e.location_uncertainty = Some(LocationUncertainty {
            position_error_ellipse: Some(ErrorEllipse {
                probability: 0.95,
                semi_major_m: 40.0,
                semi_minor_m: 12.0,
                orientation_deg: 65.0,
            }),
        });
        // Published half a second before now, at 12.5 m/s: grown by 6.25 m.
        let xml = event(&e, NOW).unwrap();
        assert!(
            xml.contains("ce=\"46.2\"") || xml.contains("ce=\"46.3\""),
            "{xml}"
        );
    }

    #[test]
    fn a_marker_comes_in_as_a_point_and_ours_go_out_as_markers() {
        let marker = SA
            .replace("type=\"a-f-G-U-C\"", "type=\"b-m-p-s-m\"")
            .replace("callsign=\"VIPER\"", "callsign=\"Ridge\"");
        let r = parse(marker.as_bytes()).unwrap();
        let Ok(Inbound::Position(e)) = take(&r, None, NOW) else {
            panic!("a point");
        };
        assert_eq!(e.ontology.as_ref().unwrap().template(), Template::Point);
        let poi = e.point_of_interest.as_ref().unwrap();
        assert_eq!(
            (poi.marked_by.as_str(), poi.state()),
            ("Ridge", PointState::Open)
        );
        let mut ours = e.clone();
        ours.provenance = None;
        assert!(event(&ours, NOW).unwrap().contains("type=\"b-m-p-s-m\""));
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
            ..Default::default()
        });
        let xml = event(&e, NOW).unwrap();
        assert!(
            xml.contains("callsign=\"A&amp;B &quot;&lt;x&gt;&quot;\""),
            "{xml}"
        );

        e.provenance.as_mut().unwrap().integration_name = "gw-1/cot".into();
        assert_eq!(event(&e, NOW), None);
        e.provenance = None;
        e.location = None;
        assert_eq!(event(&e, NOW), None, "no position, nothing to show");
    }

    /// What ATAK sends as its own position, trimmed of nothing.
    const SA: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><event version="2.0" uid="ANDROID-589520ccfcd20f01" type="a-f-G-U-C" time="2026-10-28T14:05:09.000Z" start="2026-10-28T14:05:09.000Z" stale="2026-10-28T14:11:24.000Z" how="h-e"><point lat="31.0612345" lon="-7.9012345" hae="1520.3" ce="9999999.0" le="9999999.0"/><detail><takv os="34" version="4.10.0" device="GOOGLE PIXEL 8" platform="ATAK-CIV"/><contact endpoint="*:-1:stcp" callsign="VIPER"/><uid Droid="VIPER"/><__group role="Team Member" name="Cyan"/><status battery="88"/><track course="45.0" speed="1.4"/></detail></event>"#;

    #[test]
    fn a_tak_report_is_read() {
        let r = parse(SA.as_bytes()).unwrap();
        assert_eq!(r.uid, "ANDROID-589520ccfcd20f01");
        assert_eq!(r.kind, "a-f-G-U-C");
        assert_eq!(r.callsign, "VIPER");
        assert_eq!((r.lat, r.lon, r.hae), (31.0612345, -7.9012345, 1520.3));
        assert_eq!((r.course, r.speed), (45.0, 1.4));
        assert_eq!(r.stale_ms, Some(1_793_196_684_000));

        for bad in [
            "not xml at all</event>".to_string(),
            SA.replace("<point lat=\"31.0612345\"", "<point lat=\"131.0\""),
            SA.replace("<event version", "<evil version")
                .replace("</event>", "</evil>"),
            SA.replace(" uid=\"ANDROID-589520ccfcd20f01\"", ""),
            SA.replace("<point", "<pointless").replace("hae=", "x="),
            SA.replace("callsign=\"VIPER\"", "callsign=\"VIPER"),
        ] {
            assert_eq!(parse(bad.as_bytes()), None, "{bad}");
        }
    }

    #[test]
    fn a_tak_user_becomes_a_friendly_asset() {
        let r = parse(SA.as_bytes()).unwrap();
        let Ok(Inbound::Position(e)) = take(&r, None, NOW) else {
            panic!("a position");
        };
        assert_eq!(e.entity_id, "tak-ANDROID-589520ccfcd20f01");
        let aliases = e.aliases.unwrap();
        assert_eq!(aliases.name, "VIPER");
        assert_eq!(
            (
                aliases.alternate_ids[0].id.as_str(),
                aliases.alternate_ids[0].r#type()
            ),
            ("ANDROID-589520ccfcd20f01", AltIdType::TakUid),
            "its TAK uid is another name it goes by"
        );
        assert_eq!(
            e.symbology.as_ref().map(|s| s.mil_std_2525c.as_str()),
            Some("SFGPUC---------"),
            "its own marking, as a NATO symbol"
        );
        assert_eq!(e.ontology.unwrap().template(), Template::Asset);
        assert_eq!(e.mil_view.unwrap().disposition(), Disposition::Friendly);
        // TAK's "unknown" error is no ellipse; a real one is a circle.
        assert!(e.location_uncertainty.is_none());
        let fixed = parse(SA.replace("ce=\"9999999.0\"", "ce=\"12.5\"").as_bytes()).unwrap();
        let Ok(Inbound::Position(f)) = take(&fixed, None, NOW) else {
            panic!("a position");
        };
        let u = f
            .location_uncertainty
            .unwrap()
            .position_error_ellipse
            .unwrap();
        assert_eq!((u.semi_major_m, u.semi_minor_m), (12.5, 12.5));
        // Two minutes past its own stale.
        assert_eq!(
            ms(e.expiry_time.as_ref().unwrap()),
            1_793_196_684_000 + 120_000
        );

        // Somebody else's marker on an unknown uid is nothing we take.
        let hostile = Report {
            kind: "a-h-G".into(),
            ..r.clone()
        };
        assert!(take(&hostile, None, NOW).is_err());
        let ping = Report {
            kind: "t-x-c-t".into(),
            ..r
        };
        assert_eq!(take(&ping, None, NOW), Ok(Inbound::Nothing));
    }

    #[test]
    fn an_edit_of_ours_changes_its_disposition_and_nothing_else() {
        let ours = entity(Template::Track, PlatformType::Car, Disposition::Unknown);
        let r = Report {
            uid: "trk-1".into(),
            kind: "a-h-G-E-V".into(),
            lat: 10.0,
            lon: 10.0,
            callsign: "RENAMED".into(),
            ..Default::default()
        };
        assert_eq!(
            take(&r, Some(&ours), NOW),
            Ok(Inbound::Classify {
                entity_id: "trk-1".into(),
                disposition: Disposition::Hostile,
            })
        );
        // Ours sent back as we sent it doesn't echo.
        let back = Report {
            kind: "a-u-G-E-V".into(),
            ..r.clone()
        };
        assert_eq!(take(&back, Some(&ours), NOW), Ok(Inbound::Nothing));
        let mut unset = ours.clone();
        unset.mil_view = None;
        assert_eq!(take(&back, Some(&unset), NOW), Ok(Inbound::Nothing));

        let odd = Report {
            kind: "a-x-G".into(),
            ..r.clone()
        };
        assert!(take(&odd, Some(&ours), NOW).is_err());
        let mut tak = ours;
        tak.provenance.as_mut().unwrap().integration_name = "gw-1/cot".into();
        assert!(
            take(&r, Some(&tak), NOW).is_err(),
            "a TAK user's own asset isn't edited"
        );
    }

    #[test]
    fn the_stream_splits_into_events_and_skips_oversized_ones() {
        let mut f = Framer::default();
        let two = format!(
            "{SA}
{SA}"
        );
        let (a, b) = two.as_bytes().split_at(100);
        assert_eq!(f.push(a), []);
        let frames = f.push(b);
        assert_eq!(frames.len(), 2);
        assert!(matches!(&frames[1], Frame::Event(e) if e.ends_with(b"</event>")));

        // An event that never ends within the limit is reported once, then skipped to its end.
        let mut long = String::from("<event uid=\"x\" type=\"a-f-G\"><detail><remarks>");
        long.push_str(&"x".repeat(MAX_EVENT));
        let mut frames = Vec::new();
        for chunk in long.as_bytes().chunks(16 * 1024) {
            frames.extend(f.push(chunk));
        }
        assert_eq!(frames, [Frame::Oversized]);
        assert!(f.buf.len() < 16, "nothing of it is kept");
        let frames = f.push(format!("more</remarks></detail></event>{SA}").as_bytes());
        assert_eq!(frames.len(), 1, "only the next event");
        assert!(matches!(&frames[0], Frame::Event(e) if parse(e).is_some()));
    }
}
