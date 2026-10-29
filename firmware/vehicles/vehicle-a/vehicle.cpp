#include "vehicle.hpp"

#include "profile.hpp"

namespace c2::vehicle {

const char* name() { return profile::kName; }
const Envelope& envelope() { return profile::kEnvelope; }
const Model& model() { return profile::kModel; }

}  // namespace c2::vehicle
