#include "plant.hpp"

#include <algorithm>
#include <cmath>
#include <numbers>

#include "vec.hpp"

namespace c2 {
namespace {

constexpr float kMaxAccel = 6.0f;          // m/s²: what the motors can give, above any envelope.
constexpr float kDrag = 0.05f;             // 1/s
constexpr float kHoverDrain = 0.05f;       // %/s: about half an hour aloft.
constexpr float kEffortDrain = 0.01f;      // %/s per m/s² commanded.
constexpr float kPositionNoise = 0.05f;    // m
constexpr float kVelocityNoise = 0.02f;    // m/s

}  // namespace

Plant::Plant(Vec3 start, float battery_pct, std::uint32_t seed)
    : position_(start), battery_pct_(battery_pct), rng_(seed == 0 ? 1 : seed) {}

void Plant::step(Vec3 accel, float dt) {
  const Vec3 a = clamp_norm(accel, kMaxAccel);
  velocity_ = velocity_ + (a - velocity_ * kDrag) * dt;
  position_ = position_ + velocity_ * dt;
  const bool on_ground = position_.u <= 0.0f;
  if (on_ground) {
    position_.u = 0.0f;
    velocity_ = {0.0f, 0.0f, std::max(velocity_.u, 0.0f)};
  }
  if (horizontal(velocity_) > 1.0f) {
    const float deg = std::atan2(velocity_.e, velocity_.n) * 180.0f / std::numbers::pi_v<float>;
    heading_deg_ = deg < 0.0f ? deg + 360.0f : deg;
  }
  if (!on_ground) battery_pct_ -= (kHoverDrain + kEffortDrain * norm(a)) * dt;
  battery_pct_ = std::max(battery_pct_, 0.0f);
}

Measured Plant::measure() {
  const Vec3 p{noise(kPositionNoise), noise(kPositionNoise), noise(kPositionNoise)};
  const Vec3 v{noise(kVelocityNoise), noise(kVelocityNoise), noise(kVelocityNoise)};
  return {position_ + p, velocity_ + v, heading_deg_,
          static_cast<std::uint8_t>(std::clamp(battery_pct_, 0.0f, 100.0f))};
}

// Roughly normal: the sum of three uniforms on [-1, 1) has unit variance.
float Plant::noise(float sigma) {
  float sum = 0.0f;
  for (int i = 0; i < 3; ++i) {
    rng_ ^= rng_ << 13;
    rng_ ^= rng_ >> 17;
    rng_ ^= rng_ << 5;
    sum += static_cast<float>(rng_ >> 8) / static_cast<float>(1u << 23) - 1.0f;
  }
  return sum * sigma;
}

}  // namespace c2
