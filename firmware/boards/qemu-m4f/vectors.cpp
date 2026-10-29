// QEMU's mps2-an386, a Cortex-M4 with an FPU, for running the firmware's tests on the CPU the board has. The C
// runtime (newlib's rdimon, which talks to the host through semihosting) does the start-up; reset only has to turn
// the FPU on first.
#include <array>
#include <cstdint>

extern "C" {
extern std::uint32_t _estack;
[[noreturn]] void _start();
void Reset_Handler();
void Default_Handler();
}

void Reset_Handler() {
  volatile std::uint32_t& cpacr = *reinterpret_cast<volatile std::uint32_t*>(0xE000ED88u);
  cpacr = cpacr | (0xFu << 20);
  asm volatile("dsb\n isb" ::: "memory");
  _start();
}

void Default_Handler() {
  for (;;) asm volatile("");
}

using Handler = void (*)();

struct VectorTable {
  const void* stack;
  std::array<Handler, 15> handlers;
};

constexpr std::array<Handler, 15> handlers() {
  std::array<Handler, 15> h{};
  h.fill(Default_Handler);
  for (const int reserved : {7, 8, 9, 10, 13}) h[reserved - 1] = nullptr;
  h[1 - 1] = Reset_Handler;
  return h;
}

extern "C" __attribute__((section(".isr_vector"), used)) const VectorTable g_vectors{&_estack, handlers()};
