// The STM32G474's vector table: the initial stack, the 15 Cortex-M4 exceptions, then its 102 interrupts. Only the
// reset, the tick and USART2 are handled; everything else stops in Default_Handler for the watchdog to reset.
#include <array>
#include <cstdint>

extern "C" {
extern std::uint32_t _estack;
void Reset_Handler();
void Default_Handler();
void SysTick_Handler();
void USART2_IRQHandler();
}

using Handler = void (*)();

constexpr int kIrqs = 102;
constexpr int kUsart2Irq = 38;
// Every vector after the stack pointer, so entry n here is vector n + 1.
constexpr std::size_t kHandlers = 15 + kIrqs;

struct VectorTable {
  const void* stack;
  std::array<Handler, kHandlers> handlers;
};

constexpr std::array<Handler, kHandlers> handlers() {
  std::array<Handler, kHandlers> h{};
  h.fill(Default_Handler);
  for (const int reserved : {7, 8, 9, 10, 13}) h[reserved - 1] = nullptr;
  h[1 - 1] = Reset_Handler;
  h[15 - 1] = SysTick_Handler;
  h[16 + kUsart2Irq - 1] = USART2_IRQHandler;
  return h;
}

extern "C" __attribute__((section(".isr_vector"), used)) const VectorTable g_vectors{&_estack, handlers()};
