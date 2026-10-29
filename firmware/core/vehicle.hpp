// What the firmware needs to know about the vehicle it flies, and all it needs: the counterpart of board.hpp. Each
// vehicle in vehicles/ implements it in vehicle.cpp from the numbers in its profile.hpp; which one is built is
// picked at build time (C2_VEHICLE).
#pragma once

#include <cstddef>
#include <cstdint>

#include "controller.hpp"
#include "types.hpp"

namespace c2::vehicle {

// Its folder's name, as reported to the node.
const char* name();
// What it may do: nothing the node sends can widen it.
const Envelope& envelope();
// Its dynamics, for the simulated vehicle in SITL and on the bench board.
const Model& model();
// Its controller, one for the life of the firmware.
Controller& controller();

// What the controller costs, for the budget (tools/budget.cpp).
struct ControllerCost {
  std::size_t bytes;            // Its state, all static.
  std::uint64_t ops_per_step;   // Floating-point operations a step takes at most.
};
ControllerCost controller_cost();

}  // namespace c2::vehicle
