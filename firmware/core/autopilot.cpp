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
  if (std::get_if<wire::Heartbeat>(&message)) {
    node_heard_ = true;
    last_heartbeat_ms_ = now_ms;
    return true;
  }
  if (const auto* sp = std::get_if<wire::Setpoint>(&message)) {
    // In a contingency, or with the node not heard from, setpoints wait: they aren't faults, so aren't counted.
    if (contingency_ != Contingency::None || !heartbeat_fresh(now_ms)) return false;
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
    // Resuming needs a live node: otherwise the contingency would only start again.
    if (contingency_ == Contingency::None || !heartbeat_fresh(now_ms)) return false;
    contingency_ = Contingency::None;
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
    // Taken in a contingency too: the node may still be heard, and what it uploads is only data until step 7.2.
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
    reported_solve_us_ = health_.solve_us_max;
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
  // On the ground, every contingency means staying there.
  contingency_ = m.position.u < kGroundAlt ? Contingency::Land : armed_;
  contingency_point_ = m.position;
  if (contingency_ == Contingency::Return) contingency_point_.u = std::max(m.position.u, env_.return_alt);
}

void Autopilot::hold_at(Vec3 position) {
  mode_ = Mode::Hold;
  hold_ = position;
}

Target Autopilot::target() const {
  switch (contingency_) {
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
