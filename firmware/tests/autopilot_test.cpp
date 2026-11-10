// The loop against the simulated vehicle: setpoints followed and refused, the heartbeat lost and regained,
// each contingency, expiry, and the link's own rules.
#include <algorithm>
#include <optional>
#include <vector>

#include "autopilot.hpp"
#include "pid.hpp"
#include "plant.hpp"
#include "test.hpp"
#include "vec.hpp"

using namespace c2;
using namespace c2::wire;

namespace {

// Decodes everything the vehicle sends.
struct Capture final : Link {
  Reader reader;
  std::vector<Frame> frames;
  void write(std::span<const std::uint8_t> bytes) override {
    for (const auto b : bytes) {
      if (auto d = reader.push(b)) {
        CHECK(!d->error);
        frames.push_back(d->frame);
      }
    }
  }
};

std::uint32_t fake_micros() {
  static std::uint32_t t = 0;
  return t += 50;
}

// The autopilot, the simulated airframe and a stand-in node, stepped in simulated time.
struct Bench {
  Capture link;
  Proportional controller{Envelope{}};  // The loop is the same whatever the controller.
  Autopilot autopilot;
  Plant plant;
  std::uint32_t now = 0;
  std::uint16_t session = 0x1234;
  std::uint32_t seq = 0;
  bool heartbeat = true;
  std::optional<Setpoint> repeat;  // Sent every 200 ms, as a planner would.
  float top_speed = 0.0f;

  explicit Bench(Vec3 start = {0.0f, 0.0f, 30.0f})
      : autopilot(Envelope{}, controller, {name("test"), name("pc")}, 0x00AB, link, fake_micros),
        plant(start, 80) {}

  void send(const Message& m) { send_frame({session, ++seq, m}); }
  void send_frame(const Frame& f) {
    std::array<std::uint8_t, kMaxFrame> buf{};
    const std::size_t n = encode(f, buf);
    for (std::size_t i = 0; i < n; ++i) autopilot.receive(buf[i], now);
  }

  void run(std::uint32_t ms) {
    for (const std::uint32_t end = now + ms; now < end; now += Autopilot::kPeriodMs) {
      if (heartbeat && now % 100 == 0) send(Heartbeat{now});
      if (repeat && now % 200 == 0) send(*repeat);
      const Vec3 a = autopilot.step(now, plant.measure());
      plant.step(a, Autopilot::kPeriodMs / 1000.0f);
      top_speed = std::max(top_speed, norm(plant.velocity()));
    }
  }

  template <typename T>
  std::optional<T> last() const {
    for (auto it = link.frames.rbegin(); it != link.frames.rend(); ++it) {
      if (const auto* m = std::get_if<T>(&it->message)) return *m;
    }
    return std::nullopt;
  }
  State state() const { return last<State>().value_or(State{}); }
  Health health() const { return last<Health>().value_or(Health{}); }
};

Setpoint go_to(Vec3 p, float speed = 10.0f, std::uint16_t valid_ms = 1000) {
  return {Mode::Position, p, {}, 0.0f, speed, valid_ms};
}

float distance(Vec3 a, Vec3 b) { return norm(a - b); }

void follows_a_setpoint_within_its_speed_limit() {
  Bench b;
  b.repeat = go_to({100.0f, 0.0f, 30.0f});
  b.run(25000);
  CHECK(distance(b.plant.position(), {100.0f, 0.0f, 30.0f}) < 1.0f);
  CHECK(b.top_speed < 10.5f);
  CHECK(b.state().mode == Mode::Position);
  CHECK(b.state().last_seq == b.seq);
  CHECK(b.health().out_of_envelope == 0 && b.health().faults == 0);
}

void refuses_setpoints_outside_the_envelope() {
  Bench b;
  b.run(200);
  b.send(go_to({0.0f, 0.0f, 1000.0f}));            // Too high.
  b.send(go_to({6000.0f, 0.0f, 30.0f}));           // Too far.
  b.send(go_to({10.0f, 0.0f, 30.0f}, 50.0f));      // Too fast.
  b.send(go_to({10.0f, 0.0f, 30.0f}, 10.0f, 0));   // Already expired.
  b.run(3000);
  CHECK(b.health().out_of_envelope == 4);
  CHECK(b.state().mode == Mode::Hold);
  CHECK(distance(b.plant.position(), {0.0f, 0.0f, 30.0f}) < 1.0f);
}

void losing_the_heartbeat_flies_the_armed_contingency_home() {
  Bench b;
  b.repeat = go_to({200.0f, 0.0f, 30.0f}, 15.0f);
  b.run(25000);
  b.heartbeat = false;
  b.repeat.reset();
  b.run(400);
  CHECK(b.autopilot.contingency() == Contingency::None);  // 500 ms hasn't passed since the last one.
  b.run(200);
  CHECK(b.autopilot.contingency() == Contingency::Return);
  b.run(40000);
  CHECK(horizontal(b.plant.position()) < 2.0f);
  CHECK(std::abs(b.plant.position().u - 60.0f) < 2.0f);  // Home at the return altitude, not the mission's.
  CHECK(b.state().contingency == Contingency::Return);
  CHECK((b.health().faults & fault::kHeartbeatLost) != 0);
}

void only_resume_ends_a_contingency() {
  Bench b;
  b.run(1000);
  b.heartbeat = false;
  b.run(1000);
  CHECK(b.autopilot.contingency() == Contingency::Return);

  b.send(Resume{});  // The node is still silent: refused.
  CHECK(b.autopilot.contingency() == Contingency::Return);

  b.heartbeat = true;
  b.run(2000);  // The heartbeat back is not enough.
  CHECK(b.autopilot.contingency() == Contingency::Return);
  CHECK((b.health().faults & fault::kHeartbeatLost) == 0);

  b.send(go_to({50.0f, 0.0f, 30.0f}));  // Nor is a setpoint, which waits.
  b.run(100);
  CHECK(b.autopilot.contingency() == Contingency::Return && b.autopilot.mode() == Mode::Hold);

  b.send(Resume{});
  CHECK(b.autopilot.contingency() == Contingency::None);
  CHECK(b.autopilot.mode() == Mode::Hold);
  b.repeat = go_to({50.0f, 0.0f, 30.0f});
  b.run(15000);
  CHECK(distance(b.plant.position(), {50.0f, 0.0f, 30.0f}) < 1.0f);
}

void loiter_and_land_when_armed() {
  Bench loiter;
  loiter.send(ArmContingency{Contingency::Loiter});
  loiter.repeat = go_to({50.0f, 50.0f, 40.0f});
  loiter.run(20000);
  loiter.heartbeat = false;
  loiter.repeat.reset();
  loiter.run(20000);
  CHECK(loiter.autopilot.contingency() == Contingency::Loiter);
  CHECK(loiter.state().armed == Contingency::Loiter);
  CHECK(distance(loiter.plant.position(), {50.0f, 50.0f, 40.0f}) < 3.0f);

  Bench land;
  land.send(ArmContingency{Contingency::Land});
  land.run(1000);
  land.heartbeat = false;
  land.run(30000);
  CHECK(land.autopilot.contingency() == Contingency::Land);
  CHECK(land.plant.position().u < 0.1f && horizontal(land.plant.position()) < 1.0f);
}

void on_the_ground_a_contingency_stays_there() {
  Bench b({0.0f, 0.0f, 0.0f});
  b.run(1000);
  b.heartbeat = false;
  b.run(10000);
  CHECK(b.autopilot.contingency() == Contingency::Land);
  CHECK(b.plant.position().u < 0.1f);
}

void silence_before_the_node_is_heard_is_not_a_loss() {
  Bench b;
  b.heartbeat = false;
  b.run(3000);
  CHECK(b.autopilot.contingency() == Contingency::None);
  CHECK((b.health().faults & fault::kHeartbeatLost) != 0);
  b.send(go_to({50.0f, 0.0f, 30.0f}));  // Nor are setpoints taken from a node that isn't heard.
  CHECK(b.autopilot.mode() == Mode::Hold);
}

void an_expired_setpoint_holds_where_it_is() {
  Bench b;
  b.run(200);
  b.send(go_to({100.0f, 0.0f, 30.0f}, 10.0f, 2000));
  b.run(1000);
  CHECK(b.autopilot.mode() == Mode::Position);
  b.run(1100);
  CHECK(b.autopilot.mode() == Mode::Hold);
  b.run(10000);  // Braking from 8 m/s overshoots the hold point, then comes back to it.
  const Vec3 held = b.plant.position();
  CHECK(held.e > 5.0f && held.e < 30.0f);  // Stopped partway, not at the setpoint.
  b.run(5000);
  CHECK(distance(b.plant.position(), held) < 1.0f);
}

void the_links_own_rules() {
  Bench b;
  b.run(200);
  b.send_frame({b.session, b.seq, Heartbeat{0}});  // A replay.
  CHECK(b.autopilot.health().out_of_sequence == 1);
  b.session = 0x5678;  // The node restarted.
  b.seq = 0;
  b.send(Heartbeat{0});
  CHECK(b.autopilot.health().out_of_sequence == 1);

  for (const std::uint8_t byte : {std::uint8_t{0x41}, std::uint8_t{0x42}, std::uint8_t{0x00}}) b.autopilot.receive(byte, b.now);
  CHECK(b.autopilot.health().bad_frame == 1);
  b.send(State{});  // The MCU's own message, from the node.
  CHECK(b.autopilot.health().bad_frame == 2);

  // State at 25 Hz, ControllerReport at 10 Hz, Health and Identity at 1 Hz, all in one increasing sequence.
  const std::size_t before = b.link.frames.size();
  b.run(2000);
  std::size_t states = 0, healths = 0, reports = 0, identities = 0;
  for (std::size_t i = before; i < b.link.frames.size(); ++i) {
    states += std::holds_alternative<State>(b.link.frames[i].message);
    healths += std::holds_alternative<Health>(b.link.frames[i].message);
    reports += std::holds_alternative<ControllerReport>(b.link.frames[i].message);
    identities += std::holds_alternative<Identity>(b.link.frames[i].message);
    CHECK(b.link.frames[i].session == 0x00AB && b.link.frames[i].seq == b.link.frames[i - 1].seq + 1);
  }
  CHECK(states == 50 && healths == 2 && reports == 20 && identities == 2);
  const auto report = b.last<ControllerReport>().value_or(ControllerReport{});
  CHECK(report.flags == report::kConverged && report.solve_us_max == 50 && report.uptime_ms + 100 >= b.now);
  CHECK(b.last<Identity>().value_or(Identity{}).vehicle == name("test"));
  CHECK(b.health().solve_us_max == 50);
}

// One upload, frame by frame, as the node sends it: two legs, one lost-link leg, a square keep-out, a site.
std::vector<Message> upload(std::uint32_t id) {
  return {
      GuardBegin{id, 1794268800u, 2000, 2, 1, 1, 4, 1, LostKind::LostLink, 5.0f},
      GuardLeg{id, LegRoute::Main, 0, {0.0f, 0.0f, 30.0f}, 15.0f, 20.0f},
      GuardLeg{id, LegRoute::Main, 1, {1200.0f, 0.0f, 120.0f}, 15.0f, 80.0f},
      GuardLeg{id, LegRoute::Lost, 0, {1200.0f, 900.0f, 120.0f}, 15.0f, 90.0f},
      GuardFence{id, 0, FenceKind::KeepOut, fence::kFloor, 0, 4, 100.0f, 0.0f, 0, 0, 500.0f, 250.0f, 300.0f},
      GuardVertices{id, 0, 4, {{{300.0f, 100.0f}, {700.0f, 100.0f}, {700.0f, 400.0f}, {300.0f, 400.0f}, {}}}},
      GuardSite{id, 0, SiteKind::Home, {0.0f, 0.0f, 0.0f}, 12.0f, 1500.0f, 4.0f},
      GuardEnd{id},
  };
}

void the_guard_data_is_taken_whole_or_not_at_all() {
  Bench b;
  b.run(200);
  CHECK(b.autopilot.guard().held().id == 0);

  // Complete: held, and said so at once.
  for (const auto& m : upload(7)) b.send(m);
  const GuardData& held = b.autopilot.guard().held();
  CHECK(held.id == 7 && held.legs == 2 && held.lost_legs == 1 && held.fences == 1 && held.sites == 1);
  CHECK(held.leg[1].end == (Vec3{1200.0f, 0.0f, 120.0f}) && held.leg[1].min_safe == 80.0f);
  CHECK(held.lost[0].end.n == 900.0f && held.lost_kind == LostKind::LostLink);
  CHECK(held.vertex[2][0] == 700.0f && held.vertex[2][1] == 400.0f && held.fence[0].vertices == 4);
  CHECK(held.site[0].pct_per_km == 4.0f && held.reserve_pct == 5.0f);
  CHECK(b.last<GuardStatus>().value_or(GuardStatus{}) == (GuardStatus{7, 2, 1, 1, 1, 0, GuardWhy::None}));
  b.run(100);
  CHECK(b.state().last_seq == b.seq);  // Every guard frame accepted.

  // A frame lost on the way: refused, and the one held stays.
  auto missing = upload(8);
  missing.erase(missing.begin() + 5);  // The vertices.
  for (const auto& m : missing) b.send(m);
  CHECK(b.autopilot.guard().held().id == 7);
  CHECK(b.last<GuardStatus>().value_or(GuardStatus{}) == (GuardStatus{7, 2, 1, 1, 1, 8, GuardWhy::Incomplete}));

  // More than it can hold, or parts that don't fit their counts.
  auto big = upload(9);
  std::get<GuardBegin>(big[0]).legs = guard::kMaxLegs + 1;
  for (const auto& m : big) b.send(m);
  CHECK(b.last<GuardStatus>().value_or(GuardStatus{}).why == GuardWhy::TooLarge);
  auto odd = upload(10);
  std::get<GuardFence>(odd[4]).vertices = 2;  // A polygon of two points.
  for (const auto& m : odd) b.send(m);
  CHECK(b.last<GuardStatus>().value_or(GuardStatus{}).why == GuardWhy::Inconsistent);
  CHECK(b.autopilot.guard().held().id == 7);

  // A new upload started before the last one ended replaces it; frames of the old one are ignored.
  auto first = upload(11);
  for (std::size_t i = 0; i < 3; ++i) b.send(first[i]);
  for (const auto& m : upload(12)) b.send(m);
  b.send(first.back());
  CHECK(b.autopilot.guard().held().id == 12);

  // In a contingency the upload held is kept, and it is reported once a second with Health.
  b.heartbeat = false;
  b.run(1000);
  CHECK(b.autopilot.contingency() != Contingency::None && b.autopilot.guard().held().id == 12);
  const std::size_t before = b.link.frames.size();
  b.run(2000);
  std::size_t statuses = 0;
  for (std::size_t i = before; i < b.link.frames.size(); ++i) {
    statuses += std::holds_alternative<GuardStatus>(b.link.frames[i].message);
  }
  CHECK(statuses == 2 && b.last<GuardStatus>().value_or(GuardStatus{}).held == 12);

  // GuardStatus is the MCU's to send.
  const std::uint16_t bad = b.autopilot.health().bad_frame;
  b.send(GuardStatus{});
  CHECK(b.autopilot.health().bad_frame == bad + 1);
}

}  // namespace

int main() {
  follows_a_setpoint_within_its_speed_limit();
  refuses_setpoints_outside_the_envelope();
  losing_the_heartbeat_flies_the_armed_contingency_home();
  only_resume_ends_a_contingency();
  loiter_and_land_when_armed();
  on_the_ground_a_contingency_stays_there();
  silence_before_the_node_is_heard_is_not_a_loss();
  an_expired_setpoint_holds_where_it_is();
  the_links_own_rules();
  the_guard_data_is_taken_whole_or_not_at_all();
  return c2::test::finish("autopilot");
}
