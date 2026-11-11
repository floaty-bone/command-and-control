// The loop against the simulated vehicle: setpoints followed and refused, the heartbeat lost and regained,
// each contingency, expiry, and the link's own rules.
#include <algorithm>
#include <cmath>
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


// Step 7.2: an upload built from parts, as the node would send it.
struct Up {
  std::uint32_t id = 21;
  std::vector<GuardLeg> legs, lost;
  std::vector<GuardFence> fences;
  std::vector<std::array<float, 2>> vertices;
  std::vector<GuardSite> sites;
  float reserve = 5.0f;

  void leg(Vec3 end, float min_safe, float speed = 15.0f) {
    legs.push_back({id, LegRoute::Main, static_cast<std::uint8_t>(legs.size()), end, speed, min_safe});
  }
  void lost_leg(Vec3 end, float min_safe) {
    lost.push_back({id, LegRoute::Lost, static_cast<std::uint8_t>(lost.size()), end, 15.0f, min_safe});
  }
  // A keep-out square from (e0, n0) to (e1, n1), from the ground up, always or in a window.
  void keep_out(float e0, float n0, float e1, float n1, std::uint32_t start = 0, std::uint32_t end = 0) {
    const auto first = static_cast<std::uint8_t>(vertices.size());
    vertices.insert(vertices.end(), {{e0, n0}, {e1, n0}, {e1, n1}, {e0, n1}});
    const std::uint8_t flags = start != 0 ? fence::kWindow : 0;
    const float r = std::hypot(e1 - e0, n1 - n0) / 2.0f;
    fences.push_back({id, static_cast<std::uint8_t>(fences.size()), FenceKind::KeepOut, flags, first, 4, 0.0f, 0.0f,
                      start, end, (e0 + e1) / 2.0f, (n0 + n1) / 2.0f, r});
  }
  void site(Vec3 at, float fuel_pct, float distance_m, float pct_per_km) {
    sites.push_back({id, static_cast<std::uint8_t>(sites.size()), SiteKind::Airfield, at, fuel_pct, distance_m, pct_per_km});
  }
  std::vector<Message> frames() const {
    std::vector<Message> out;
    out.push_back(GuardBegin{id, 1794268800u, 0, static_cast<std::uint8_t>(legs.size()),
                             static_cast<std::uint8_t>(lost.size()), static_cast<std::uint8_t>(fences.size()),
                             static_cast<std::uint8_t>(vertices.size()), static_cast<std::uint8_t>(sites.size()),
                             lost.empty() ? LostKind::None : LostKind::LostLink, reserve});
    for (const auto& l : legs) out.push_back(l);
    for (const auto& l : lost) out.push_back(l);
    for (const auto& f : fences) out.push_back(f);
    for (std::size_t i = 0; i < vertices.size(); i += 5) {
      GuardVertices v{id, static_cast<std::uint8_t>(i), static_cast<std::uint8_t>(std::min<std::size_t>(5, vertices.size() - i)), {}};
      for (std::size_t k = 0; k < v.count; ++k) v.points[k] = vertices[i + k];
      out.push_back(v);
    }
    for (const auto& x : sites) out.push_back(x);
    out.push_back(GuardEnd{id});
    return out;
  }
};

// The trips the vehicle has reported, in order, and the last word on each.
std::vector<GuardTrip> trips_of(const Bench& b) {
  std::vector<GuardTrip> out;
  for (const auto& f : b.link.frames) {
    if (const auto* t = std::get_if<GuardTrip>(&f.message)) {
      if (out.empty() || out.back().trip != t->trip) out.push_back(*t);
      else out.back() = *t;
    }
  }
  return out;
}

bool inside_square(Vec3 p, float e0, float n0, float e1, float n1) {
  return p.e > e0 && p.e < e1 && p.n > n0 && p.n < n1;
}

// The bench run for ms, watching where the vehicle goes: whether it entered a square, and how far off a line.
struct Watch {
  bool entered = false;
};
Watch run_watching(Bench& b, std::uint32_t ms, float e0, float n0, float e1, float n1) {
  Watch w;
  for (std::uint32_t t = 0; t < ms; t += 100) {
    b.run(100);
    w.entered = w.entered || inside_square(b.plant.position(), e0, n0, e1, n1);
  }
  return w;
}

void with_the_node_silent_it_flies_the_route_then_the_lost_link_route() {
  Bench b({0.0f, 0.0f, 50.0f});
  Up u;
  u.leg({0.0f, 0.0f, 50.0f}, 20.0f);
  u.leg({600.0f, 0.0f, 60.0f}, 40.0f);
  u.leg({600.0f, 600.0f, 60.0f}, 40.0f);
  u.lost_leg({600.0f, 600.0f, 60.0f}, 40.0f);
  u.lost_leg({0.0f, 600.0f, 40.0f}, 20.0f);
  u.site({0.0f, 600.0f, 0.0f}, 2.0f, 600.0f, 1.0f);
  for (const auto& m : u.frames()) b.send(m);
  b.repeat = go_to({150.0f, 0.0f, 50.0f}, 15.0f);
  b.run(15000);
  b.heartbeat = false;
  b.repeat.reset();
  b.run(1000);
  CHECK(b.autopilot.contingency() == Contingency::Route);
  CHECK(b.state().contingency == Contingency::Route);
  // Along the route: to its corner, then up its second leg, never far off it.
  float off = 0.0f;
  bool corner = false;
  for (int i = 0; i < 1500 && b.autopilot.contingency() == Contingency::Route; ++i) {
    b.run(100);
    const Vec3 p = b.plant.position();
    off = std::max(off, std::min(std::fabs(p.n), std::min(std::fabs(p.e - 600.0f), std::fabs(p.n - 600.0f))));
    corner = corner || distance(p, {600.0f, 600.0f, 60.0f}) < 25.0f;
  }
  CHECK(corner);
  CHECK(off < 30.0f);
  // At the lost-link route's end, it lands there.
  CHECK(b.autopilot.contingency() == Contingency::Land);
  CHECK(horizontal(b.plant.position() - Vec3{0.0f, 600.0f, 0.0f}) < 25.0f);
  b.run(60000);
  CHECK(b.plant.position().u < 1.0f);
  CHECK(b.autopilot.trips() == 0);
}

void alone_it_takes_up_the_route_not_a_nearer_lost_link_route() {
  // East along the route to (600, 0); the lost-link route comes back west 10 m from where the node goes silent.
  Bench b({300.0f, 50.0f, 50.0f});
  Up u;
  u.leg({0.0f, 0.0f, 50.0f}, 20.0f);
  u.leg({600.0f, 0.0f, 50.0f}, 20.0f);
  u.lost_leg({600.0f, 0.0f, 50.0f}, 20.0f);
  u.lost_leg({600.0f, 60.0f, 50.0f}, 20.0f);
  u.lost_leg({0.0f, 60.0f, 50.0f}, 20.0f);
  for (const auto& m : u.frames()) b.send(m);
  b.run(1000);
  b.heartbeat = false;
  b.run(1000);
  CHECK(b.autopilot.contingency() == Contingency::Route);
  bool end = false;
  for (int i = 0; i < 1200 && b.autopilot.contingency() == Contingency::Route; ++i) {
    b.run(100);
    end = end || horizontal(b.plant.position() - Vec3{600.0f, 0.0f, 0.0f}) < 25.0f;
  }
  CHECK(end);  // The route's end first, then the way back.
  CHECK(b.autopilot.contingency() == Contingency::Land);
  CHECK(horizontal(b.plant.position() - Vec3{0.0f, 60.0f, 0.0f}) < 25.0f);
}

void with_no_lost_link_route_the_armed_contingency_follows_the_route() {
  Bench b({0.0f, 0.0f, 50.0f});
  Up u;
  u.leg({0.0f, 0.0f, 50.0f}, 20.0f);
  u.leg({300.0f, 0.0f, 50.0f}, 20.0f);
  for (const auto& m : u.frames()) b.send(m);
  b.run(1000);
  b.heartbeat = false;
  b.run(1000);
  CHECK(b.autopilot.contingency() == Contingency::Route);
  b.run(60000);
  CHECK(b.autopilot.contingency() == Contingency::Return);  // Armed at start-up, from the route's end.
  b.run(60000);
  CHECK(horizontal(b.plant.position()) < 2.0f);
}

void a_route_past_a_fence_edge_trips_nothing() {
  // East 50 m south of a keep-out's edge, north 100 m past its corner, then the lost-link route west to a site: flown
  // alone without a trip.
  Bench b({0.0f, 50.0f, 50.0f});
  Up u;
  u.leg({0.0f, 50.0f, 50.0f}, 20.0f);
  u.leg({800.0f, 50.0f, 50.0f}, 20.0f);
  u.leg({800.0f, 600.0f, 50.0f}, 20.0f);
  u.lost_leg({800.0f, 600.0f, 50.0f}, 20.0f);
  u.lost_leg({800.0f, 700.0f, 50.0f}, 20.0f);
  u.lost_leg({0.0f, 700.0f, 50.0f}, 20.0f);
  u.keep_out(300.0f, 100.0f, 700.0f, 400.0f);
  u.site({0.0f, 700.0f, 0.0f}, 1.0f, 100.0f, 1.0f);
  for (const auto& m : u.frames()) b.send(m);
  b.run(1000);
  b.heartbeat = false;
  const Watch w = run_watching(b, 240000, 300.0f, 100.0f, 700.0f, 400.0f);
  CHECK(!w.entered);
  CHECK(b.autopilot.trips() == 0);
  CHECK(trips_of(b).empty());
  CHECK(horizontal(b.plant.position() - Vec3{0.0f, 700.0f, 0.0f}) < 25.0f && b.plant.position().u < 1.0f);
}

void a_setpoint_into_a_fence_trips_and_turns_away() {
  Bench b({0.0f, 250.0f, 50.0f});
  Up u;
  u.leg({0.0f, 250.0f, 50.0f}, 20.0f);
  u.leg({0.0f, 1000.0f, 50.0f}, 20.0f);
  u.keep_out(300.0f, 100.0f, 700.0f, 400.0f);
  for (const auto& m : u.frames()) b.send(m);
  // The planner sends it east, straight at the fence.
  b.repeat = go_to({1000.0f, 250.0f, 50.0f}, 15.0f);
  const Watch w = run_watching(b, 40000, 300.0f, 100.0f, 700.0f, 400.0f);
  CHECK(!w.entered);
  const auto trips = trips_of(b);
  CHECK(trips.size() == 1);
  if (trips.size() == 1) {
    CHECK(trips[0].trip == 1 && trips[0].monitor == Monitor::Fence && trips[0].recovery == Recovery::TurnAway);
    CHECK(trips[0].index == 0 && trips[0].upload == 21 && trips[0].by > 0.0f && trips[0].by < 100.0f);
  }
  // Turned back west, holding there: the setpoints wait.
  CHECK(b.autopilot.recovery() == Recovery::TurnAway);
  CHECK(b.plant.position().e < 300.0f - 50.0f);
  // Said again each second while it lasts.
  const std::size_t before = b.link.frames.size();
  b.run(2000);
  std::size_t said = 0;
  for (std::size_t i = before; i < b.link.frames.size(); ++i) said += std::holds_alternative<GuardTrip>(b.link.frames[i].message);
  CHECK(said == 2);

  // The same route sent again (new sites, say) doesn't end it; a new route, planned from where it is, does.
  u.id = 22;
  for (auto& l : u.legs) l.id = 22;
  for (auto& f : u.fences) f.id = 22;
  for (const auto& m : u.frames()) b.send(m);
  b.run(1000);
  CHECK(b.autopilot.recovery() == Recovery::TurnAway);
  u.id = 23;
  u.legs.clear();
  u.leg({b.plant.position().e, b.plant.position().n, 50.0f}, 20.0f);
  u.leg({b.plant.position().e, 1000.0f, 50.0f}, 20.0f);
  for (auto& f : u.fences) f.id = 23;
  b.repeat.reset();
  for (const auto& m : u.frames()) b.send(m);
  b.run(1000);
  CHECK(b.autopilot.recovery() == Recovery::Ended);
  CHECK(trips_of(b).back().recovery == Recovery::Ended);
  CHECK(b.state().mode == Mode::Hold);

  // Sent at the fence again: the second trip this flight.
  b.repeat = go_to({1000.0f, 250.0f, 50.0f}, 15.0f);
  const Watch again = run_watching(b, 40000, 300.0f, 100.0f, 700.0f, 400.0f);
  CHECK(!again.entered);
  CHECK(b.autopilot.trips() == 2 && trips_of(b).back().trip == 2);
  // An operator's resume ends it too.
  b.repeat.reset();
  b.send(Resume{});
  CHECK(b.autopilot.recovery() == Recovery::Ended);
}

void a_fence_out_of_its_window_trips_nothing_until_it_is_in_force() {
  Bench b({0.0f, 250.0f, 50.0f});
  Up u;
  u.leg({0.0f, 250.0f, 50.0f}, 20.0f);
  u.leg({1000.0f, 250.0f, 50.0f}, 20.0f);
  // In force from 30 s after the upload's clock: the heartbeat's clock is the bench's.
  u.keep_out(100.0f, 100.0f, 300.0f, 400.0f, 1794268800u + 30, 1794268800u + 3600);
  for (const auto& m : u.frames()) b.send(m);
  b.repeat = go_to({1000.0f, 250.0f, 50.0f}, 20.0f);
  b.run(35000);
  CHECK(b.autopilot.trips() == 0);
  CHECK(b.plant.position().e > 400.0f);  // Through it: not in force then.
  b.repeat = go_to({-100.0f, 250.0f, 50.0f}, 15.0f);
  b.run(40000);  // In force now, and flown back at.
  CHECK(b.autopilot.trips() == 1 && b.autopilot.recovery() == Recovery::TurnAway);
  CHECK(b.plant.position().e > 300.0f);
}

void below_the_floor_it_climbs() {
  Bench b({0.0f, 0.0f, 120.0f});
  Up u;
  u.leg({0.0f, 0.0f, 120.0f}, 100.0f);
  u.leg({2000.0f, 0.0f, 120.0f}, 100.0f);
  for (const auto& m : u.frames()) b.send(m);
  // Along the route at 110 m, over the floor: nothing.
  b.repeat = go_to({400.0f, 0.0f, 110.0f}, 15.0f);
  b.run(30000);
  CHECK(b.autopilot.trips() == 0);
  // Down to 60 m: a trip as it passes under the floor, and a climb to 30 m over it, where it is.
  b.repeat = go_to({800.0f, 0.0f, 60.0f}, 15.0f);
  b.run(20000);
  const auto trips = trips_of(b);
  CHECK(trips.size() == 1 && trips[0].monitor == Monitor::Terrain && trips[0].recovery == Recovery::Climb);
  CHECK(trips.size() == 1 && trips[0].index == 1 && trips[0].by > -20.0f && trips[0].by < 20.0f);
  CHECK(std::fabs(b.plant.position().u - 130.0f) < 2.0f);
  CHECK(b.plant.position().u > 90.0f);
}

void a_climb_from_the_start_is_no_trip() {
  // The route climbs from 10 m at A to 120 m over a floor of 100: the first leg's floor is what the route flies.
  Bench b({0.0f, 0.0f, 10.0f});
  Up u;
  u.leg({0.0f, 0.0f, 10.0f}, 5.0f);
  u.leg({800.0f, 0.0f, 120.0f}, 100.0f);
  for (const auto& m : u.frames()) b.send(m);
  b.repeat = go_to({800.0f, 0.0f, 120.0f}, 10.0f);
  b.run(60000);
  CHECK(b.autopilot.trips() == 0);
}

void short_of_fuel_it_diverts_and_lands() {
  Bench b({0.0f, 0.0f, 60.0f});
  Up u;
  u.leg({0.0f, 0.0f, 60.0f}, 20.0f);
  u.leg({3000.0f, 0.0f, 60.0f}, 20.0f);
  // One site 1 km west: 60 % from home's 1 km, 10 %/km; the battery is at 80, the reserve 5.
  u.site({-1000.0f, 0.0f, 0.0f}, 60.0f, 1000.0f, 10.0f);
  for (const auto& m : u.frames()) b.send(m);
  b.repeat = go_to({3000.0f, 0.0f, 60.0f}, 15.0f);
  b.run(5000);
  CHECK(b.autopilot.trips() == 0);  // 80 - 60 - 5 to spare.
  b.run(120000);
  const auto trips = trips_of(b);
  CHECK(!trips.empty() && trips[0].monitor == Monitor::Fuel && trips[0].recovery == Recovery::Divert);
  CHECK(!trips.empty() && trips[0].index == 0 && trips[0].by > 0.0f && trips[0].by < 2.0f);
  CHECK(!trips.empty() && trips[0].position.e < 1500.0f);
  b.repeat.reset();
  b.run(240000);
  CHECK(horizontal(b.plant.position() - Vec3{-1000.0f, 0.0f, 0.0f}) < 25.0f);
  CHECK(b.plant.position().u < 1.0f);
  CHECK(trips_of(b).back().recovery == Recovery::Ended);  // Down: it is over, and the next flight starts afresh.
  CHECK(b.autopilot.trips() == 0);
}

void off_the_route_too_long_it_holds() {
  Bench b({0.0f, 0.0f, 50.0f});
  Up u;
  u.leg({0.0f, 0.0f, 50.0f}, 20.0f);
  u.leg({2000.0f, 0.0f, 50.0f}, 20.0f);
  for (const auto& m : u.frames()) b.send(m);
  // 120 m off it, for as long as it likes: under the 150 m.
  b.repeat = go_to({300.0f, 120.0f, 50.0f}, 15.0f);
  b.run(40000);
  CHECK(b.autopilot.trips() == 0);
  // 250 m off: more than 10 s beyond 150 m trips, and it holds where it is.
  b.repeat = go_to({300.0f, 250.0f, 50.0f}, 15.0f);
  b.run(30000);
  const auto trips = trips_of(b);
  CHECK(trips.size() == 1 && trips[0].monitor == Monitor::Conformance && trips[0].recovery == Recovery::Hold);
  CHECK(trips.size() == 1 && trips[0].by > 150.0f);
  const Vec3 held = b.plant.position();
  b.run(10000);
  CHECK(distance(b.plant.position(), held) < 2.0f);
}

void tripped_twice_on_its_own_it_diverts() {
  // A route straight through a keep-out (the planner and the monitor disagree), flown alone: turned away once, then
  // to the landing site.
  Bench b({0.0f, 250.0f, 50.0f});
  Up u;
  u.leg({0.0f, 250.0f, 50.0f}, 20.0f);
  u.leg({1000.0f, 250.0f, 50.0f}, 20.0f);
  u.keep_out(300.0f, 100.0f, 700.0f, 400.0f);
  u.site({-500.0f, 250.0f, 0.0f}, 2.0f, 500.0f, 1.0f);
  for (const auto& m : u.frames()) b.send(m);
  b.run(1000);
  b.heartbeat = false;
  const Watch w = run_watching(b, 200000, 300.0f, 100.0f, 700.0f, 400.0f);
  CHECK(!w.entered);
  const auto trips = trips_of(b);
  CHECK(trips.size() == 2);
  if (trips.size() == 2) {
    CHECK(trips[0].recovery == Recovery::Ended && trips[0].monitor == Monitor::Fence);  // Turned away, then done.
    CHECK(trips[1].recovery == Recovery::Ended && trips[1].monitor == Monitor::Fence);  // Diverted and landed.
  }
  CHECK(horizontal(b.plant.position() - Vec3{-500.0f, 250.0f, 0.0f}) < 25.0f && b.plant.position().u < 1.0f);
}

void the_phase_7_contingencies_stay_as_they_were() {
  // No route held: the armed contingency, and nothing guarded under it.
  Bench b({0.0f, 250.0f, 50.0f});
  Up u;
  u.keep_out(300.0f, 100.0f, 700.0f, 400.0f);  // Fences alone, no route.
  for (const auto& m : u.frames()) b.send(m);
  b.send(ArmContingency{Contingency::Loiter});
  b.run(1000);
  b.heartbeat = false;
  b.run(2000);
  CHECK(b.autopilot.contingency() == Contingency::Loiter && b.autopilot.trips() == 0);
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
  with_the_node_silent_it_flies_the_route_then_the_lost_link_route();
  alone_it_takes_up_the_route_not_a_nearer_lost_link_route();
  with_no_lost_link_route_the_armed_contingency_follows_the_route();
  a_route_past_a_fence_edge_trips_nothing();
  a_setpoint_into_a_fence_trips_and_turns_away();
  a_fence_out_of_its_window_trips_nothing_until_it_is_in_force();
  below_the_floor_it_climbs();
  a_climb_from_the_start_is_no_trip();
  short_of_fuel_it_diverts_and_lands();
  off_the_route_too_long_it_holds();
  tripped_twice_on_its_own_it_diverts();
  the_phase_7_contingencies_stay_as_they_were();
  return c2::test::finish("autopilot");
}
