//! The node's end of the flight controller link: connects (and reconnects), sends the heartbeat at 10 Hz and
//! whatever the node has to say, and takes in State, Health, the controller's reports and the firmware's identity. The flight controller is reached over TCP, as
//! `mcu-sitl` serves it, or (on the board) a serial port; both are a byte stream to this code.

use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

use super::Command;
use super::wire::{self, Frame, Message, Reader};
use crate::node::Node;

const HEARTBEAT: Duration = Duration::from_millis(100);
/// No State for this long and the flight controller counts as lost, whatever the socket says.
const SILENCE: Duration = Duration::from_secs(1);
/// How often the asset is republished with what the flight controller reports, at most.
const REPUBLISH: Duration = Duration::from_millis(200);
const RETRY: Duration = Duration::from_secs(1);

/// Where the flight controller is: `tcp:<host>:<port>` or `serial:<port>:<baud>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Endpoint {
    Tcp(String),
    Serial { port: String, baud: u32 },
}

impl std::str::FromStr for Endpoint {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        if let Some(addr) = s.strip_prefix("tcp:") {
            return Ok(Endpoint::Tcp(addr.to_string()));
        }
        if let Some(rest) = s.strip_prefix("serial:") {
            let (port, baud) = rest
                .rsplit_once(':')
                .ok_or("expected serial:<port>:<baud>")?;
            let baud = baud
                .parse()
                .map_err(|_| format!("not a baud rate: {baud}"))?;
            return Ok(Endpoint::Serial {
                port: port.to_string(),
                baud,
            });
        }
        Err("expected tcp:<host>:<port> or serial:<port>:<baud>".into())
    }
}

impl std::fmt::Display for Endpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Endpoint::Tcp(addr) => write!(f, "tcp:{addr}"),
            Endpoint::Serial { port, baud } => write!(f, "serial:{port}:{baud}"),
        }
    }
}

/// Runs the link for as long as the node does.
pub fn spawn(node: Arc<Node>, endpoint: Endpoint, mut commands: mpsc::UnboundedReceiver<Command>) {
    tokio::spawn(async move {
        let mut said_unreachable = false;
        loop {
            match open(&endpoint).await {
                Ok((rd, wr)) => {
                    said_unreachable = false;
                    tracing::info!(%endpoint, "flight controller link up");
                    let why = serve(&node, rd, wr, &mut commands).await;
                    tracing::warn!(%endpoint, why, "flight controller link down");
                }
                Err(e) if !said_unreachable => {
                    said_unreachable = true;
                    tracing::warn!(%endpoint, error = %e, "can't reach the flight controller; retrying every second");
                }
                Err(_) => {}
            }
            lost(&node).await;
            tokio::time::sleep(RETRY).await;
        }
    });
}

pub(super) type Halves = (
    Box<dyn AsyncRead + Unpin + Send>,
    Box<dyn AsyncWrite + Unpin + Send>,
);

async fn open(endpoint: &Endpoint) -> std::io::Result<Halves> {
    match endpoint {
        Endpoint::Tcp(addr) => {
            let stream = tokio::net::TcpStream::connect(addr).await?;
            stream.set_nodelay(true)?;
            let (rd, wr) = stream.into_split();
            Ok((Box::new(rd), Box::new(wr)))
        }
        Endpoint::Serial { port, baud } => super::serial::open(port, *baud),
    }
}

/// The node no longer hears its flight controller: say so on the asset.
async fn lost(node: &Node) {
    let was = {
        let mut st = node.state.lock().await;
        let Some(mcu) = st.mcu.as_mut() else { return };
        // Whatever is on the other end next time has to say again which firmware it runs, and what it holds.
        mcu.identity = None;
        mcu.guard = None;
        std::mem::replace(&mut mcu.connected, false)
    };
    if was {
        node.refresh_flown_asset().await;
    }
}

/// Talks to one connection until it fails. Returns why it ended.
async fn serve(
    node: &Arc<Node>,
    mut rd: Box<dyn AsyncRead + Unpin + Send>,
    mut wr: Box<dyn AsyncWrite + Unpin + Send>,
    commands: &mut mpsc::UnboundedReceiver<Command>,
) -> &'static str {
    // Anything asked while the link was down is out of date now.
    while commands.try_recv().is_ok() {}
    let mut nonce = [0u8; 2];
    let _ = getrandom::fill(&mut nonce);
    let session = u16::from_le_bytes(nonce).max(1);
    let mut seq = 0u32;
    let start = Instant::now();
    let mut beat = tokio::time::interval(HEARTBEAT);
    let mut reader = Reader::default();
    let mut buf = [0u8; 512];
    let mut heard = Instant::now();
    let mut published = Instant::now() - REPUBLISH;
    let mut last: Option<wire::State> = None;

    loop {
        let messages = tokio::select! {
            _ = beat.tick() => {
                if heard.elapsed() > SILENCE {
                    return "the flight controller went quiet";
                }
                vec![Message::Heartbeat { node_ms: start.elapsed().as_millis() as u32 }]
            }
            command = commands.recv() => match command {
                Some(Command::Setpoint(sp)) => vec![Message::Setpoint(sp)],
                Some(Command::Arm(c)) => vec![Message::ArmContingency(c)],
                Some(Command::Resume) => vec![Message::Resume],
                // The fences' windows are in wall-clock time; the MCU tells the time by the heartbeat's clock.
                Some(Command::Guard { id, upload }) => upload.frames(
                    id,
                    (Node::now_ms() / 1000).clamp(0, i64::from(u32::MAX)) as u32,
                    start.elapsed().as_millis() as u32,
                ),
                None => return "the node is stopping",
            },
            n = rd.read(&mut buf) => {
                let n = match n {
                    Ok(0) | Err(_) => return "the connection closed",
                    Ok(n) => n,
                };
                for &byte in &buf[..n] {
                    match reader.push(byte) {
                        Some(Ok(frame)) => {
                            heard = Instant::now();
                            let (state, identified, trip) = take(node, frame).await;
                            if identified {
                                node.refresh_flown_asset().await;
                            }
                            if let Some(t) = trip {
                                super::trips::take(node, t).await;
                            }
                            if let Some(state) = state {
                                // Changes of mode or contingency go up at once; positions at most 5 times a second.
                                let changed = last.is_none_or(|l| {
                                    (l.mode, l.contingency, l.armed) != (state.mode, state.contingency, state.armed)
                                });
                                last = Some(state);
                                if changed || published.elapsed() >= REPUBLISH {
                                    published = Instant::now();
                                    node.refresh_flown_asset().await;
                                }
                            }
                        }
                        Some(Err(e)) => tracing::debug!(?e, "bad frame from the flight controller"),
                        None => {}
                    }
                }
                continue;
            }
        };
        let mut bytes = Vec::new();
        for message in messages {
            seq += 1;
            bytes.extend(wire::encode(&Frame {
                session,
                seq,
                message,
            }));
        }
        if wr.write_all(&bytes).await.is_err() {
            return "the connection closed";
        }
    }
}

/// Keeps what a frame from the flight controller says. Returns the State, if it was one, whether the flight
/// controller has just said (or changed) which firmware it runs, and a monitor's trip, if it was one.
async fn take(node: &Node, frame: Frame) -> (Option<wire::State>, bool, Option<wire::GuardTrip>) {
    let mut st = node.state.lock().await;
    let Some(mcu) = st.mcu.as_mut() else {
        return (None, false, None);
    };
    let state = match frame.message {
        Message::State(s) => {
            if !mcu.connected {
                tracing::info!(asset = %mcu.asset_id, "flight controller reporting");
            }
            mcu.connected = true;
            if mcu
                .state
                .is_some_and(|old| old.contingency != s.contingency)
            {
                tracing::warn!(asset = %mcu.asset_id, contingency = super::contingency_name(s.contingency), "flight controller contingency changed");
            }
            mcu.state = Some(s);
            Some(s)
        }
        Message::Health(h) => {
            mcu.health = Some(h);
            None
        }
        Message::GuardStatus(g) => {
            if g.why != wire::GuardWhy::None && mcu.guard.is_none_or(|old| old.refused != g.refused) {
                tracing::warn!(asset = %mcu.asset_id, upload = g.refused, why = ?g.why, "the flight controller refused the guard data");
            }
            mcu.guard = Some(g);
            None
        }
        Message::ControllerReport(r) => {
            mcu.report = Some(r);
            let identity = mcu.identity;
            if let Some(log) = mcu.log.as_mut()
                && let Err(e) = log.write(identity.as_ref(), &r)
            {
                tracing::warn!(path = %log.path().display(), error = %e, "can't write the controller log; stopping it");
                mcu.log = None;
            }
            None
        }
        Message::GuardTrip(t) => return (None, false, Some(t)),
        Message::Identity(i) => {
            if mcu.identity == Some(i) {
                return (None, false, None);
            }
            mcu.identity = Some(i);
            let (vehicle, board) = (wire::name_str(&i.vehicle), wire::name_str(&i.board));
            match mcu.wrong_firmware() {
                Some(_) => tracing::error!(
                    asset = %mcu.asset_id, vehicle, board, expected = mcu.expected_vehicle.as_deref(),
                    "the flight controller runs another vehicle's firmware; sending it nothing but the heartbeat"
                ),
                None => {
                    tracing::info!(asset = %mcu.asset_id, vehicle, board, "flight controller firmware")
                }
            }
            return (None, true, None);
        }
        // The node's own messages, coming back: not the flight controller's to send.
        _ => None,
    };
    (state, false, None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoints_parse() {
        assert_eq!(
            "tcp:127.0.0.1:5760".parse(),
            Ok(Endpoint::Tcp("127.0.0.1:5760".into()))
        );
        assert_eq!(
            "serial:COM5:921600".parse(),
            Ok(Endpoint::Serial {
                port: "COM5".into(),
                baud: 921_600
            })
        );
        assert!("serial:COM5".parse::<Endpoint>().is_err());
        assert!("udp:1.2.3.4:5".parse::<Endpoint>().is_err());
    }
}
