#include "autopilot.hpp"

#include <algorithm>
#include <array>
#include <cmath>
#include <variant>

#include "pid.hpp"
#include "vec.hpp"

namespace c2 {
namespace {

using wire::Contingency;
using wire::Mode;
using wire::Monitor;
using wire::Recovery;

// Below this the vehicle is on the ground, and a contingency keeps it there rather than taking off.
constexpr float kGroundAlt = 1.0f;

void bump(std::uint16_t& counter) {
  if (counter != 0xFFFF) ++counter;
}

// Whether now has reached deadline, across the clock wrapping.
bool reached(std::uint32_t now, std::uint32_t deadline) {
  return static_cast<std::int32_t>(now - deadline) >= 0;
}

bool finite(Vec3 v) { return std::isfinite(v.e) && std::isfinite(v.n) && std::isfinite(v.u); }

bool inside(const Envelope& env, Vec3 p) {
  return p.u >= env.min_alt - 1.0f && p.u <= env.max_alt && horizontal(p) <= env.max_range;
}

// A point brought inside the envelope: its height into the band, its range from home cut back.
Vec3 into(const Envelope& env, Vec3 p) {
  p.u = std::clamp(p.u, env.min_alt, env.max_alt);
  const float r = horizontal(p);
  if (r > env.max_range) p.e *= env.max_range / r, p.n *= env.max_range / r;
  return p;
}

float apart(Vec3 a, Vec3 b) { return horizontal(a - b); }

// What each monitor's trip does.
Recovery recovery_for(Monitor m) {
  switch (m) {
    case Monitor::Terrain: return Recovery::Climb;
    case Monitor::Fence: return Recovery::TurnAway;
    case Monitor::Fuel: return Recovery::Divert;
    case Monitor::Conformance: return Recovery::Hold;
  }
  return Recovery::Hold;
}

}  // namespace

bool within(const Envelope& env, const wire::Setpoint& sp) {
  return sp.speed_limit > 0.0f && sp.speed_limit <= env.max_speed && norm(sp.velocity) <= env.max_speed &&
         sp.position.u >= env.min_alt && sp.position.u <= env.max_alt &&
         horizontal(sp.position) <= env.max_range && sp.heading_deg >= 0.0f && sp.heading_deg < 360.0f &&
         sp.valid_for_ms > 0;
}

Autopilot::Autopilot(const Envelope& envelope, Controller& controller, const wire::Identity& identity,
                     std::uint16_t session, Link& link, Micros micros)
    : env_(envelope), link_(link), micros_(micros), controller_(controller), identity_(identity), session_(session) {
  report_.flags = wire::report::kConverged;
}

bool Autopilot::heartbeat_fresh(std::uint32_t now_ms) const {
  return node_heard_ && now_ms - last_heartbeat_ms_ <= env_.heartbeat_timeout_ms;
}

void Autopilot::receive(std::uint8_t byte, std::uint32_t now_ms) {
  const auto decoded = reader_.push(byte);
  if (!decoded) return;
  if (decoded->error) {
    bump(*decoded->error == wire::Error::Version ? health_.bad_version : health_.bad_frame);
    return;
  }
  const wire::Frame& f = decoded->frame;
  // A new session means the node restarted, and its count starts again.
  if (node_session_ == f.session && f.seq <= node_seq_) {
    bump(health_.out_of_sequence);
    return;
  }
  node_session_ = f.session;
  node_seq_ = f.seq;
  if (accept(f.message, now_ms)) last_accepted_ = f.seq;
}

bool Autopilot::accept(const wire::Message& message, std::uint32_t now_ms) {
  if (const auto* hb = std::get_if<wire::Heartbeat>(&message)) {
    node_heard_ = true;
    last_heartbeat_ms_ = now_ms;
    heartbeat_node_ms_ = hb->node_ms;
    return true;
  }
  if (const auto* sp = std::get_if<wire::Setpoint>(&message)) {
    // In a contingency or a recovery, or with the node not heard from, setpoints wait: they aren't faults, so aren't
    // counted.
    if (contingency_ != Contingency::None || recovery_.kind != Recovery::Ended || !heartbeat_fresh(now_ms)) {
      return false;
    }
    if (!within(env_, *sp)) {
      bump(health_.out_of_envelope);
      return false;
    }
    setpoint_ = *sp;
    setpoint_expires_ms_ = now_ms + sp->valid_for_ms;
    if (sp->mode == Mode::Hold) {
      hold_at(last_.position);
    } else {
      mode_ = sp->mode;
    }
    return true;
  }
  if (const auto* arm = std::get_if<wire::ArmContingency>(&message)) {
    armed_ = arm->action;
    return true;
  }
  if (std::get_if<wire::Resume>(&message)) {
    // Resuming needs a live node: otherwise the contingency would only start again. It ends a recovery too.
    const bool doing = contingency_ != Contingency::None || recovery_.kind != Recovery::Ended;
    if (!doing || !heartbeat_fresh(now_ms)) return false;
    contingency_ = Contingency::None;
    if (recovery_.kind != Recovery::Ended) end_recovery();
    hold_at(last_.position);
    return true;
  }
  const bool guard_frame = std::holds_alternative<wire::GuardBegin>(message) ||
                           std::holds_alternative<wire::GuardLeg>(message) ||
                           std::holds_alternative<wire::GuardFence>(message) ||
                           std::holds_alternative<wire::GuardVertices>(message) ||
                           std::holds_alternative<wire::GuardSite>(message) ||
                           std::holds_alternative<wire::GuardEnd>(message);
  if (guard_frame) {
    // Taken in a contingency too: the node may still be heard, and what it uploads is what is guarded and flown.
    if (const auto status = guard_.take(message)) send(*status);
    return true;
  }
  bump(health_.bad_frame);  // State, Health and the rest: the MCU's own messages, never the node's.
  return false;
}

Vec3 Autopilot::step(std::uint32_t now_ms, const Measured& m) {
  last_ = m;
  if (!started_) {
    started_ = true;
    hold_ = m.position;
    next_state_ms_ = now_ms;
    next_report_ms_ = now_ms + kReportPeriodMs;
    next_health_ms_ = now_ms + kHealthPeriodMs;
  }

  const bool lost = !heartbeat_fresh(now_ms);
  set_fault(wire::fault::kHeartbeatLost, lost);
  if (lost && node_heard_ && contingency_ == Contingency::None) begin_contingency(m);

  if (contingency_ == Contingency::None && mode_ != Mode::Hold && reached(now_ms, setpoint_expires_ms_)) {
    hold_at(m.position);
  }
  {
    const std::uint32_t t0 = micros_();
    watch(now_ms, m);
    monitor_us_max_ = std::max(monitor_us_max_, micros_() - t0);
  }

  const bool outside = !inside(env_, m.position);
  set_fault(wire::fault::kOutsideEnvelope, outside);
  if (outside && contingency_ == Contingency::None && mode_ == Mode::Velocity) hold_at(m.position);
  set_fault(wire::fault::kBatteryLow, m.battery_pct < env_.battery_low_pct);

  const Target t = target();
  const std::uint32_t t0 = micros_();
  Vec3 accel = controller_.step(t, m);
  const std::uint32_t took = micros_() - t0;
  stats_ = controller_.stats();
  // Whatever the controller, what it commands is finite and inside the envelope.
  fell_back_ = !finite(accel);
  accel = fell_back_ ? proportional(t, m, env_) : clamp_norm(accel, env_.max_accel);
  unconverged_ = stats_.converged && !fell_back_ ? 0 : std::min(unconverged_ + 1, kFailingCycles);
  set_fault(wire::fault::kSolverFailed, unconverged_ >= kFailingCycles);
  const auto took_us = static_cast<std::uint16_t>(std::min<std::uint32_t>(took, 0xFFFF));
  health_.solve_us_max = std::max(health_.solve_us_max, took_us);

  // What the controller did, over the report's 100 ms.
  report_.solve_us_max = std::max(report_.solve_us_max, took_us);
  report_.iterations = std::max(report_.iterations, stats_.iterations);
  report_.residual = std::max(report_.residual, std::isfinite(stats_.residual) ? stats_.residual : 0.0f);
  if (!stats_.converged || fell_back_) report_.flags &= static_cast<std::uint8_t>(~wire::report::kConverged);
  if (stats_.saturated) report_.flags |= wire::report::kSaturated;
  if (fell_back_) report_.flags |= wire::report::kFellBack;
  for (std::size_t i = 0; i < report_.channels.size(); ++i) {
    report_.channels[i] = std::isfinite(stats_.channels[i]) ? stats_.channels[i] : 0.0f;
  }

  if (reached(now_ms, next_state_ms_)) {
    next_state_ms_ += kStatePeriodMs;
    send(wire::State{mode_, contingency_, armed_, m.position, m.velocity, m.heading_deg, m.battery_pct,
                     last_accepted_, now_ms});
  }
  if (reached(now_ms, next_report_ms_)) {
    next_report_ms_ += kReportPeriodMs;
    report_.uptime_ms = now_ms;
    send(report_);
    report_ = {};
    report_.flags = wire::report::kConverged;
  }
  if (reached(now_ms, next_health_ms_)) {
    next_health_ms_ += kHealthPeriodMs;
    send(identity_);
    send(health_);
    send(guard_.status());
    if (recovery_.kind != Recovery::Ended) send(trip_report());
    reported_solve_us_ = health_.solve_us_max;
    reported_monitor_us_ = monitor_us_max_;
    monitor_us_max_ = 0;
    health_.solve_us_max = 0;
    set_fault(wire::fault::kLoopOverrun, false);  // It reports a deadline missed in the last second.
  }
  return accel;
}

void Autopilot::note_overrun() {
  bump(health_.overruns);
  set_fault(wire::fault::kLoopOverrun, true);
}

void Autopilot::begin_contingency(const Measured& m) {
  const GuardData& g = guard_.held();
  if (m.position.u >= kGroundAlt && g.legs >= 2) {
    // A route held: fly the rest of it on its own, guarding it, then its lost-link route (step 7.2). A recovery
    // under way goes on, and ends when done rather than when the node re-plans.
    contingency_ = Contingency::Route;
    contingency_point_ = m.position;
    own_trips_ = 0;
    // Taken up where it is on the route itself: the lost-link route may pass nearer (home lies back the way it
    // came), but it is flown only from the route's end.
    const monitor::Where w = monitor::nearest(g, monitor::points(g, false), m.position);
    if (w.segment != 0) segment_ = w.segment;
    return;
  }
  // The phase-7 contingencies, as they were: no recovery runs under them.
  if (recovery_.kind != Recovery::Ended) end_recovery();
  fly_armed(m);
}

void Autopilot::fly_armed(const Measured& m) {
  // On the ground, every contingency means staying there.
  contingency_ = m.position.u < kGroundAlt ? Contingency::Land : armed_;
  contingency_point_ = m.position;
  if (contingency_ == Contingency::Return) contingency_point_.u = std::max(m.position.u, env_.return_alt);
}

std::uint32_t Autopilot::node_now(std::uint32_t now_ms) const {
  // The node's clock, carried on by ours since its last heartbeat.
  return heartbeat_node_ms_ + (now_ms - last_heartbeat_ms_);
}

void Autopilot::watch(std::uint32_t now_ms, const Measured& m) {
  const GuardData& g = guard_.held();
  const monitor::Limits& lim = monitor::kLimits;
  const bool own = contingency_ == Contingency::Route;
  const std::size_t count = monitor::points(g, own);
  if (g.id != guarded_) {
    // A new upload: find the vehicle on it afresh.
    guarded_ = g.id;
    const monitor::Where w = monitor::nearest(g, monitor::points(g, false), m.position);
    segment_ = w.segment != 0 ? w.segment : 1;
  }
  // The node heard the trip and planned again from where the vehicle is: the recovery is over.
  if (recovery_.kind != Recovery::Ended && contingency_ == Contingency::None && g.print != recovery_.print) {
    end_recovery();
  }
  if (m.position.u < kGroundAlt) {
    // On the ground: a divert is down, and the next take-off is a new flight. Down on its own, it stays down.
    if (contingency_ == Contingency::Route) {
      contingency_ = Contingency::Land;
      contingency_point_ = m.position;
    }
    if (recovery_.kind != Recovery::Ended) end_recovery();
    trips_ = 0;
    conformance_.reset();
    terrain_cycles_ = fence_cycles_ = 0;
    return;
  }
  // The phase-7 contingencies stay as they were.
  if (contingency_ != Contingency::None && !own) return;

  // Found within the part of the path it is on: the lost-link route only once the route's end is reached.
  const std::size_t part = segment_ < g.legs ? monitor::points(g, false) : count;
  const monitor::Where w = monitor::locate(g, part, segment_, m.position);
  if (w.segment != 0) segment_ = w.segment;
  const bool idle = recovery_.kind == Recovery::Ended;

  // Terrain floor.
  if (w.segment != 0) {
    const auto t = monitor::terrain(monitor::floor_of(g, w.segment), m.position, m.velocity, env_.max_accel);
    terrain_cycles_ = t.trip ? terrain_cycles_ + 1 : 0;
    if (idle && terrain_cycles_ >= lim.settle_cycles) {
      trip(Monitor::Terrain, static_cast<std::uint8_t>(w.segment), t.below, m, now_ms);
    }
  }
  // Fences, where it is and where it is going: on the route, no further than the leg's end, which the route turns
  // at, so a route along a fence's edge doesn't trip it.
  if (g.fences > 0 && recovery_.kind == Recovery::Ended) {
    const float speed = horizontal(m.velocity);
    float look = lim.fence_look_s * speed;
    if (w.segment != 0 && w.off <= lim.off_route_m) look = std::min(look, w.left + lim.reach_m);
    const Vec3 q = speed > 0.1f ? m.position + m.velocity * (look / speed) : m.position;
    const auto hit = monitor::fences(g, monitor::unix_now(g, node_now(now_ms)), m.position, q);
    fence_cycles_ = hit.trip ? fence_cycles_ + 1 : 0;
    if (fence_cycles_ >= lim.settle_cycles) trip(Monitor::Fence, hit.index, hit.by, m, now_ms);
  }
  // Fuel to site, once a second. It replaces any recovery but a divert.
  if (g.sites > 0 && reached(now_ms, next_fuel_ms_)) {
    next_fuel_ms_ = now_ms + lim.fuel_every_ms;
    const auto f = monitor::fuel(g, m.position, static_cast<float>(m.battery_pct));
    if (f.trip && recovery_.kind != Recovery::Divert) trip(Monitor::Fuel, f.best, -f.margin, m, now_ms);
  }
  // Conformance: not while a recovery has taken it off the route.
  if (w.segment != 0 && recovery_.kind == Recovery::Ended) {
    if (conformance_.update(w.off, now_ms)) {
      trip(Monitor::Conformance, static_cast<std::uint8_t>(w.segment), w.off, m, now_ms);
    }
  } else {
    conformance_.reset();
  }

  // A recovery under way. A divert lands at its site; on its own, the others end when done and the route goes on.
  bool done = false;
  switch (recovery_.kind) {
    case Recovery::Ended: break;
    case Recovery::Divert:
      if (!recovery_.landing && apart(m.position, recovery_.target) < lim.reach_m) {
        recovery_.landing = true;
        recovery_.target.u = g.site[recovery_.index].position.u;
      }
      break;
    case Recovery::Climb: done = own && m.position.u >= recovery_.target.u - 3.0f; break;
    case Recovery::TurnAway: done = own && apart(m.position, recovery_.target) < lim.reach_m; break;
    case Recovery::Hold: done = own && now_ms - recovery_.since_ms >= lim.own_hold_ms; break;
  }
  if (done) {
    end_recovery();
    conformance_.reset();  // Back to the route from the segment it was on, never back to an earlier one.
  }

  // On its own: on along the path, point by point; at its end, what the lost-link route says.
  if (own && recovery_.kind == Recovery::Ended && w.segment != 0 && w.left < lim.reach_m) {
    if (segment_ + 1 < count) {
      ++segment_;
    } else if (g.lost_legs > 0) {
      contingency_ = Contingency::Land;  // At the lost-link route's end: its landing site.
      contingency_point_ = m.position;
    } else {
      fly_armed(m);  // The route's end and no lost-link route: the armed contingency from there.
    }
  }
}

void Autopilot::trip(Monitor monitor, std::uint8_t index, float by, const Measured& m, std::uint32_t now_ms) {
  const GuardData& g = guard_.held();
  const monitor::Limits& lim = monitor::kLimits;
  if (trips_ != 0xFFFF) ++trips_;
  const bool own = contingency_ == Contingency::Route;
  if (own && own_trips_ != 0xFF) ++own_trips_;
  Recovery kind = recovery_for(monitor);
  // On its own and tripped again: the route can't be flown alone, so to the landing site with the most in hand.
  if (own && own_trips_ >= 2 && g.sites > 0) kind = Recovery::Divert;

  Active r{};
  r.kind = kind;
  r.monitor = monitor;
  r.index = index;
  r.trip = trips_;
  r.at = m.position;
  r.by = by;
  r.print = g.print;
  r.since_ms = now_ms;
  switch (kind) {
    case Recovery::Climb: {
      const float floor = monitor::floor_of(g, segment_);
      r.target = into(env_, {m.position.e, m.position.n, floor + lim.climb_margin_m});
      break;
    }
    case Recovery::TurnAway: {
      // Back the way it came; standing still, away from the fence's middle.
      Vec3 dir{-m.velocity.e, -m.velocity.n, 0.0f};
      if (horizontal(dir) < 0.5f && index < g.fences) {
        dir = {m.position.e - g.fence[index].center_e, m.position.n - g.fence[index].center_n, 0.0f};
      }
      const float len = horizontal(dir);
      dir = len > 0.0f ? dir * (1.0f / len) : Vec3{1.0f, 0.0f, 0.0f};
      r.target = into(env_, m.position + dir * lim.turn_away_m);
      break;
    }
    case Recovery::Divert: {
      if (monitor != Monitor::Fuel) r.index = monitor::fuel(g, m.position, static_cast<float>(m.battery_pct)).best;
      const wire::GuardSite& s = g.site[r.index];
      r.target = into(env_, {s.position.e, s.position.n, std::max(m.position.u, s.position.u + lim.climb_margin_m)});
      break;
    }
    case Recovery::Hold:
    case Recovery::Ended: r.target = m.position; break;
  }
  recovery_ = r;
  terrain_cycles_ = fence_cycles_ = 0;
  conformance_.reset();
  send(trip_report());
}

void Autopilot::end_recovery() {
  recovery_.kind = Recovery::Ended;
  send(trip_report());
  // Back with the node: hold where it is until it says otherwise, not off to an old setpoint.
  if (contingency_ == Contingency::None) hold_at(last_.position);
}

wire::GuardTrip Autopilot::trip_report() const {
  // For a divert the index is the site; otherwise the leg or fence the monitor tripped on.
  return {recovery_.trip, recovery_.monitor, recovery_.kind, recovery_.index, guard_.held().id, recovery_.at,
          recovery_.by};
}

void Autopilot::hold_at(Vec3 position) {
  mode_ = Mode::Hold;
  hold_ = position;
}

Target Autopilot::target() const {
  if (recovery_.kind != Recovery::Ended) {
    return {recovery_.target, {}, false, recovery_.landing ? env_.land_speed : env_.max_speed};
  }
  switch (contingency_) {
    case Contingency::Route: {
      // The point the segment ends at, at its height and speed, inside the envelope.
      const wire::GuardLeg& p = monitor::point(guard_.held(), segment_);
      const float speed = p.airspeed > 0.0f ? std::min(p.airspeed, env_.max_speed) : env_.max_speed;
      return {into(env_, p.end), {}, false, speed};
    }
    case Contingency::Loiter: return {contingency_point_, {}, false, env_.max_speed};
    case Contingency::Return: return {{0.0f, 0.0f, contingency_point_.u}, {}, false, env_.max_speed};
    case Contingency::Land:
      return {{contingency_point_.e, contingency_point_.n, 0.0f}, {}, false, env_.land_speed};
    case Contingency::None: break;
  }
  switch (mode_) {
    case Mode::Position: return {setpoint_.position, {}, false, setpoint_.speed_limit};
    case Mode::Velocity: return {{}, setpoint_.velocity, true, setpoint_.speed_limit};
    case Mode::Hold: break;
  }
  return {hold_, {}, false, env_.max_speed};
}

void Autopilot::set_fault(std::uint32_t bit, bool on) {
  health_.faults = on ? (health_.faults | bit) : (health_.faults & ~bit);
}

void Autopilot::send(const wire::Message& message) {
  std::array<std::uint8_t, wire::kMaxFrame> buf{};
  const std::size_t n = wire::encode({session_, ++seq_, message}, buf);
  link_.write(std::span{buf}.first(n));
}

}  // namespace c2
