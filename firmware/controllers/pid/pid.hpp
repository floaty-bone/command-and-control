// The simplest controller: position error to a speed-limited velocity, velocity error to an acceleration. The
// controller before the MPC, and the one the autopilot falls back on if a controller ever gives nothing usable.
#pragma once

#include "types.hpp"

namespace c2 {

// The acceleration to command, within the envelope.
Vec3 proportional(const Target& target, const Measured& m, const Envelope& env);

}  // namespace c2
