#include "vehicle.hpp"

#include "dummy.hpp"
#include "profile.hpp"

namespace c2::vehicle {

const char* name() { return profile::kName; }
const Envelope& envelope() { return profile::kEnvelope; }
const Model& model() { return profile::kModel; }

Controller& controller() {
  using namespace profile;
  static DummyMpc<kHorizon, kStates, kInputs> controller(kEnvelope, kIterations);
  return controller;
}

}  // namespace c2::vehicle
