//! The link between the node and the MCU: sixteen fixed messages, framed with COBS and a CRC-32.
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
    /// The MCU's own, never armed (step 7.2): with a route held, flying the rest of it alone, then its lost-link
    /// route, then landing at that route's end.
    Route = 4,
}

/// The monitors guarding the held route (ROUTE_PLANNING_PLAN step 7.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Monitor {
    Terrain = 1,
    Fence = 2,
    Fuel = 3,
    Conformance = 4,
}

/// What a trip made the MCU do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Recovery {
    /// Over: the node re-planned, an operator resumed, or (on its own) it was done.
    Ended = 0,
    Climb = 1,
    TurnAway = 2,
    Divert = 3,
    Hold = 4,
}

/// A monitor tripped: at once, then each second while its recovery lasts, and once more when it ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuardTrip {
    /// Its number this flight, from 1.
    pub trip: u16,
    pub monitor: Monitor,
    pub recovery: Recovery,
    /// The leg (terrain, conformance) or fence it tripped on; for a divert, the site.
    pub index: u8,
    /// The upload it was guarding.
    pub upload: u32,
    /// Where it tripped.
    pub position: Vec3,
    /// Metres below the floor, metres from the fence's edge (negative across it), percent short of the reserve, or
    /// metres off the route.
    pub by: f32,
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

/// The route and its guard data (ROUTE_PLANNING_PLAN step 7.1): one upload is a `GuardBegin`, its legs, fences,
/// the fences' vertices and its landing sites, then a `GuardEnd`. The MCU takes it whole or not at all.
pub mod guard {
    /// The most one upload holds; the node fits its upload to them.
    pub const MAX_LEGS: usize = 48;
    pub const MAX_LOST_LEGS: usize = 24;
    pub const MAX_FENCES: usize = 16;
    pub const MAX_VERTICES: usize = 128;
    pub const MAX_SITES: usize = 3;
    pub const VERTICES_PER_FRAME: usize = 5;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum LegRoute {
    Main = 0,
    Lost = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum FenceKind {
    KeepIn = 1,
    KeepOut = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum SiteKind {
    Home = 0,
    Airfield = 1,
    Marked = 2,
}

/// Which stored route the lost-link legs are: none, Lost link (to the best divert), or Back (home, when that is best).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum LostKind {
    None = 0,
    LostLink = 1,
    Back = 2,
}

pub mod fence {
    /// `floor` holds; else it reaches the ground.
    pub const FLOOR: u8 = 1 << 0;
    /// `ceiling` holds; else it is unlimited.
    pub const CEILING: u8 = 1 << 1;
    /// In force from `start` to `end`; else always.
    pub const WINDOW: u8 = 1 << 2;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuardBegin {
    /// The upload's, new for every change; never 0.
    pub id: u32,
    /// The node's wall clock (Unix seconds) at `node_ms`, for the fences' windows.
    pub unix_s: u32,
    /// The node's monotonic clock, as in its heartbeat.
    pub node_ms: u32,
    /// The route's points, its start first.
    pub legs: u8,
    /// The lost-link route's points, from the route's end.
    pub lost_legs: u8,
    pub fences: u8,
    /// Over every fence.
    pub vertices: u8,
    pub sites: u8,
    pub lost_kind: LostKind,
    /// The fuel to keep at a landing site, percent of full.
    pub reserve_pct: f32,
}

/// A point of the route: where it goes, how high, how fast, and the lowest it may be on the way there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuardLeg {
    pub id: u32,
    pub route: LegRoute,
    pub index: u8,
    /// Metres from home; up is the altitude to fly.
    pub end: Vec3,
    /// m/s.
    pub airspeed: f32,
    /// The minimum safe altitude on the way there, metres above home.
    pub min_safe: f32,
}

/// A volume to stay inside (keep-in) or out of (keep-out): a polygon of the vertices `first..first + vertices`, or a
/// circle when it has none; the centre and radius bound either.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuardFence {
    pub id: u32,
    pub index: u8,
    pub kind: FenceKind,
    /// `fence::` bits.
    pub flags: u8,
    pub first: u8,
    pub vertices: u8,
    /// Metres above home.
    pub floor: f32,
    pub ceiling: f32,
    /// Unix seconds.
    pub start: u32,
    pub end: u32,
    pub center_e: f32,
    pub center_n: f32,
    pub radius: f32,
}

/// Up to five of the fences' vertices (east, north) from `first`; the rest zero.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuardVertices {
    pub id: u32,
    pub first: u8,
    /// 1 to 5.
    pub count: u8,
    pub points: [[f32; 2]; guard::VERTICES_PER_FRAME],
}

/// A landing site, best first. From where the vehicle was at the upload it needs `fuel_pct` to get there at its mass
/// then, through the wind; elsewhere `fuel_pct + pct_per_km * (its distance in km - distance_m / 1000)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuardSite {
    pub id: u32,
    pub index: u8,
    pub kind: SiteKind,
    /// Metres from home, on its ground.
    pub position: Vec3,
    pub fuel_pct: f32,
    pub distance_m: f32,
    pub pct_per_km: f32,
}

/// Why an upload was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum GuardWhy {
    None = 0,
    /// A leg, fence, vertex or site missing at its end.
    Incomplete = 1,
    /// More than `guard::` allows.
    TooLarge = 2,
    /// An index past its count, or a fence's vertices outside them or fewer than three.
    Inconsistent = 3,
}

/// The guard data the MCU holds, at 1 Hz with Health and as soon as an upload ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuardStatus {
    /// The upload guarded, 0 for none.
    pub held: u32,
    pub legs: u8,
    pub lost_legs: u8,
    pub fences: u8,
    pub sites: u8,
    /// The last upload refused, 0 for none.
    pub refused: u32,
    pub why: GuardWhy,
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
    /// Node to MCU: the route and its guard data.
    GuardBegin(GuardBegin),
    GuardLeg(GuardLeg),
    GuardFence(GuardFence),
    GuardVertices(GuardVertices),
    GuardSite(GuardSite),
    GuardEnd {
        id: u32,
    },
    /// MCU to node.
    GuardStatus(GuardStatus),
    GuardTrip(GuardTrip),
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
        Message::GuardBegin(m) => {
            for x in [m.id, m.unix_s, m.node_ms] {
                b.extend_from_slice(&x.to_le_bytes());
            }
            b.extend_from_slice(&[m.legs, m.lost_legs, m.fences, m.vertices, m.sites, m.lost_kind as u8]);
            b.extend_from_slice(&m.reserve_pct.to_le_bytes());
            0x05
        }
        Message::GuardLeg(m) => {
            b.extend_from_slice(&m.id.to_le_bytes());
            b.extend_from_slice(&[m.route as u8, m.index]);
            vec3(&mut b, &m.end);
            b.extend_from_slice(&m.airspeed.to_le_bytes());
            b.extend_from_slice(&m.min_safe.to_le_bytes());
            0x06
        }
        Message::GuardFence(m) => {
            b.extend_from_slice(&m.id.to_le_bytes());
            b.extend_from_slice(&[m.index, m.kind as u8, m.flags, m.first, m.vertices]);
            b.extend_from_slice(&m.floor.to_le_bytes());
            b.extend_from_slice(&m.ceiling.to_le_bytes());
            b.extend_from_slice(&m.start.to_le_bytes());
            b.extend_from_slice(&m.end.to_le_bytes());
            for x in [m.center_e, m.center_n, m.radius] {
                b.extend_from_slice(&x.to_le_bytes());
            }
            0x07
        }
        Message::GuardVertices(m) => {
            b.extend_from_slice(&m.id.to_le_bytes());
            b.extend_from_slice(&[m.first, m.count]);
            for x in m.points.iter().flatten() {
                b.extend_from_slice(&x.to_le_bytes());
            }
            0x08
        }
        Message::GuardSite(m) => {
            b.extend_from_slice(&m.id.to_le_bytes());
            b.extend_from_slice(&[m.index, m.kind as u8]);
            vec3(&mut b, &m.position);
            for x in [m.fuel_pct, m.distance_m, m.pct_per_km] {
                b.extend_from_slice(&x.to_le_bytes());
            }
            0x09
        }
        Message::GuardEnd { id } => {
            b.extend_from_slice(&id.to_le_bytes());
            0x0A
        }
        Message::GuardStatus(m) => {
            b.extend_from_slice(&m.held.to_le_bytes());
            b.extend_from_slice(&[m.legs, m.lost_legs, m.fences, m.sites]);
            b.extend_from_slice(&m.refused.to_le_bytes());
            b.push(m.why as u8);
            0x85
        }
        Message::GuardTrip(m) => {
            b.extend_from_slice(&m.trip.to_le_bytes());
            b.extend_from_slice(&[m.monitor as u8, m.recovery as u8, m.index]);
            b.extend_from_slice(&m.upload.to_le_bytes());
            vec3(&mut b, &m.position);
            b.extend_from_slice(&m.by.to_le_bytes());
            0x86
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
        0x05 => 22,
        0x06 => 26,
        0x07 => 37,
        0x08 => 46,
        0x09 => 30,
        0x0A => 4,
        0x85 => 13,
        0x86 => 25,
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
    /// A one-byte enum whose values run from `lo`: the value at the byte's place in `values`, which must have one.
    fn one_of<T: Copy>(&mut self, lo: u8, values: &[T]) -> T {
        let v = self.u8();
        match v.checked_sub(lo).and_then(|i| values.get(i as usize)) {
            Some(&t) => t,
            None => {
                self.bad = true;
                values[0]
            }
        }
    }
    fn contingency(&mut self) -> Contingency {
        match self.u8() {
            0 => Contingency::None,
            1 => Contingency::Loiter,
            2 => Contingency::Return,
            3 => Contingency::Land,
            4 => Contingency::Route,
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
            // Never none, and never the route: that one is the MCU's own.
            p.bad |= c == Contingency::None || c == Contingency::Route;
            Message::ArmContingency(c)
        }
        0x04 => Message::Resume,
        0x81 => Message::State(State {
            mode: p.mode(),
            contingency: p.contingency(),
            armed: {
                let a = p.contingency();
                p.bad |= a == Contingency::Route;
                a
            },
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
        0x84 => Message::Identity(Identity {
            vehicle: p.name(),
            board: p.name(),
        }),
        0x05 => {
            let m = GuardBegin {
                id: p.u32(),
                unix_s: p.u32(),
                node_ms: p.u32(),
                legs: p.u8(),
                lost_legs: p.u8(),
                fences: p.u8(),
                vertices: p.u8(),
                sites: p.u8(),
                lost_kind: p.one_of(0, &[LostKind::None, LostKind::LostLink, LostKind::Back]),
                reserve_pct: p.f32(),
            };
            p.bad |= m.id == 0;
            Message::GuardBegin(m)
        }
        0x06 => Message::GuardLeg(GuardLeg {
            id: p.u32(),
            route: p.one_of(0, &[LegRoute::Main, LegRoute::Lost]),
            index: p.u8(),
            end: p.vec3(),
            airspeed: p.f32(),
            min_safe: p.f32(),
        }),
        0x07 => {
            let m = GuardFence {
                id: p.u32(),
                index: p.u8(),
                kind: p.one_of(1, &[FenceKind::KeepIn, FenceKind::KeepOut]),
                flags: p.u8(),
                first: p.u8(),
                vertices: p.u8(),
                floor: p.f32(),
                ceiling: p.f32(),
                start: p.u32(),
                end: p.u32(),
                center_e: p.f32(),
                center_n: p.f32(),
                radius: p.f32(),
            };
            p.bad |= m.flags & !(fence::FLOOR | fence::CEILING | fence::WINDOW) != 0;
            Message::GuardFence(m)
        }
        0x08 => {
            let id = p.u32();
            let first = p.u8();
            let count = p.u8();
            let mut points = [[0.0; 2]; guard::VERTICES_PER_FRAME];
            for pt in &mut points {
                *pt = [p.f32(), p.f32()];
            }
            p.bad |= count == 0 || count as usize > guard::VERTICES_PER_FRAME;
            Message::GuardVertices(GuardVertices {
                id,
                first,
                count,
                points,
            })
        }
        0x09 => Message::GuardSite(GuardSite {
            id: p.u32(),
            index: p.u8(),
            kind: p.one_of(0, &[SiteKind::Home, SiteKind::Airfield, SiteKind::Marked]),
            position: p.vec3(),
            fuel_pct: p.f32(),
            distance_m: p.f32(),
            pct_per_km: p.f32(),
        }),
        0x0A => Message::GuardEnd { id: p.u32() },
        0x86 => Message::GuardTrip(GuardTrip {
            trip: p.u16(),
            monitor: p.one_of(1, &[Monitor::Terrain, Monitor::Fence, Monitor::Fuel, Monitor::Conformance]),
            recovery: p.one_of(
                0,
                &[Recovery::Ended, Recovery::Climb, Recovery::TurnAway, Recovery::Divert, Recovery::Hold],
            ),
            index: p.u8(),
            upload: p.u32(),
            position: p.vec3(),
            by: p.f32(),
        }),
        _ => Message::GuardStatus(GuardStatus {
            held: p.u32(),
            legs: p.u8(),
            lost_legs: p.u8(),
            fences: p.u8(),
            sites: p.u8(),
            refused: p.u32(),
            why: p.one_of(
                0,
                &[
                    GuardWhy::None,
                    GuardWhy::Incomplete,
                    GuardWhy::TooLarge,
                    GuardWhy::Inconsistent,
                ],
            ),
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
            "guard_begin" => (
                0x1234,
                5,
                Message::GuardBegin(GuardBegin {
                    id: 7,
                    unix_s: 1_794_268_800,
                    node_ms: 2000,
                    legs: 2,
                    lost_legs: 1,
                    fences: 1,
                    vertices: 4,
                    sites: 1,
                    lost_kind: LostKind::LostLink,
                    reserve_pct: 5.0,
                }),
            ),
            "guard_leg" => (
                0x1234,
                6,
                Message::GuardLeg(GuardLeg {
                    id: 7,
                    route: LegRoute::Main,
                    index: 1,
                    end: v(1200.5, -350.25, 450.0),
                    airspeed: 32.5,
                    min_safe: 380.0,
                }),
            ),
            "guard_fence" => (
                0x1234,
                7,
                Message::GuardFence(GuardFence {
                    id: 7,
                    index: 0,
                    kind: FenceKind::KeepOut,
                    flags: fence::FLOOR | fence::CEILING | fence::WINDOW,
                    first: 0,
                    vertices: 4,
                    floor: 100.0,
                    ceiling: 900.0,
                    start: 1_794_270_600,
                    end: 1_794_277_800,
                    center_e: 500.0,
                    center_n: 250.0,
                    radius: 300.0,
                }),
            ),
            "guard_vertices" => (
                0x1234,
                8,
                Message::GuardVertices(GuardVertices {
                    id: 7,
                    first: 0,
                    count: 4,
                    points: [
                        [300.0, 100.0],
                        [700.0, 100.0],
                        [700.0, 400.0],
                        [300.0, 400.0],
                        [0.0, 0.0],
                    ],
                }),
            ),
            "guard_site" => (
                0x1234,
                9,
                Message::GuardSite(GuardSite {
                    id: 7,
                    index: 0,
                    kind: SiteKind::Airfield,
                    position: v(-2500.0, 4000.0, -120.5),
                    fuel_pct: 18.5,
                    distance_m: 4717.0,
                    pct_per_km: 3.875,
                }),
            ),
            "guard_end" => (0x1234, 10, Message::GuardEnd { id: 7 }),
            "guard_status" => (
                0x00AB,
                11,
                Message::GuardStatus(GuardStatus {
                    held: 7,
                    legs: 2,
                    lost_legs: 1,
                    fences: 1,
                    sites: 1,
                    refused: 6,
                    why: GuardWhy::Incomplete,
                }),
            ),
            "guard_trip" => (
                0x00AB,
                12,
                Message::GuardTrip(GuardTrip {
                    trip: 2,
                    monitor: Monitor::Fuel,
                    recovery: Recovery::Divert,
                    index: 0,
                    upload: 7,
                    position: v(850.5, -1200.25, 140.0),
                    by: 3.5,
                }),
            ),
            "state_route" => (
                0x00AB,
                13,
                Message::State(State {
                    mode: Mode::Hold,
                    contingency: Contingency::Route,
                    armed: Contingency::Return,
                    position: v(-400.0, 1250.5, 120.0),
                    velocity: v(0.0, 12.5, 0.0),
                    heading_deg: 0.0,
                    battery_pct: 41,
                    last_seq: 9,
                    uptime_ms: 654321,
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
        assert_eq!(vectors.len(), 17);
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

        // The guard data's own fields.
        let field = Some(Error::Field);
        let mut begin = [0u8; 22];
        assert_eq!(error_of(&raw_frame(1, 0x05, &begin)), field, "upload 0");
        begin[0] = 7;
        assert_eq!(error_of(&raw_frame(1, 0x05, &begin)), None);
        begin[17] = 3;
        assert_eq!(error_of(&raw_frame(1, 0x05, &begin)), field, "no such lost-link route");
        let mut leg = [0u8; 26];
        leg[4] = 2;
        assert_eq!(error_of(&raw_frame(1, 0x06, &leg)), field, "no such route");
        let mut fence = [0u8; 37];
        assert_eq!(error_of(&raw_frame(1, 0x07, &fence)), field, "kind 0");
        fence[5] = 2;
        assert_eq!(error_of(&raw_frame(1, 0x07, &fence)), None);
        fence[6] = 8;
        assert_eq!(error_of(&raw_frame(1, 0x07, &fence)), field, "no such flag");
        let mut vertices = [0u8; 46];
        assert_eq!(error_of(&raw_frame(1, 0x08, &vertices)), field, "none in the frame");
        vertices[5] = 6;
        assert_eq!(error_of(&raw_frame(1, 0x08, &vertices)), field, "more than five");
        vertices[5] = 5;
        assert_eq!(error_of(&raw_frame(1, 0x08, &vertices)), None);
        let mut site = [0u8; 30];
        site[5] = 3;
        assert_eq!(error_of(&raw_frame(1, 0x09, &site)), field, "no such kind");
        let mut status = [0u8; 13];
        status[12] = 4;
        assert_eq!(error_of(&raw_frame(1, 0x85, &status)), field, "no such reason");
        let mut trip = [0u8; 25];
        assert_eq!(error_of(&raw_frame(1, 0x86, &trip)), field, "monitor 0");
        trip[2] = 4;
        assert_eq!(error_of(&raw_frame(1, 0x86, &trip)), None);
        trip[3] = 5;
        assert_eq!(error_of(&raw_frame(1, 0x86, &trip)), field, "no such recovery");
        let mut state = [0u8; 40];
        state[1] = 4;
        assert_eq!(error_of(&raw_frame(1, 0x81, &state)), None, "flying the route on its own");
        state[2] = 4;
        assert_eq!(error_of(&raw_frame(1, 0x81, &state)), field, "the route armed");
        assert_eq!(error_of(&raw_frame(1, 0x03, &[5])), field, "no such contingency");
        assert_eq!(name_str(&name("quadcopter")), "quadcopter");
    }
}
