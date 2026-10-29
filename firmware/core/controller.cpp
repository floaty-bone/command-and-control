#include "controller.hpp"

#include <algorithm>
#include <cmath>

#include "vec.hpp"

namespace c2 {
namespace {

bool finite(Vec3 v) { return std::isfinite(v.e) && std::isfinite(v.n) && std::isfinite(v.u); }

}  // namespace

Controller::Controller(const Envelope& envelope) : env_(envelope), mpc_(envelope) {}

Vec3 Controller::step(const Target& target, const Measured& m) {
  bool converged = false;
  const Vec3 a = mpc_.step(target, m, converged);
  unconverged_ = converged ? 0 : std::min(unconverged_ + 1, kFailingCycles);
  return finite(a) ? a : proportional(target, m, env_);
}

}  // namespace c2
