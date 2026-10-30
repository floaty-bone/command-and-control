// delta-vtol: the turbofan delta wing that takes off and lands vertically, the most expensive of the three. Its MPC
// is one coupled model across hover, transition and wing-borne flight, with the turbofan's slow spool as a state.
// The envelope and model are placeholders until its airframe's numbers are known. Everything that makes this vehicle
// different from the others is here; the rest of the firmware is shared.
#pragma once

#include "mpc.hpp"
#include "types.hpp"

namespace c2::profile {

inline constexpr char kName[] = "delta-vtol";

inline constexpr Envelope kEnvelope{
    .max_speed = 25.0f,    // m/s
    .max_accel = 5.0f,     // m/s²
    .min_alt = 0.0f,       // m above home
    .max_alt = 500.0f,     // m above home
    .max_range = 8000.0f,  // m from home, horizontally
    .return_alt = 80.0f,   // m: Return flies home no lower than this.
    .land_speed = 1.5f,    // m/s
    .heartbeat_timeout_ms = 500,
    .battery_low_pct = 20,
};

inline constexpr Model kModel{
    .max_accel = 7.0f,  // m/s²
    .drag = 0.04f,      // 1/s
    .hover_drain = 0.05f,
    .effort_drain = 0.01f,
    .position_noise = 0.05f,
    .velocity_noise = 0.02f,
};

// The controller: the dummy MPC for now, sized as this vehicle's MPC. A longer horizon looks further ahead and
// costs more (time grows with kHorizon × kIterations, memory with kHorizon × kStates). At 30 knots and 50 iterations
// it would be about 7 ms on the H743, over the 5 ms budget: this is what fits.
inline constexpr int kHorizon = 20;     // Knots, kStep_s apart: 5 s ahead.
inline constexpr float kStep_s = 0.25f;
inline constexpr int kProblems = 1;     // One coupled model.
inline constexpr int kStates = 14;      // Position, velocity, attitude, body rates, the turbofan's spool.
inline constexpr int kInputs = 5;       // Thrust, two thrust vanes, two elevons.
inline constexpr int kIterations = 40;  // The dummy always runs them all: the worst case, every cycle.

// The real MPC's weights (controllers/mpc), for when this vehicle flies it instead of the dummy.
inline constexpr MpcTuning kMpc{.step_s = kStep_s, .max_iterations = kIterations};

}  // namespace c2::profile
