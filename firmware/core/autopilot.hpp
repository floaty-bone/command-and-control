// The firmware's loop: frames in from the node, the setpoint kept, the heartbeat watched, contingency flown, the
// held route guarded (step 7.2: the monitors, a recovery on a trip, the route flown on its own when the node is
// silent), the controller run, and State and Health sent back. Everything the board does except its drivers.
#pragma once

#include <cstdint>
#include <optional>
#include <span>

#include "controller.hpp"
#include "guard.hpp"
#include "monitor.hpp"
#include "types.hpp"
#include "wire.hpp"

namespace c2 {

// Where outgoing frames go: the UART on the board, a socket in SITL.
class Link {
 public:
  virtual void write(std::span<const std::uint8_t> bytes) = 0;

 protected:
  ~Link() = default;
};

class Autopilot {
 public:
  using Micros = std::uint32_t (*)();  // A free-running microsecond clock, for timing the controller.

  static constexpr std::uint32_t kPeriodMs = 20;  // step() runs at 50 Hz.
  static constexpr std::uint32_t kStatePeriodMs = 40;
  static constexpr std::uint32_t kHealthPeriodMs = 1000;  // Identity goes with it.
  static constexpr std::uint32_t kReportPeriodMs = 100;   // ControllerReport.

  // Reported failing after this many cycles in a row unconverged: half a second.
  static constexpr std::uint32_t kFailingCycles = 25;

  Autopilot(const Envelope& envelope, Controller& controller, const wire::Identity& identity, std::uint16_t session,
            Link& link, Micros micros);

  // One byte from the node.
  void receive(std::uint8_t byte, std::uint32_t now_ms);
  // One control cycle. Returns the acceleration to command.
  Vec3 step(std::uint32_t now_ms, const Measured& m);
  // The loop missed a deadline.
  void note_overrun();

  wire::Mode mode() const { return mode_; }
  wire::Contingency contingency() const { return contingency_; }
  wire::Contingency armed() const { return armed_; }
  bool node_heard() const { return node_heard_; }
  bool heartbeat_fresh(std::uint32_t now_ms) const;
  const wire::Health& health() const { return health_; }
  // The slowest controller step in the last complete second, as last reported.
  std::uint16_t reported_solve_us() const { return reported_solve_us_; }
  // The controller's last step, and whether the autopilot had to fall back on the proportional controller.
  const ControllerStats& controller_stats() const { return stats_; }
  bool fell_back() const { return fell_back_; }
  // The route and its guard data, as last uploaded whole (step 7.2's monitors read it).
  const Guard& guard() const { return guard_; }
  // What the last trip set going (Ended when nothing is), and the trips this flight.
  wire::Recovery recovery() const { return recovery_.kind; }
  std::uint16_t trips() const { return trips_; }
  // The segment of the held path (the route, then the lost-link route) the vehicle is on.
  std::size_t segment() const { return segment_; }
  // The monitors' slowest pass in the last complete second, in microseconds.
  std::uint32_t monitor_us_max() const { return reported_monitor_us_; }

 private:
  bool accept(const wire::Message& message, std::uint32_t now_ms);
  void begin_contingency(const Measured& m);
  void fly_armed(const Measured& m);
  void hold_at(Vec3 position);
  // Step 7.2: the monitors and the recoveries, and the route flown on its own.
  void watch(std::uint32_t now_ms, const Measured& m);
  void trip(wire::Monitor monitor, std::uint8_t index, float by, const Measured& m, std::uint32_t now_ms);
  void end_recovery();
  wire::GuardTrip trip_report() const;
  std::uint32_t node_now(std::uint32_t now_ms) const;
  Target target() const;
  void set_fault(std::uint32_t bit, bool on);
  void send(const wire::Message& message);

  const Envelope env_;
  Link& link_;
  Micros micros_;
  Controller& controller_;
  const wire::Identity identity_;
  wire::Reader reader_;

  // Our side of the link.
  std::uint16_t session_;
  std::uint32_t seq_ = 0;

  // The node's side.
  bool node_heard_ = false;  // A heartbeat since start-up. Until then, its silence isn't a loss.
  std::optional<std::uint16_t> node_session_;
  std::uint32_t node_seq_ = 0;
  std::uint32_t last_accepted_ = 0;
  std::uint32_t last_heartbeat_ms_ = 0;
  std::uint32_t heartbeat_node_ms_ = 0;  // The node's clock in its last heartbeat: the fences' windows go by it.

  // What the vehicle is doing.
  bool started_ = false;
  wire::Mode mode_ = wire::Mode::Hold;
  wire::Setpoint setpoint_{};
  std::uint32_t setpoint_expires_ms_ = 0;
  Vec3 hold_{};
  wire::Contingency contingency_ = wire::Contingency::None;
  wire::Contingency armed_ = wire::Contingency::Return;
  Vec3 contingency_point_{};
  Measured last_{};

  Guard guard_{};
  // What a trip set going.
  struct Active {
    wire::Recovery kind = wire::Recovery::Ended;
    wire::Monitor monitor = wire::Monitor::Terrain;
    std::uint8_t index = 0;  // The site, for a divert.
    std::uint16_t trip = 0;
    Vec3 at{};
    Vec3 target{};
    float by = 0.0f;
    std::uint32_t print = 0;  // The route it was guarding: another one held means the node re-planned.
    std::uint32_t since_ms = 0;
    bool landing = false;     // A divert, over its site and coming down.
  };
  Active recovery_{};
  std::uint32_t guarded_ = 0;  // The upload segment_ belongs to.
  std::size_t segment_ = 1;
  monitor::Conformance conformance_{};
  std::uint32_t terrain_cycles_ = 0;
  std::uint32_t fence_cycles_ = 0;
  std::uint32_t next_fuel_ms_ = 0;
  std::uint16_t trips_ = 0;    // This flight: back to none on the ground.
  std::uint8_t own_trips_ = 0;  // Since the route was taken on alone.
  std::uint32_t monitor_us_max_ = 0;
  std::uint32_t reported_monitor_us_ = 0;
  wire::Health health_{};
  std::uint16_t reported_solve_us_ = 0;
  ControllerStats stats_{};
  bool fell_back_ = false;
  std::uint32_t unconverged_ = 0;
  wire::ControllerReport report_{};  // Building up until the next is sent.
  std::uint32_t next_report_ms_ = 0;
  std::uint32_t next_state_ms_ = 0;
  std::uint32_t next_health_ms_ = 0;
};

// Whether a setpoint lies inside the envelope.
bool within(const Envelope& env, const wire::Setpoint& sp);

}  // namespace c2
