// The simplest controller: position error to a speed-limited velocity, velocity error to an acceleration. The
// controller before the MPC, the one the autopilot falls back on if a controller ever gives nothing usable, and the
// output the dummy MPC commands.
#pragma once

#include "controller.hpp"
#include "types.hpp"

namespace c2 {

// The acceleration to command, within the envelope.
Vec3 proportional(const Target& target, const Measured& m, const Envelope& env);

// The same, in the controller slot.
class Proportional final : public Controller {
 public:
  explicit Proportional(const Envelope& envelope) : env_(envelope) {}
  Vec3 step(const Target& target, const Measured& m) override { return proportional(target, m, env_); }
  ControllerStats stats() const override { return {}; }

 private:
  Envelope env_;
};

}  // namespace c2
