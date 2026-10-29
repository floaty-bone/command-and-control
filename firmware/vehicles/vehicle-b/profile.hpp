// vehicle-b: a placeholder until its airframe is decided, set up as a slower vehicle on a cheaper chip: a shorter,
// coarser horizon over the same 5 s. Everything that makes this vehicle different from the others is here; the
// rest of the firmware is shared.
#pragma once

#include "mpc.hpp"
#include "types.hpp"

namespace c2::profile {

inline constexpr char kName[] = "vehicle-b";

inline constexpr Envelope kEnvelope{
    .max_speed = 12.0f,    // m/s
    .max_accel = 3.0f,     // m/s²
    .min_alt = 0.0f,       // m above home
    .max_alt = 300.0f,     // m above home
    .max_range = 3000.0f,  // m from home, horizontally
    .return_alt = 40.0f,   // m: Return flies home no lower than this.
    .land_speed = 1.5f,    // m/s
    .heartbeat_timeout_ms = 500,
    .battery_low_pct = 20,
};

inline constexpr Model kModel{
    .max_accel = 4.5f,  // m/s²
    .drag = 0.08f,      // 1/s
    .hover_drain = 0.05f,
    .effort_drain = 0.01f,
    .position_noise = 0.05f,
    .velocity_noise = 0.02f,
};

// The controller: the dummy MPC for now, sized as this vehicle's MPC. A longer horizon looks further ahead and
// costs more (time grows with kHorizon × kIterations, memory with kHorizon × kStates).
inline constexpr int kHorizon = 10;     // Knots, kStep_s apart: 5 s ahead.
inline constexpr float kStep_s = 0.5f;
inline constexpr int kStates = 2;       // Per axis: position, velocity.
inline constexpr int kInputs = 1;       // Per axis: acceleration.
inline constexpr int kIterations = 40;  // The dummy always runs them all: the worst case, every cycle.

// The real MPC's weights (controllers/mpc), for when this vehicle flies it instead of the dummy.
inline constexpr MpcTuning kMpc{.step_s = kStep_s, .max_iterations = kIterations};

}  // namespace c2::profile
