// Steers the vehicle towards a target. For now a cascaded proportional controller: position error to a
// speed-limited velocity, velocity error to an acceleration. The MPC replaces it (HARDWARE_PLAN.md step 3).
#pragma once

#include "types.hpp"

namespace c2 {

class Controller {
 public:
  // The acceleration to command, within the envelope.
  Vec3 step(const Target& target, const Measured& m, const Envelope& env) const;
};

}  // namespace c2
