// The firmware on the board: the same loop mcu-sitl runs (core/vehicle), at 50 Hz on the board's tick, talking to
// the node over the board's UART.
//
// Bench mode: with no airframe yet, the simulated vehicle (core/plant) runs on the chip too, as in SITL. On a real
// vehicle, the plant gives way to the sensors and the motor outputs; nothing else here changes.
#include "board.hpp"
#include "plant.hpp"
#include "vehicle.hpp"

namespace {

constexpr float kBenchStartAlt = 300.0f;  // m above home: hovering, as mcu-sitl --start-alt 300.
constexpr float kBenchBattery = 64.0f;    // %

class UartLink final : public c2::Link {
 public:
  void write(std::span<const std::uint8_t> bytes) override { board::write(bytes); }
};

bool reached(std::uint32_t now, std::uint32_t deadline) {
  return static_cast<std::int32_t>(now - deadline) >= 0;
}

}  // namespace

[[noreturn]] void firmware_main() {
  board::init();
  static UartLink link;
  static c2::Vehicle vehicle(c2::Envelope{}, board::chip_id(), link, board::micros);
  static c2::Plant plant({0.0f, 0.0f, kBenchStartAlt}, kBenchBattery, board::chip_id());

  std::uint32_t next = board::millis();
  for (;;) {
    const std::uint32_t now = board::millis();
    while (const auto byte = board::read()) vehicle.receive(*byte, now);
    const c2::Vec3 accel = vehicle.step(now, plant.measure());
    plant.step(accel, c2::Vehicle::kPeriodMs / 1000.0f);
    board::kick();

    next += c2::Vehicle::kPeriodMs;
    if (reached(board::millis(), next)) {
      // The cycle took longer than its 20 ms: report it, and start the next one now rather than racing to catch up.
      vehicle.note_overrun();
      next = board::millis();
    }
    while (!reached(board::millis(), next)) board::sleep();
  }
}
