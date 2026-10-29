// The slot every vehicle's controller fills (controllers/ has the shared ones; a vehicle picks one in its
// vehicle.cpp). The autopilot times each step, falls back on the proportional controller if a step gives nothing
// usable, and reports the controller failing after half a second unconverged; the controller only steers.
#pragma once

#include <array>
#include <cstdint>

#include "types.hpp"

namespace c2 {

// What the controller did in its last step, reported to the node for monitoring.
struct ControllerStats {
  std::uint16_t iterations = 0;
  float residual = 0.0f;  // How far from converged it stopped, in its own units.
  bool converged = true;
  bool saturated = false;  // The command it gave is at a limit.
  // Whatever this vehicle's controller is worth watching (vehicles/<name>/profile.hpp says which).
  std::array<float, 4> channels{};
};

class Controller {
 public:
  // The acceleration to command, towards target, within the envelope.
  virtual Vec3 step(const Target& target, const Measured& m) = 0;
  virtual ControllerStats stats() const = 0;

 protected:
  ~Controller() = default;
};

}  // namespace c2
