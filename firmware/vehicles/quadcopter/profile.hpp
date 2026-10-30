// quadcopter: BRAVO-2's airframe, the cheapest of the three. Its MPC flies position and velocity on each axis apart,
// with the attitude loop under it. Everything that makes this vehicle different from the others
// is here; the rest of the firmware is shared.
#pragma once

#include "mpc.hpp"
#include "types.hpp"

namespace c2::profile {

inline constexpr char kName[] = "quadcopter";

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
    .max_accel = 6.0f,  // m/s²
    .drag = 0.05f,      // 1/s
    .hover_drain = 0.05f,
    .effort_drain = 0.01f,
    .position_noise = 0.05f,
    .velocity_noise = 0.02f,
};

// The controller: the dummy MPC for now, sized as this vehicle's MPC. A longer horizon looks further ahead and
// costs more (time grows with kHorizon × kIterations, memory with kHorizon × kStates).
inline constexpr int kHorizon = 20;     // Knots, kStep_s apart: 5 s ahead.
inline constexpr float kStep_s = 0.25f;
inline constexpr int kProblems = 3;     // One per axis.
inline constexpr int kStates = 2;       // Per axis: position, velocity.
inline constexpr int kInputs = 1;       // Per axis: acceleration.
inline constexpr int kIterations = 60;  // The dummy always runs them all: the worst case, every cycle.

// The real MPC's weights (controllers/mpc), for when this vehicle flies it instead of the dummy.
inline constexpr MpcTuning kMpc{.step_s = kStep_s, .max_iterations = kIterations};

}  // namespace c2::profile
