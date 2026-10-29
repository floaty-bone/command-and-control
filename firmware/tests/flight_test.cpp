// One vehicle's firmware flying its simulated airframe: built once per vehicle (flight_test_<vehicle>), with that
// vehicle's envelope, model and controller. Out to a point and there, holding once the orders stop, and home or
// down on its own when the node goes quiet, never outside the envelope and never reporting a fault it shouldn't.
#include <algorithm>
#include <chrono>
#include <cstdio>
#include <optional>

#include "autopilot.hpp"
#include "plant.hpp"
#include "test.hpp"
#include "vec.hpp"
#include "vehicle.hpp"

using namespace c2;
using namespace c2::wire;

namespace {

struct Discard final : Link {
  void write(std::span<const std::uint8_t>) override {}
};

std::uint32_t pc_micros() {
  using Clock = std::chrono::steady_clock;
  static const Clock::time_point start = Clock::now();
  return static_cast<std::uint32_t>(
      std::chrono::duration_cast<std::chrono::microseconds>(Clock::now() - start).count());
}

// The vehicle's autopilot, its simulated airframe and a stand-in node, stepped in simulated time.
struct Flight {
  const Envelope& env = vehicle::envelope();
  Discard link;
  Autopilot autopilot{env, vehicle::controller(), {name(vehicle::name()), name("pc")}, 0x00AB, link, pc_micros};
  Plant plant;
  std::uint32_t now = 0;
  std::uint32_t seq = 0;
  bool heartbeat = true;
  std::optional<Setpoint> repeat;
  float top_speed = 0.0f;
  bool left_envelope = false;
  std::uint32_t solve_us_max = 0;

  explicit Flight(Vec3 start) : plant(start, 80.0f, 5, vehicle::model()) {}

  void send(const Message& m) {
    std::array<std::uint8_t, kMaxFrame> buf{};
    const std::size_t n = encode({0x1234, ++seq, m}, buf);
    for (std::size_t i = 0; i < n; ++i) autopilot.receive(buf[i], now);
  }

  void run(float seconds) {
    for (const std::uint32_t end = now + static_cast<std::uint32_t>(seconds * 1000.0f); now < end;
         now += Autopilot::kPeriodMs) {
      if (heartbeat && now % 100 == 0) send(Heartbeat{now});
      if (repeat && now % 200 == 0) send(*repeat);
      const Vec3 a = autopilot.step(now, plant.measure());
      plant.step(a, Autopilot::kPeriodMs / 1000.0f);
      top_speed = std::max(top_speed, norm(plant.velocity()));
      const Vec3 p = plant.position();
      left_envelope = left_envelope || p.u > env.max_alt + 1.0f || horizontal(p) > env.max_range;
      solve_us_max = std::max<std::uint32_t>(solve_us_max, autopilot.reported_solve_us());
    }
  }

  float off(Vec3 p) const { return norm(plant.position() - p); }
  bool failing() const { return (autopilot.health().faults & fault::kSolverFailed) != 0; }
};

}  // namespace

int main() {
  const Envelope& env = vehicle::envelope();
  const float alt = std::min(30.0f, env.max_alt / 2.0f);
  const float speed = env.max_speed * 0.75f;
  const Vec3 point{200.0f, 100.0f, alt + 20.0f};
  const float leg_s = norm(point - Vec3{0.0f, 0.0f, alt}) / speed + 2.0f * speed / env.max_accel + 15.0f;

  // Out to a point at three quarters of its top speed, then holding there once the orders stop.
  Flight out({0.0f, 0.0f, alt});
  out.repeat = Setpoint{Mode::Position, point, {}, 0.0f, speed, 1000};
  out.run(leg_s);
  std::printf("%s: out to a point at %.1f m/s: %.2f m off after %.0f s, top %.2f m/s\n", vehicle::name(), speed,
              out.off(point), leg_s, out.top_speed);
  CHECK(out.off(point) < 1.5f);
  CHECK(out.top_speed < speed * 1.05f);
  out.repeat.reset();
  out.run(15.0f);
  CHECK(out.autopilot.mode() == Mode::Hold);
  CHECK(out.off(point) < 1.5f);
  CHECK(!out.failing() && !out.autopilot.fell_back());

  // The node goes quiet: home at the return altitude, on its own.
  out.heartbeat = false;
  out.run(norm(point) / env.max_speed + 2.0f * env.max_speed / env.max_accel + 30.0f);
  const Vec3 home{0.0f, 0.0f, std::max(point.u, env.return_alt)};
  std::printf("%s: return on link loss: %.2f m from home at %.0f m\n", vehicle::name(), out.off(home), home.u);
  CHECK(out.autopilot.contingency() == Contingency::Return);
  CHECK(out.off(home) < 2.0f);
  CHECK(!out.left_envelope && !out.failing());

  // Armed to land instead: down where it was.
  Flight land({50.0f, 0.0f, alt});
  land.send(ArmContingency{Contingency::Land});
  land.run(1.0f);
  land.heartbeat = false;
  land.run(alt / env.land_speed + 20.0f);
  CHECK(land.autopilot.contingency() == Contingency::Land);
  CHECK(land.plant.position().u < 0.1f && land.off({50.0f, 0.0f, 0.0f}) < 1.5f);

  const ControllerStats s = out.autopilot.controller_stats();
  std::printf("%s: controller %u iterations a step, slowest step on this PC %u us\n", vehicle::name(),
              static_cast<unsigned>(s.iterations), static_cast<unsigned>(out.solve_us_max));
  return c2::test::finish("flight");
}
