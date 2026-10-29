// Steers the vehicle towards a target: the MPC (controllers/mpc), with the proportional controller (controllers/pid)
// to fall back on if the MPC ever gives nothing usable.
#pragma once

#include <cstdint>

#include "mpc.hpp"
#include "pid.hpp"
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

}  // namespace c2
