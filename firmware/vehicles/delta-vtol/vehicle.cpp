#include "vehicle.hpp"

#include "dummy.hpp"
#include "profile.hpp"

namespace c2::vehicle {

const char* name() { return profile::kName; }
const Envelope& envelope() { return profile::kEnvelope; }
const Model& model() { return profile::kModel; }

namespace {

using namespace profile;
using Chosen = DummyMpc<kHorizon, kStates, kInputs, kProblems>;

Chosen& chosen() {
  static Chosen controller(kEnvelope, kIterations);
  return controller;
}

}  // namespace

Controller& controller() { return chosen(); }
ControllerCost controller_cost() { return {sizeof(Chosen), chosen().ops_per_step()}; }

}  // namespace c2::vehicle
