// Steers the vehicle towards a target: the MPC (mpc.hpp), with a cascaded proportional controller (position error
// to a speed-limited velocity, velocity error to an acceleration) to fall back on if the MPC ever gives nothing
// usable.
#pragma once

#include <cstdint>

#include "mpc.hpp"
#include "types.hpp"

namespace c2 {

class Controller {
 public:
  explicit Controller(const Envelope& envelope);

  // The acceleration to command, within the envelope.
  Vec3 step(const Target& target, const Measured& m);
  // Whether the MPC has failed to converge for long enough to report it (half a second of cycles).
  bool failing() const { return unconverged_ >= kFailingCycles; }

  static constexpr std::uint32_t kFailingCycles = 25;

 private:
  Envelope env_;
  Mpc mpc_;
  std::uint32_t unconverged_ = 0;
};

// The fallback, and the controller before the MPC.
Vec3 proportional(const Target& target, const Measured& m, const Envelope& env);

}  // namespace c2
