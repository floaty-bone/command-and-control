// What the firmware needs from a board, and all it needs: a clock, the link, a watchdog. Each board in boards/
// implements it in board.cpp; the vehicle's loop (main.cpp) is the same on every one.
#pragma once

#include <cstdint>
#include <optional>
#include <span>

namespace board {

// Clocks, the millisecond tick, the link's UART and the watchdog. The watchdog runs from here on.
void init();

// Milliseconds since start-up.
std::uint32_t millis();
// Microseconds, free-running: for timing the controller, so only differences matter.
std::uint32_t micros();

// The link to the node.
void write(std::span<const std::uint8_t> bytes);
// The next byte received from the node, if any.
std::optional<std::uint8_t> read();

// Tells the watchdog the loop is alive. Without it for 100 ms, the chip resets.
void kick();
// Sleeps until the next interrupt.
void sleep();

// Different on every chip, for the link's session number.
std::uint16_t chip_id();

}  // namespace board
