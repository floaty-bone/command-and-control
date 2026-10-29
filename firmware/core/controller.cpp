#include "controller.hpp"

#include <algorithm>
#include <cmath>

#include "vec.hpp"

namespace c2 {
namespace {

constexpr float kPosition = 0.8f;  // 1/s: position error to velocity.
constexpr float kVelocity = 2.0f;  // 1/s: velocity error to acceleration.

bool finite(Vec3 v) { return std::isfinite(v.e) && std::isfinite(v.n) && std::isfinite(v.u); }

}  // namespace

Vec3 proportional(const Target& target, const Measured& m, const Envelope& env) {
  const Vec3 want = target.follow_velocity ? target.velocity : (target.position - m.position) * kPosition;
  const float limit = std::min(target.speed_limit, env.max_speed);
  return clamp_norm((clamp_norm(want, limit) - m.velocity) * kVelocity, env.max_accel);
}

Controller::Controller(const Envelope& envelope) : env_(envelope), mpc_(envelope) {}

Vec3 Controller::step(const Target& target, const Measured& m) {
  bool converged = false;
  const Vec3 a = mpc_.step(target, m, converged);
  unconverged_ = converged ? 0 : std::min(unconverged_ + 1, kFailingCycles);
  return finite(a) ? a : proportional(target, m, env_);
}

}  // namespace c2
