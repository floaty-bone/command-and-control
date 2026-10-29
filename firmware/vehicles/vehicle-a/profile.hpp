// vehicle-a: BRAVO-2's airframe, a small multirotor. Everything that makes this vehicle different from the others
// is here; the rest of the firmware is shared.
#pragma once

#include "types.hpp"

namespace c2::profile {

inline constexpr char kName[] = "vehicle-a";

inline constexpr Envelope kEnvelope{
    .max_speed = 20.0f,    // m/s
    .max_accel = 4.0f,     // m/s²
    .min_alt = 0.0f,       // m above home
    .max_alt = 400.0f,     // m above home
    .max_range = 5000.0f,  // m from home, horizontally
    .return_alt = 60.0f,   // m: Return flies home no lower than this.
    .land_speed = 1.5f,    // m/s
    .heartbeat_timeout_ms = 500,
    .battery_low_pct = 20,
};

inline constexpr Model kModel{
    .max_accel = 6.0f,
    .drag = 0.05f,
    .hover_drain = 0.05f,
    .effort_drain = 0.01f,
    .position_noise = 0.05f,
    .velocity_noise = 0.02f,
};

}  // namespace c2::profile
