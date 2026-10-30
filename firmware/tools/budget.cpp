// budget-<vehicle>: what that vehicle's controller costs, and whether candidate chips could carry it. Memory is
// exact (its state is all static). The time on this PC is measured; the time on a chip is an estimate from the
// floating-point operations a step takes at most, at a rough number of cycles each, and only the chip itself gives
// the real one (the Autopilot's solve time, in Health and in the controller log).
//
//   budget-quadcopter
#include <algorithm>
#include <chrono>
#include <cstdio>

#include "autopilot.hpp"
#include "plant.hpp"
#include "vec.hpp"
#include "vehicle.hpp"

using namespace c2;

namespace {

struct Chip {
  const char* name;
  const char* core;
  int mhz;
  int ram_kb;
  double cycles_per_op;  // A guess, loads and loop overhead included: measure on the chip.
  bool has_board;        // A folder in boards/.
};

// All with a single-precision FPU, which an MPC needs.
constexpr Chip kChips[] = {
    {"STM32G431 (G4, small)", "M4F", 170, 32, 3.0, false},
    {"STM32G474 (nucleo-g474re)", "M4F", 170, 128, 3.0, true},
    {"STM32F411 (F4, low cost)", "M4F", 100, 128, 3.0, false},
    {"STM32F405 (F4)", "M4F", 168, 192, 3.0, false},
    {"STM32H743 (stm32h743vit)", "M7", 480, 128, 1.5, true},  // The RAM the firmware uses: its DTCM.
};

constexpr double kCycleUs = Autopilot::kPeriodMs * 1000.0;
constexpr double kStepBudgetUs = 5000.0;  // MCU_CONTRACT.md: the controller's step under 5 ms of the 20.

}  // namespace

int main() {
  const vehicle::ControllerCost cost = vehicle::controller_cost();
  const std::size_t state = cost.bytes + sizeof(Autopilot) + sizeof(Plant);

  // On this PC: a minute of flight out to a point and back, every step timed.
  Controller& controller = vehicle::controller();
  const Envelope& env = vehicle::envelope();
  Plant plant({0.0f, 0.0f, 30.0f}, 80.0f, 3, vehicle::model());
  double total_us = 0.0, max_us = 0.0;
  constexpr int kSteps = 3000;
  for (int i = 0; i < kSteps; ++i) {
    const Vec3 to = i < kSteps / 2 ? Vec3{300.0f, 200.0f, 60.0f} : Vec3{0.0f, 0.0f, 30.0f};
    const Measured m = plant.measure();
    const auto t0 = std::chrono::steady_clock::now();
    const Vec3 a = controller.step({to, {}, false, env.max_speed}, m);
    const double us = std::chrono::duration<double, std::micro>(std::chrono::steady_clock::now() - t0).count();
    plant.step(a, Autopilot::kPeriodMs / 1000.0f);
    total_us += us;
    if (i > 10) max_us = std::max(max_us, us);  // The first few warm the caches.
  }

  std::printf("%s\n", vehicle::name());
  std::printf("  controller   %zu bytes of RAM; the firmware's state with it %zu bytes\n", cost.bytes, state);
  std::printf("  each step    %llu floating-point operations at most\n",
              static_cast<unsigned long long>(cost.ops_per_step));
  std::printf("  on this PC   mean %.0f us, slowest %.0f us (%d steps)\n", total_us / kSteps, max_us, kSteps);
  std::printf("\n  on a chip, estimated (measure it there: the step must stay under %.0f ms of the %.0f ms cycle)\n",
              kStepBudgetUs / 1000.0, kCycleUs / 1000.0);
  std::printf("  %-27s %-4s %8s %8s %9s %8s\n", "", "core", "clock", "RAM", "step", "cycle");
  for (const Chip& c : kChips) {
    const double step_us = static_cast<double>(cost.ops_per_step) * c.cycles_per_op / c.mhz;
    const bool fits_time = step_us <= kStepBudgetUs;
    const bool fits_ram = state * 4 <= static_cast<std::size_t>(c.ram_kb) * 1024;  // A quarter, for the rest.
    std::printf("  %-27s %-4s %4d MHz %5d KB %6.2f ms %6.0f %%  %s%s\n", c.name, c.core, c.mhz, c.ram_kb,
                step_us / 1000.0, 100.0 * step_us / kCycleUs,
                fits_time && fits_ram ? "fits" : !fits_time ? "too slow" : "too little RAM",
                c.has_board ? "" : "  (no board folder yet)");
  }
  return 0;
}
