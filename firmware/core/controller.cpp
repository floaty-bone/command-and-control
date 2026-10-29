#include "controller.hpp"

#include <algorithm>

#include "vec.hpp"

namespace c2 {
namespace {

constexpr float kPosition = 0.8f;  // 1/s: position error to velocity.
constexpr float kVelocity = 2.0f;  // 1/s: velocity error to acceleration.

}  // namespace

Vec3 Controller::step(const Target& target, const Measured& m, const Envelope& env) const {
  const Vec3 want = target.follow_velocity ? target.velocity : (target.position - m.position) * kPosition;
  const float limit = std::min(target.speed_limit, env.max_speed);
  return clamp_norm((clamp_norm(want, limit) - m.velocity) * kVelocity, env.max_accel);
}

}  // namespace c2
