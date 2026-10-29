// What the loop, the controller and the simulated vehicle share.
#pragma once

#include <cstdint>

#include "wire.hpp"

namespace c2 {

using wire::Vec3;

// What the vehicle may do. Fixed per vehicle in the firmware: nothing the node sends can widen it.
struct Envelope {
  float max_speed = 20.0f;    // m/s
  float max_accel = 4.0f;     // m/s²
  float min_alt = 0.0f;       // m above home
  float max_alt = 400.0f;     // m above home
  float max_range = 5000.0f;  // m from home, horizontally
  float return_alt = 60.0f;   // Return flies home no lower than this.
  float land_speed = 1.5f;    // m/s
  std::uint32_t heartbeat_timeout_ms = 500;
  std::uint8_t battery_low_pct = 20;
};

// The vehicle as its sensors report it.
struct Measured {
  Vec3 position;
  Vec3 velocity;
  float heading_deg;
  std::uint8_t battery_pct;
};

// What the controller steers towards: a position, or a velocity when follow_velocity is set.
struct Target {
  Vec3 position;
  Vec3 velocity;
  bool follow_velocity;
  float speed_limit;
};

}  // namespace c2
