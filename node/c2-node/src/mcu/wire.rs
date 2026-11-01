//! The link between the node and the MCU: a dozen fixed messages, framed with COBS and a CRC-32.
//! `docs/reference/MCU_CONTRACT.md` is the specification; `firmware/core/wire.hpp` is the other side, and both are
//! tested against the same golden frames in `firmware/contract/vectors.txt`.

pub const VERSION: u8 = 1;
/// The longest frame on the link, delimiter included.
pub const MAX_FRAME: usize = 64;

const HEADER: usize = 8;
const CRC: usize = 4;
const MAX_RAW: usize = MAX_FRAME - 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Mode {
    Hold = 0,
    Position = 1,
    Velocity = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Contingency {
    None = 0,
    Loiter = 1,
    Return = 2,
    Land = 3,
}

/// Local east-north-up metres (or metres per second) from home.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub e: f32,
    pub n: f32,
    pub u: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setpoint {
    pub mode: Mode,
    pub position: Vec3,
    pub velocity: Vec3,
    /// Clockwise from north, [0, 360).
    pub heading_deg: f32,
    /// m/s.
    pub speed_limit: f32,
    pub valid_for_ms: u16,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    pub mode: Mode,
    /// The contingency being flown, or `None`.
    pub contingency: Contingency,
    /// The one that will be flown if the heartbeat stops.
    pub armed: Contingency,
    pub position: Vec3,
    pub velocity: Vec3,
    pub heading_deg: f32,
    pub battery_pct: u8,
    /// The last node frame the MCU accepted.
    pub last_seq: u32,
    pub uptime_ms: u32,
}

pub mod fault {
    pub const HEARTBEAT_LOST: u32 = 1 << 0;
    pub const BATTERY_LOW: u32 = 1 << 1;
    pub const SOLVER_FAILED: u32 = 1 << 2;
    pub const LOOP_OVERRUN: u32 = 1 << 3;
    pub const OUTSIDE_ENVELOPE: u32 = 1 << 4;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Health {
    /// `fault::` bits.
    pub faults: u32,
    /// Frames the MCU rejected since start-up, saturating: COBS, length, CRC, type or field.
    pub bad_frame: u16,
    pub bad_version: u16,
    pub out_of_sequence: u16,
    pub out_of_envelope: u16,
    /// The slowest controller step in the last second.
    pub solve_us_max: u16,
    /// Loop cycles that missed their deadline, saturating.
    pub overruns: u16,
}

pub mod report {
    /// Every step since the last report.
    pub const CONVERGED: u8 = 1 << 0;
    /// Any step.
    pub const SATURATED: u8 = 1 << 1;
    /// Any step: the autopilot flew its proportional controller instead.
    pub const FELL_BACK: u8 = 1 << 2;
}

/// What the controller did over the last 100 ms, for monitoring it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ControllerReport {
    pub uptime_ms: u32,
    /// The slowest step.
    pub solve_us_max: u16,
    /// The most in one step.
    pub iterations: u16,
    /// The largest a step stopped at.
    pub residual: f32,
    /// `report::` bits.
    pub flags: u8,
    /// The last step's: what each one is depends on the vehicle (its `profile.hpp`).
    pub channels: [f32; 4],
}

/// A name on the link: printable ASCII, padded with zeros.
pub type Name = [u8; 16];

pub fn name(s: &str) -> Name {
    let mut n = [0; 16];
    for (d, c) in n.iter_mut().zip(s.bytes()) {
        *d = c;
    }
    n
}

pub fn name_str(n: &Name) -> String {
    n.iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as char)
        .collect()
}

/// Which firmware this is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    /// Its folder in `firmware/vehicles`.
    pub vehicle: Name,
    /// Its folder in `firmware/boards`.
    pub board: Name,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Message {
    /// Node to MCU. The node's monotonic clock, for measuring the link.
    Heartbeat {
        node_ms: u32,
    },
    Setpoint(Setpoint),
    /// Never `Contingency::None`.
    ArmContingency(Contingency),
    Resume,
    /// MCU to node.
    State(State),
    Health(Health),
    ControllerReport(ControllerReport),
    Identity(Identity),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// The sender's, new each time it starts.
    pub session: u16,
    /// Increases by at least one per frame within a session.
    pub seq: u32,
    pub message: Message,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Not valid COBS.
    Cobs,
    /// Too long, too short, or the wrong length for its type.
    Length,
    Crc,
    /// A version this node doesn't speak.
    Version,
    /// An unknown message type.
    Type,
    /// An enum out of range or a float that isn't finite.
    Field,
}

fn type_and_body(message: &Message) -> (u8, Vec<u8>) {
    let mut b = Vec::with_capacity(40);
    let vec3 = |b: &mut Vec<u8>, v: &Vec3| {
        for x in [v.e, v.n, v.u] {
            b.extend_from_slice(&x.to_le_bytes());
        }
    };
    let t = match message {
        Message::Heartbeat { node_ms } => {
            b.extend_from_slice(&node_ms.to_le_bytes());
            0x01
        }
        Message::Setpoint(m) => {
            b.push(m.mode as u8);
            vec3(&mut b, &m.position);
            vec3(&mut b, &m.velocity);
            b.extend_from_slice(&m.heading_deg.to_le_bytes());
            b.extend_from_slice(&m.speed_limit.to_le_bytes());
            b.extend_from_slice(&m.valid_for_ms.to_le_bytes());
            0x02
        }
        Message::ArmContingency(c) => {
            b.push(*c as u8);
            0x03
        }
        Message::Resume => 0x04,
        Message::State(m) => {
            b.extend_from_slice(&[m.mode as u8, m.contingency as u8, m.armed as u8]);
            vec3(&mut b, &m.position);
            vec3(&mut b, &m.velocity);
            b.extend_from_slice(&m.heading_deg.to_le_bytes());
            b.push(m.battery_pct);
            b.extend_from_slice(&m.last_seq.to_le_bytes());
            b.extend_from_slice(&m.uptime_ms.to_le_bytes());
            0x81
        }
        Message::Health(m) => {
            b.extend_from_slice(&m.faults.to_le_bytes());
            for x in [
                m.bad_frame,
                m.bad_version,
                m.out_of_sequence,
                m.out_of_envelope,
                m.solve_us_max,
                m.overruns,
            ] {
                b.extend_from_slice(&x.to_le_bytes());
            }
            0x82
        }
        Message::ControllerReport(m) => {
            b.extend_from_slice(&m.uptime_ms.to_le_bytes());
            b.extend_from_slice(&m.solve_us_max.to_le_bytes());
            b.extend_from_slice(&m.iterations.to_le_bytes());
            b.extend_from_slice(&m.residual.to_le_bytes());
            b.push(m.flags);
            for c in m.channels {
                b.extend_from_slice(&c.to_le_bytes());
            }
            0x83
        }
        Message::Identity(m) => {
            b.extend_from_slice(&m.vehicle);
            b.extend_from_slice(&m.board);
            0x84
        }
    };
    (t, b)
}

fn body_size(t: u8) -> Option<usize> {
    Some(match t {
        0x01 => 4,
        0x02 => 35,
        0x03 => 1,
        0x04 => 0,
        0x81 => 40,
        0x82 => 16,
        0x83 => 29,
        0x84 => 32,
        _ => return None,
    })
}

/// Reads little-endian fields, remembering whether any of them was invalid.
struct Parser<'a> {
    b: &'a [u8],
    bad: bool,
}

impl Parser<'_> {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let (head, rest) = self.b.split_at(N);
        self.b = rest;
        head.try_into().unwrap()
    }
    fn u8(&mut self) -> u8 {
        self.take::<1>()[0]
    }
    fn u16(&mut self) -> u16 {
        u16::from_le_bytes(self.take())
    }
    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take())
    }
    fn f32(&mut self) -> f32 {
        let v = f32::from_le_bytes(self.take());
        self.bad |= !v.is_finite();
        v
    }
    fn vec3(&mut self) -> Vec3 {
        Vec3 {
            e: self.f32(),
            n: self.f32(),
            u: self.f32(),
        }
    }
    fn mode(&mut self) -> Mode {
        match self.u8() {
            0 => Mode::Hold,
            1 => Mode::Position,
            2 => Mode::Velocity,
            _ => {
                self.bad = true;
                Mode::Hold
            }
        }
    }
    /// Printable ASCII, then zeros to the end.
    fn name(&mut self) -> Name {
        let n: Name = self.take();
        let used = n.iter().take_while(|&&c| c != 0).count();
        self.bad |= !n[..used].iter().all(|c| (0x20..=0x7E).contains(c))
            || n[used..].iter().any(|&c| c != 0);
        n
    }
    fn contingency(&mut self) -> Contingency {
        match self.u8() {
            0 => Contingency::None,
            1 => Contingency::Loiter,
            2 => Contingency::Return,
            3 => Contingency::Land,
            _ => {
                self.bad = true;
                Contingency::None
            }
        }
    }
}

/// Encodes a frame, delimiter included.
pub fn encode(frame: &Frame) -> Vec<u8> {
    let (t, body) = type_and_body(&frame.message);
    let mut raw = Vec::with_capacity(MAX_RAW);
    raw.extend_from_slice(&[VERSION, t]);
    raw.extend_from_slice(&frame.session.to_le_bytes());
    raw.extend_from_slice(&frame.seq.to_le_bytes());
    raw.extend_from_slice(&body);
    raw.extend_from_slice(&crc32(&raw).to_le_bytes());
    let mut out = cobs_encode(&raw);
    out.push(0);
    out
}

/// Decodes one frame's bytes, without the delimiter.
pub fn decode(bytes: &[u8]) -> Result<Frame, Error> {
    let raw = cobs_decode(bytes).ok_or(Error::Cobs)?;
    if raw.len() < HEADER + CRC || raw.len() > MAX_RAW {
        return Err(Error::Length);
    }
    let (body, crc) = raw.split_at(raw.len() - CRC);
    if u32::from_le_bytes(crc.try_into().unwrap()) != crc32(body) {
        return Err(Error::Crc);
    }
    let mut p = Parser {
        b: body,
        bad: false,
    };
    if p.u8() != VERSION {
        return Err(Error::Version);
    }
    let t = p.u8();
    let size = body_size(t).ok_or(Error::Type)?;
    if body.len() != HEADER + size {
        return Err(Error::Length);
    }
    let session = p.u16();
    let seq = p.u32();
    let message = match t {
        0x01 => Message::Heartbeat { node_ms: p.u32() },
        0x02 => Message::Setpoint(Setpoint {
            mode: p.mode(),
            position: p.vec3(),
            velocity: p.vec3(),
            heading_deg: p.f32(),
            speed_limit: p.f32(),
            valid_for_ms: p.u16(),
        }),
        0x03 => {
            let c = p.contingency();
            p.bad |= c == Contingency::None;
            Message::ArmContingency(c)
        }
        0x04 => Message::Resume,
        0x81 => Message::State(State {
            mode: p.mode(),
            contingency: p.contingency(),
            armed: p.contingency(),
            position: p.vec3(),
            velocity: p.vec3(),
            heading_deg: p.f32(),
            battery_pct: p.u8(),
            last_seq: p.u32(),
            uptime_ms: p.u32(),
        }),
        0x82 => Message::Health(Health {
            faults: p.u32(),
            bad_frame: p.u16(),
            bad_version: p.u16(),
            out_of_sequence: p.u16(),
            out_of_envelope: p.u16(),
            solve_us_max: p.u16(),
            overruns: p.u16(),
        }),
        0x83 => {
            let m = ControllerReport {
                uptime_ms: p.u32(),
                solve_us_max: p.u16(),
                iterations: p.u16(),
                residual: p.f32(),
                flags: p.u8(),
                channels: [p.f32(), p.f32(), p.f32(), p.f32()],
            };
            p.bad |= m.flags & !(report::CONVERGED | report::SATURATED | report::FELL_BACK) != 0;
            Message::ControllerReport(m)
        }
        _ => Message::Identity(Identity {
            vehicle: p.name(),
            board: p.name(),
        }),
    };
    if p.bad {
        return Err(Error::Field);
    }
    Ok(Frame {
        session,
        seq,
        message,
    })
}

/// Collects bytes from the link and yields a result each time a delimiter ends a frame. Bytes after an overlong
/// frame are dropped up to the next delimiter, so a lost or corrupt byte costs one frame, never the stream.
#[derive(Default)]
pub struct Reader {
    buf: Vec<u8>,
    overflow: bool,
}

impl Reader {
    pub fn push(&mut self, byte: u8) -> Option<Result<Frame, Error>> {
        if byte != 0 {
            if self.buf.len() == MAX_FRAME {
                self.overflow = true;
            } else {
                self.buf.push(byte);
            }
            return None;
        }
        let overflow = std::mem::take(&mut self.overflow);
        let buf = std::mem::take(&mut self.buf);
        if overflow {
            return Some(Err(Error::Length));
        }
        if buf.is_empty() {
            return None; // Back-to-back delimiters: an idle line, not a frame.
        }
        Some(decode(&buf))
    }
}

/// CRC-32 as in Ethernet and zlib (reflected 0x04C11DB7, init and final xor 0xFFFFFFFF).
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &b in bytes {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}

/// COBS: replaces every zero so the only zero on the link is the delimiter.
fn cobs_encode(input: &[u8]) -> Vec<u8> {
    let mut out = vec![0];
    let mut code_at = 0;
    for &b in input {
        if b != 0 {
            out.push(b);
        }
        if b == 0 || out.len() - code_at == 0xFF {
            out[code_at] = (out.len() - code_at) as u8;
            code_at = out.len();
            out.push(0);
        }
    }
    out[code_at] = (out.len() - code_at) as u8;
    out
}

fn cobs_decode(input: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0;
    while i < input.len() {
        let code = input[i] as usize;
        i += 1;
        if code == 0 || i + code - 1 > input.len() {
            return None;
        }
        for _ in 1..code {
            if input[i] == 0 {
                return None;
            }
            out.push(input[i]);
            i += 1;
        }
        if code != 0xFF && i < input.len() {
            out.push(0);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const VECTORS: &str = include_str!("../../../../firmware/contract/vectors.txt");

    fn vectors() -> Vec<(&'static str, Vec<u8>)> {
        VECTORS
            .lines()
            .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
            .map(|l| {
                let (name, hex) = l.split_once(' ').unwrap();
                let bytes = (0..hex.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap());
                (name, bytes.collect())
            })
            .collect()
    }

    /// The values behind each golden frame, as listed in MCU_CONTRACT.md.
    fn golden(name: &str) -> Frame {
        let v = |e, n, u| Vec3 { e, n, u };
        let (session, seq, message) = match name {
            "heartbeat" => (0x1234, 1, Message::Heartbeat { node_ms: 1000 }),
            "setpoint" => (
                0x1234,
                2,
                Message::Setpoint(Setpoint {
                    mode: Mode::Position,
                    position: v(100.5, -20.25, 120.0),
                    velocity: v(0.0, 0.0, 0.0),
                    heading_deg: 90.0,
                    speed_limit: 15.0,
                    valid_for_ms: 500,
                }),
            ),
            "arm_return" => (0x1234, 3, Message::ArmContingency(Contingency::Return)),
            "resume" => (0x1234, 4, Message::Resume),
            "state" => (
                0x00AB,
                7,
                Message::State(State {
                    mode: Mode::Position,
                    contingency: Contingency::None,
                    armed: Contingency::Return,
                    position: v(1.5, 2.5, 30.0),
                    velocity: v(0.25, -0.5, 0.0),
                    heading_deg: 45.0,
                    battery_pct: 82,
                    last_seq: 2,
                    uptime_ms: 123456,
                }),
            ),
            "health" => (
                0x00AB,
                8,
                Message::Health(Health {
                    faults: 0b10010,
                    bad_frame: 1,
                    bad_version: 2,
                    out_of_sequence: 3,
                    out_of_envelope: 4,
                    solve_us_max: 850,
                    overruns: 0,
                }),
            ),
            "controller" => (
                0x00AB,
                9,
                Message::ControllerReport(ControllerReport {
                    uptime_ms: 123456,
                    solve_us_max: 850,
                    iterations: 12,
                    residual: 0.03125,
                    flags: report::CONVERGED | report::SATURATED,
                    channels: [12.5, 8.0, 3.75, 0.0],
                }),
            ),
            "identity" => (
                0x00AB,
                10,
                Message::Identity(Identity {
                    vehicle: super::name("quadcopter"),
                    board: super::name("nucleo-g474re"),
                }),
            ),
            other => panic!("no values for vector {other}"),
        };
        Frame {
            session,
            seq,
            message,
        }
    }

    fn read_all(bytes: &[u8]) -> Vec<Result<Frame, Error>> {
        let mut r = Reader::default();
        bytes.iter().filter_map(|&b| r.push(b)).collect()
    }

    /// A frame with the given header fields and body, which `encode` would refuse to make.
    fn raw_frame(version: u8, t: u8, body: &[u8]) -> Vec<u8> {
        let mut raw = vec![version, t, 0x34, 0x12, 9, 0, 0, 0];
        raw.extend_from_slice(body);
        raw.extend_from_slice(&crc32(&raw).to_le_bytes());
        let mut out = cobs_encode(&raw);
        out.push(0);
        out
    }

    fn error_of(bytes: &[u8]) -> Option<Error> {
        let results = read_all(bytes);
        assert_eq!(results.len(), 1);
        results[0].err()
    }

    #[test]
    fn crc_check_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }

    #[test]
    fn every_message_matches_its_golden_frame() {
        let vectors = vectors();
        assert_eq!(vectors.len(), 8);
        for (name, bytes) in vectors {
            let frame = golden(name);
            assert_eq!(encode(&frame), bytes, "{name} encodes differently");
            assert!(bytes.len() <= MAX_FRAME);
            assert_eq!(
                read_all(&bytes),
                vec![Ok(frame)],
                "{name} decodes differently"
            );
        }
    }

    #[test]
    fn a_corrupt_frame_is_rejected_and_the_next_one_still_reads() {
        let good = encode(&golden("setpoint"));
        for i in 0..good.len() - 1 {
            for bit in 0..8 {
                let mut bad = good.clone();
                bad[i] ^= 1 << bit;
                bad.extend_from_slice(&good);
                let results = read_all(&bad);
                let (last, before) = results.split_last().unwrap();
                assert_eq!(*last, Ok(golden("setpoint")), "byte {i} bit {bit}");
                assert!(
                    before.iter().all(|r| r.is_err()),
                    "byte {i} bit {bit} got through"
                );
            }
        }
    }

    #[test]
    fn garbage_and_floods_cost_only_themselves() {
        let good = encode(&golden("heartbeat"));
        let mut noisy = vec![0x55, 0xAA, 0x13, 0x00];
        noisy.extend_from_slice(&good);
        let results = read_all(&noisy);
        assert!(results[0].is_err());
        assert_eq!(results[1], Ok(golden("heartbeat")));

        let mut flood = vec![0x41; 200];
        flood.push(0);
        flood.extend_from_slice(&good);
        assert_eq!(
            read_all(&flood),
            vec![Err(Error::Length), Ok(golden("heartbeat"))]
        );

        let mut cut = good[..10].to_vec();
        cut.push(0);
        assert!(error_of(&cut).is_some());
        assert_eq!(read_all(&[0, 0, 0]), vec![]);
    }

    #[test]
    fn well_formed_frames_the_contract_refuses() {
        assert_eq!(
            error_of(&raw_frame(2, 0x01, &[0xE8, 0x03, 0, 0])),
            Some(Error::Version)
        );
        assert_eq!(error_of(&raw_frame(1, 0x7F, &[])), Some(Error::Type));
        assert_eq!(
            error_of(&raw_frame(1, 0x01, &[0xE8, 0x03, 0])),
            Some(Error::Length)
        );
        assert_eq!(
            error_of(&raw_frame(1, 0x03, &[0])),
            Some(Error::Field),
            "arming none"
        );
        assert_eq!(
            error_of(&raw_frame(1, 0x03, &[4])),
            Some(Error::Field),
            "no such contingency"
        );
        let mut nan = [0u8; 35];
        nan[1..5].copy_from_slice(&f32::NAN.to_le_bytes());
        assert_eq!(error_of(&raw_frame(1, 0x02, &nan)), Some(Error::Field));
        assert_eq!(error_of(&raw_frame(1, 0x02, &[0; 35])), None);
        let mut report = [0u8; 29];
        report[12] = 8;
        assert_eq!(
            error_of(&raw_frame(1, 0x83, &report)),
            Some(Error::Field),
            "no such flag"
        );
        let mut identity = [0u8; 32];
        identity[0] = b'a';
        identity[2] = b'b';
        assert_eq!(
            error_of(&raw_frame(1, 0x84, &identity)),
            Some(Error::Field),
            "something after the padding"
        );
        identity[1] = b'\n';
        assert_eq!(
            error_of(&raw_frame(1, 0x84, &identity)),
            Some(Error::Field),
            "not printable"
        );
        identity[1] = b'c';
        assert_eq!(error_of(&raw_frame(1, 0x84, &identity)), None);
        assert_eq!(name_str(&name("quadcopter")), "quadcopter");
    }
}
