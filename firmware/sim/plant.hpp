// The simulated vehicle: its Model (a double integrator with drag, a battery that drains with effort) and a little
// sensor noise. Runs beside the loop in SITL and on the bench board, never in flight.
#pragma once

#include <cstdint>

#include "types.hpp"

namespace c2 {

class Plant {
 public:
  Plant(Vec3 start, float battery_pct, std::uint32_t seed = 1, const Model& model = {});

  // Advances dt seconds under the commanded acceleration.
  void step(Vec3 accel, float dt);
  // What the sensors would read now.
  Measured measure();

  Vec3 position() const { return position_; }
  Vec3 velocity() const { return velocity_; }

 private:
  float noise(float sigma);

  Model model_;
  Vec3 position_;
  Vec3 velocity_{};
  float heading_deg_ = 0.0f;
  float battery_pct_;
  std::uint32_t rng_;
};

}  // namespace c2
