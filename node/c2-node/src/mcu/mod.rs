//! The flight controller under the node (ARCHITECTURE.md §2.1): the narrow setpoint and heartbeat link to it.
//! See docs/items/node-core/HARDWARE_PLAN.md.
//!
//! One asset on a node can be flown by a flight controller. Its publisher (the planner workload) still owns the
//! entity; the node overlays what only the flight controller knows: where it is, how it's moving, its battery, and
//! an `autopilot` component. Planners send setpoints, operators arm a contingency or resume, and the node checks
//! each against the vehicle's envelope before it goes down the wire.

pub mod guard;
pub mod link;
pub mod log;
mod serial;
pub mod trips;
pub mod wire;

use tokio::sync::mpsc;

use crate::pb::{
    Autopilot, ComponentHealth, ContingencyAction, Entity, Health, HealthStatus, Location,
    Position, PowerState, PowerType, SendSetpoint, SetpointMode,
};

/// The origin of the flight controller's east-north-up frame; `alt` above the WGS-84 ellipsoid (HAE), so a position
/// it reports (home plus its offset) is HAE as the wire has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Home {
    pub lat: f64,
    pub lon: f64,
    pub alt: f64,
}

const M_PER_DEG_LAT: f64 = 111_132.92;
const M_PER_DEG_LON_EQUATOR: f64 = 111_412.84;

impl Home {
    fn m_per_deg_lon(&self) -> f64 {
        M_PER_DEG_LON_EQUATOR * self.lat.to_radians().cos()
    }

    /// A point as metres east, north and up from home. Flat-earth, which is well under a metre out over the
    /// envelope's 5 km.
    pub fn to_enu(&self, lat: f64, lon: f64, alt: f64) -> wire::Vec3 {
        wire::Vec3 {
            e: ((lon - self.lon) * self.m_per_deg_lon()) as f32,
            n: ((lat - self.lat) * M_PER_DEG_LAT) as f32,
            u: (alt - self.alt) as f32,
        }
    }

    /// Latitude, longitude and altitude of a point east, north and up from home.
    pub fn to_geo(&self, v: wire::Vec3) -> (f64, f64, f64) {
        (
            self.lat + f64::from(v.n) / M_PER_DEG_LAT,
            self.lon + f64::from(v.e) / self.m_per_deg_lon(),
            self.alt + f64::from(v.u),
        )
    }
}

/// What the vehicle may do: the same figures as the firmware's (`Envelope` in firmware/core/types.hpp), so the
/// node refuses what the flight controller would, with a reason a person can read.
#[derive(Clone, Copy, Debug)]
pub struct Envelope {
    pub max_speed: f32,
    pub min_alt: f32,
    pub max_alt: f32,
    pub max_range: f32,
}

impl Default for Envelope {
    fn default() -> Self {
        Envelope {
            max_speed: 20.0,
            min_alt: 0.0,
            max_alt: 400.0,
            max_range: 5000.0,
        }
    }
}

impl Envelope {
    pub fn check(&self, sp: &wire::Setpoint) -> Result<(), String> {
        let horizontal = (sp.position.e.powi(2) + sp.position.n.powi(2)).sqrt();
        let speed = (sp.velocity.e.powi(2) + sp.velocity.n.powi(2) + sp.velocity.u.powi(2)).sqrt();
        if !(sp.speed_limit > 0.0 && sp.speed_limit <= self.max_speed) {
            return Err(format!(
                "Outside the envelope: speed limit {:.0} m/s, the most is {:.0}",
                sp.speed_limit, self.max_speed
            ));
        }
        if speed > self.max_speed {
            return Err(format!(
                "Outside the envelope: {speed:.0} m/s, the most is {:.0}",
                self.max_speed
            ));
        }
        if sp.position.u < self.min_alt || sp.position.u > self.max_alt {
            return Err(format!(
                "Outside the envelope: {:.0} m above home, allowed {:.0} to {:.0}",
                sp.position.u, self.min_alt, self.max_alt
            ));
        }
        if horizontal > self.max_range {
            return Err(format!(
                "Outside the envelope: {:.1} km from home, the most is {:.1}",
                horizontal / 1000.0,
                self.max_range / 1000.0
            ));
        }
        if sp.valid_for_ms == 0 {
            return Err("A setpoint must stand for some time".into());
        }
        Ok(())
    }
}

/// What the node sends its flight controller, besides the heartbeat.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Setpoint(wire::Setpoint),
    Arm(wire::Contingency),
    Resume,
    /// The route and its guard data, as upload `id` (step 7.1); the link adds the clock as it sends.
    Guard {
        id: u32,
        upload: Box<guard::Upload>,
    },
}

/// What the node knows of its flight controller, held in the node's state.
pub struct Mcu {
    pub asset_id: String,
    pub home: Home,
    pub envelope: Envelope,
    commands: mpsc::UnboundedSender<Command>,
    /// Whether the link is up and the flight controller is reporting.
    pub connected: bool,
    pub state: Option<wire::State>,
    pub health: Option<wire::Health>,
    /// The vehicle whose firmware this asset must run (its folder in `firmware/vehicles`), if the node was told.
    /// Until the flight controller says which it is, and while it says another, nothing but the heartbeat is sent.
    pub expected_vehicle: Option<String>,
    /// Which firmware the flight controller says it runs, since it last connected.
    pub identity: Option<wire::Identity>,
    /// The controller's last report.
    pub report: Option<wire::ControllerReport>,
    pub log: Option<log::ControllerLog>,
    /// The guard data the flight controller says it holds, since it last connected.
    pub guard: Option<wire::GuardStatus>,
    /// What the fences and sites of the last few uploads sent are called, by upload: a trip names them.
    pub labels: std::collections::VecDeque<(u32, trips::Labels)>,
    /// This flight's trips, as the flight controller numbers them, with the alert each raised.
    pub trips: Vec<(u16, String)>,
    /// The recovery a trip set going, while it lasts.
    pub recovering: Option<wire::GuardTrip>,
}

impl Mcu {
    /// The node's side, and the receiver the link task sends from.
    pub fn new(asset_id: impl Into<String>, home: Home) -> (Mcu, mpsc::UnboundedReceiver<Command>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let mcu = Mcu {
            asset_id: asset_id.into(),
            home,
            envelope: Envelope::default(),
            commands: tx,
            connected: false,
            state: None,
            health: None,
            expected_vehicle: None,
            identity: None,
            report: None,
            log: None,
            guard: None,
            labels: std::collections::VecDeque::new(),
            trips: Vec::new(),
            recovering: None,
        };
        (mcu, rx)
    }

    /// The vehicle the flight controller's firmware is for, if it isn't the one expected.
    pub fn wrong_firmware(&self) -> Option<String> {
        let expected = self.expected_vehicle.as_deref()?;
        let actual = wire::name_str(&self.identity?.vehicle);
        (actual != expected).then_some(actual)
    }

    /// Keeps what an upload's fences and sites are called, for the trips on it.
    pub fn remember(&mut self, id: u32, up: &guard::Upload) {
        self.labels.push_back((id, trips::Labels::of(up)));
        while self.labels.len() > 4 {
            self.labels.pop_front();
        }
    }

    /// What the flight controller guards on its own, from what it says it holds: "route, fences, terrain, fuel to
    /// site", or the part of that it has; empty when it holds nothing.
    pub fn guarding(&self) -> String {
        let Some(g) = self.guard.filter(|g| g.held != 0) else { return String::new() };
        let route = g.legs >= 2;
        [(route, "route"), (g.fences > 0, "fences"), (route, "terrain"), (g.sites > 0, "fuel to site")]
            .iter()
            .filter(|(on, _)| *on)
            .map(|(_, what)| *what)
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The contingency being flown, if any.
    pub fn contingency(&self) -> wire::Contingency {
        self.state
            .map_or(wire::Contingency::None, |s| s.contingency)
    }

    pub fn send(&self, command: Command) -> Result<(), String> {
        if !self.connected {
            return Err("No contact with the flight controller".into());
        }
        if let Some(expected) = &self.expected_vehicle {
            if self.identity.is_none() {
                return Err("The flight controller hasn't said which firmware it runs yet".into());
            }
            if let Some(actual) = self.wrong_firmware() {
                return Err(format!(
                    "The flight controller runs firmware for {actual}, not {expected}"
                ));
            }
        }
        self.commands
            .send(command)
            .map_err(|_| "The flight controller link has stopped".to_string())
    }

    /// A planner's setpoint as the flight controller takes it, checked against the envelope.
    pub fn setpoint(&self, s: &SendSetpoint) -> Result<wire::Setpoint, String> {
        let mode = match s.mode() {
            SetpointMode::Hold => wire::Mode::Hold,
            SetpointMode::Position => wire::Mode::Position,
            SetpointMode::Velocity => wire::Mode::Velocity,
            SetpointMode::Unspecified => return Err("No setpoint mode".into()),
        };
        let position = match (mode, &s.position) {
            (wire::Mode::Position, Some(p)) => self.home.to_enu(p.lat_deg, p.lon_deg, p.alt_hae_m),
            (wire::Mode::Position, None) => {
                return Err("A position setpoint needs a position".into());
            }
            _ => wire::Vec3::default(),
        };
        let velocity = match mode {
            wire::Mode::Velocity => wire::Vec3 {
                e: s.velocity_east_mps as f32,
                n: s.velocity_north_mps as f32,
                u: s.velocity_up_mps as f32,
            },
            _ => wire::Vec3::default(),
        };
        let sp = wire::Setpoint {
            mode,
            position,
            velocity,
            heading_deg: s.heading_deg.rem_euclid(360.0) as f32 % 360.0,
            speed_limit: s.speed_limit_mps as f32,
            valid_for_ms: s.valid_for_ms.min(u32::from(u16::MAX)) as u16,
        };
        let finite = [
            position.e,
            position.n,
            position.u,
            velocity.e,
            velocity.n,
            velocity.u,
            sp.speed_limit,
        ]
        .iter()
        .all(|x| x.is_finite());
        if !finite {
            return Err("A setpoint must be made of numbers".into());
        }
        self.envelope.check(&sp)?;
        Ok(sp)
    }

    /// Writes what only the flight controller knows onto the asset's entity.
    pub fn overlay(&self, e: &mut Entity) {
        if let Some(s) = &self.state {
            let (lat, lon, alt) = self.home.to_geo(s.position);
            let v = s.velocity;
            e.location = Some(Location {
                position: Some(Position {
                    lat_deg: lat,
                    lon_deg: lon,
                    alt_hae_m: alt,
                }),
                heading_deg: f64::from(s.heading_deg),
                speed_mps: f64::from((v.e * v.e + v.n * v.n + v.u * v.u).sqrt()),
            });
            // How long it lasts is the publisher's, which knows the vehicle; the charge is the flight controller's.
            let runtime_s = e.power_state.as_ref().map_or(0.0, |p| p.runtime_s);
            let moving_runtime_s = e.power_state.as_ref().map_or(0.0, |p| p.moving_runtime_s);
            e.power_state = Some(PowerState {
                percent_remaining: f64::from(s.battery_pct),
                runtime_s,
                moving_runtime_s,
                // A flight controller reports a battery.
                r#type: PowerType::Battery as i32,
            });
        }
        e.autopilot = Some(Autopilot {
            connected: self.connected,
            mode: self
                .state
                .map_or(SetpointMode::Unspecified, |s| mode_to_pb(s.mode)) as i32,
            contingency: contingency_to_pb(self.contingency()) as i32,
            armed: self.state.map_or(ContingencyAction::Unspecified, |s| {
                contingency_to_pb(s.armed)
            }) as i32,
            guarding: if self.connected { self.guarding() } else { String::new() },
        });
        let (health, message) = self.component();
        let health_pb = e.health.get_or_insert_with(Health::default);
        health_pb.components.retain(|c| c.id != AUTOPILOT);
        health_pb.components.push(ComponentHealth {
            id: AUTOPILOT.into(),
            name: "Autopilot".into(),
            health: health as i32,
            message,
        });
        if health_pb.status != HealthStatus::Offline as i32 {
            let worst = health_pb
                .components
                .iter()
                .map(|c| severity(c.health()))
                .max()
                .unwrap_or(0);
            health_pb.status = [
                HealthStatus::Healthy,
                HealthStatus::Warn,
                HealthStatus::Fail,
            ][worst] as i32;
        }
    }

    /// The autopilot's own health and why.
    fn component(&self) -> (HealthStatus, String) {
        use wire::fault;
        let faults = self.health.map_or(0, |h| h.faults);
        if !self.connected {
            return (HealthStatus::Fail, "No contact".into());
        }
        if let Some(actual) = self.wrong_firmware() {
            return (HealthStatus::Fail, format!("Firmware for {actual}"));
        }
        // Which one is in the `autopilot` component; the row only has to say why it's a warning.
        if self.contingency() != wire::Contingency::None {
            return (HealthStatus::Warn, "Contingency".into());
        }
        let warn = [
            (fault::SOLVER_FAILED, "Controller not converging"),
            (fault::OUTSIDE_ENVELOPE, "Outside its envelope"),
            (fault::LOOP_OVERRUN, "Missing its loop deadline"),
        ];
        match warn.iter().find(|(bit, _)| faults & bit != 0) {
            Some((_, why)) => (HealthStatus::Warn, (*why).into()),
            None => (HealthStatus::Healthy, String::new()),
        }
    }
}

/// The autopilot's component id in `health.components`.
pub const AUTOPILOT: &str = "autopilot";

fn severity(h: HealthStatus) -> usize {
    match h {
        HealthStatus::Fail => 2,
        HealthStatus::Warn => 1,
        _ => 0,
    }
}

pub fn contingency_name(c: wire::Contingency) -> &'static str {
    match c {
        wire::Contingency::None => "none",
        wire::Contingency::Loiter => "loiter",
        wire::Contingency::Return => "return",
        wire::Contingency::Land => "land",
        wire::Contingency::Route => "route",
    }
}

fn mode_to_pb(m: wire::Mode) -> SetpointMode {
    match m {
        wire::Mode::Hold => SetpointMode::Hold,
        wire::Mode::Position => SetpointMode::Position,
        wire::Mode::Velocity => SetpointMode::Velocity,
    }
}

pub fn contingency_to_pb(c: wire::Contingency) -> ContingencyAction {
    match c {
        wire::Contingency::None => ContingencyAction::Unspecified,
        wire::Contingency::Loiter => ContingencyAction::Loiter,
        wire::Contingency::Return => ContingencyAction::Return,
        wire::Contingency::Land => ContingencyAction::Land,
        wire::Contingency::Route => ContingencyAction::Route,
    }
}

pub fn contingency_from_pb(c: ContingencyAction) -> Option<wire::Contingency> {
    match c {
        ContingencyAction::Unspecified => None,
        ContingencyAction::Loiter => Some(wire::Contingency::Loiter),
        ContingencyAction::Return => Some(wire::Contingency::Return),
        ContingencyAction::Land => Some(wire::Contingency::Land),
        // Never armed: the flight controller flies it whenever it holds a route.
        ContingencyAction::Route => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: Home = Home {
        lat: 31.0536,
        lon: -7.9018,
        alt: 5000.0,
    };

    fn connected() -> (Mcu, mpsc::UnboundedReceiver<Command>) {
        let (mut mcu, rx) = Mcu::new("a2", HOME);
        mcu.connected = true;
        (mcu, rx)
    }

    fn go_to(lat: f64, lon: f64, alt: f64, speed: f64) -> SendSetpoint {
        SendSetpoint {
            entity_id: "a2".into(),
            mode: SetpointMode::Position as i32,
            position: Some(Position {
                lat_deg: lat,
                lon_deg: lon,
                alt_hae_m: alt,
            }),
            speed_limit_mps: speed,
            valid_for_ms: 1000,
            ..Default::default()
        }
    }

    #[test]
    fn home_frame_round_trips() {
        let v = HOME.to_enu(31.0536 + 0.009, -7.9018 + 0.01, 5100.0);
        assert!((v.n - 1000.2).abs() < 0.5, "{v:?}");
        assert!((v.e - 954.5).abs() < 1.0, "{v:?}");
        assert_eq!(v.u, 100.0);
        let (lat, lon, alt) = HOME.to_geo(v);
        assert!(
            (lat - 31.0626).abs() < 1e-6
                && (lon + 7.8918).abs() < 1e-6
                && (alt - 5100.0).abs() < 1e-3
        );
    }

    #[test]
    fn setpoints_are_checked_against_the_envelope() {
        let (mcu, _rx) = connected();
        let sp = mcu.setpoint(&go_to(31.06, -7.90, 5100.0, 12.0)).unwrap();
        assert_eq!(sp.mode, wire::Mode::Position);
        assert!((sp.position.u - 100.0).abs() < 1e-3);
        let refused = |s: SendSetpoint| mcu.setpoint(&s).unwrap_err();
        assert!(refused(go_to(31.06, -7.90, 5450.0, 12.0)).contains("450 m above home"));
        assert!(refused(go_to(31.06, -7.90, 4990.0, 12.0)).contains("above home"));
        assert!(refused(go_to(31.2, -7.90, 5100.0, 12.0)).contains("km from home"));
        assert!(refused(go_to(31.06, -7.90, 5100.0, 35.0)).contains("speed limit 35"));
        assert!(refused(go_to(31.06, -7.90, 5100.0, f64::NAN)).contains("numbers"));
        let mut none = go_to(31.06, -7.90, 5100.0, 12.0);
        none.position = None;
        assert!(refused(none).contains("needs a position"));
    }

    #[test]
    fn the_firmware_line_says_what_is_guarded() {
        let (mut mcu, _rx) = connected();
        assert_eq!(mcu.guarding(), "");
        let status = |legs, fences, sites| wire::GuardStatus {
            held: 3,
            legs,
            lost_legs: 0,
            fences,
            sites,
            refused: 0,
            why: wire::GuardWhy::None,
        };
        mcu.guard = Some(status(5, 2, 3));
        assert_eq!(mcu.guarding(), "route, fences, terrain, fuel to site");
        mcu.guard = Some(status(0, 0, 3));
        assert_eq!(mcu.guarding(), "fuel to site");
        mcu.guard = Some(wire::GuardStatus { held: 0, ..status(5, 2, 3) });
        assert_eq!(mcu.guarding(), "");
        let mut e = Entity::default();
        mcu.guard = Some(status(5, 0, 1));
        mcu.overlay(&mut e);
        assert_eq!(e.autopilot.unwrap().guarding, "route, terrain, fuel to site");
    }

    #[test]
    fn nothing_is_sent_without_contact() {
        let (mcu, mut rx) = Mcu::new("a2", HOME);
        assert_eq!(
            mcu.send(Command::Resume).unwrap_err(),
            "No contact with the flight controller"
        );
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn the_overlay_brings_position_battery_and_autopilot() {
        let (mut mcu, _rx) = connected();
        mcu.state = Some(wire::State {
            mode: wire::Mode::Position,
            contingency: wire::Contingency::Return,
            armed: wire::Contingency::Return,
            position: wire::Vec3 {
                e: 0.0,
                n: 0.0,
                u: 300.0,
            },
            velocity: wire::Vec3 {
                e: 3.0,
                n: 4.0,
                u: 0.0,
            },
            heading_deg: 37.0,
            battery_pct: 61,
            last_seq: 9,
            uptime_ms: 1,
        });
        let mut e = Entity {
            entity_id: "a2".into(),
            location: Some(Location {
                position: Some(Position {
                    lat_deg: 1.0,
                    lon_deg: 2.0,
                    alt_hae_m: 3.0,
                }),
                heading_deg: 0.0,
                speed_mps: 0.0,
            }),
            health: Some(Health {
                status: HealthStatus::Healthy as i32,
                components: vec![ComponentHealth {
                    id: "battery".into(),
                    health: HealthStatus::Healthy as i32,
                    ..Default::default()
                }],
                ..Default::default()
            }),
            ..Default::default()
        };
        mcu.overlay(&mut e);
        let l = e.location.unwrap();
        let p = l.position.unwrap();
        assert!((p.lat_deg - HOME.lat).abs() < 1e-9 && (p.alt_hae_m - 5300.0).abs() < 1e-6);
        assert_eq!((l.heading_deg, l.speed_mps), (37.0, 5.0));
        assert_eq!(e.power_state.unwrap().percent_remaining, 61.0);
        let a = e.autopilot.unwrap();
        assert!(a.connected);
        assert_eq!(a.contingency(), ContingencyAction::Return);
        let h = e.health.unwrap();
        assert_eq!(h.status(), HealthStatus::Warn);
        let row = h.components.iter().find(|c| c.id == AUTOPILOT).unwrap();
        assert_eq!(row.message, "Contingency");
        assert_eq!(h.components.len(), 2);

        // Contact lost: the last position stays, the autopilot fails.
        mcu.connected = false;
        let mut again = Entity {
            entity_id: "a2".into(),
            ..Default::default()
        };
        mcu.overlay(&mut again);
        assert!(!again.autopilot.unwrap().connected);
        assert_eq!(again.health.unwrap().status(), HealthStatus::Fail);
        assert!(again.location.is_some());
    }
}
