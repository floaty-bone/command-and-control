// NUCLEO-G474RE: STM32G474RE, Cortex-M4F at 170 MHz. The link is USART2 on PA2/PA3, which the Nucleo's ST-LINK
// brings out as a virtual COM port on the same USB cable that flashes it. Registers directly, through ST's CMSIS
// header: four peripherals don't need a HAL.
#include <array>

#include "board.hpp"
#include "stm32g4xx.h"

namespace {

constexpr std::uint32_t kCoreHz = 170'000'000;
constexpr std::uint32_t kBaud = 921'600;

volatile std::uint32_t g_millis = 0;
// The cycle counter's high word, kept by the tick, so microseconds keep counting past its 25 s wrap.
volatile std::uint32_t g_cycles_high = 0;
volatile std::uint32_t g_cycles_last = 0;

// Bytes from the node, filled by the UART interrupt and emptied by the loop.
std::array<std::uint8_t, 512> g_rx{};
volatile std::uint16_t g_rx_head = 0;
volatile std::uint16_t g_rx_tail = 0;

// 170 MHz from the internal 16 MHz oscillator: PLL /4 ×85 /2.
void clocks() {
  RCC->APB1ENR1 = RCC->APB1ENR1 | RCC_APB1ENR1_PWREN;
  (void)RCC->APB1ENR1;
  PWR->CR5 = PWR->CR5 & ~PWR_CR5_R1MODE;  // Range 1 boost: needed above 150 MHz.
  FLASH->ACR = FLASH_ACR_LATENCY_4WS | FLASH_ACR_PRFTEN | FLASH_ACR_ICEN | FLASH_ACR_DCEN;
  while ((FLASH->ACR & FLASH_ACR_LATENCY) != FLASH_ACR_LATENCY_4WS) {
  }
  RCC->PLLCFGR = (2u << RCC_PLLCFGR_PLLSRC_Pos)    // HSI16
                 | (3u << RCC_PLLCFGR_PLLM_Pos)    // /4: 4 MHz in
                 | (85u << RCC_PLLCFGR_PLLN_Pos)   // ×85: 340 MHz
                 | (0u << RCC_PLLCFGR_PLLR_Pos)    // /2: 170 MHz
                 | RCC_PLLCFGR_PLLREN;
  RCC->CR = RCC->CR | RCC_CR_PLLON;
  while ((RCC->CR & RCC_CR_PLLRDY) == 0) {
  }
  // Through AHB /2 for a moment, as the reference manual asks when stepping up past 80 MHz.
  RCC->CFGR = (RCC->CFGR & ~RCC_CFGR_HPRE) | (8u << RCC_CFGR_HPRE_Pos);
  RCC->CFGR = (RCC->CFGR & ~RCC_CFGR_SW) | (3u << RCC_CFGR_SW_Pos);
  while ((RCC->CFGR & RCC_CFGR_SWS) != (3u << RCC_CFGR_SWS_Pos)) {
  }
  for (int i = 0; i < 200; ++i) __NOP();  // At least 1 µs.
  RCC->CFGR = RCC->CFGR & ~RCC_CFGR_HPRE;
}

void cycle_counter() {
  CoreDebug->DEMCR = CoreDebug->DEMCR | CoreDebug_DEMCR_TRCENA_Msk;
  DWT->CYCCNT = 0;
  DWT->CTRL = DWT->CTRL | DWT_CTRL_CYCCNTENA_Msk;
}

void uart() {
  RCC->AHB2ENR = RCC->AHB2ENR | RCC_AHB2ENR_GPIOAEN;
  RCC->APB1ENR1 = RCC->APB1ENR1 | RCC_APB1ENR1_USART2EN;
  (void)RCC->APB1ENR1;
  // PA2 (TX) and PA3 (RX) to alternate function 7, fast.
  GPIOA->MODER = (GPIOA->MODER & ~((3u << 4) | (3u << 6))) | (2u << 4) | (2u << 6);
  GPIOA->OSPEEDR = GPIOA->OSPEEDR | (3u << 4) | (3u << 6);
  GPIOA->AFR[0] = (GPIOA->AFR[0] & ~((0xFu << 8) | (0xFu << 12))) | (7u << 8) | (7u << 12);
  USART2->BRR = (kCoreHz + kBaud / 2) / kBaud;  // USART2 runs from PCLK1, 170 MHz.
  USART2->CR1 = USART_CR1_TE | USART_CR1_RE | USART_CR1_RXNEIE_RXFNEIE | USART_CR1_UE;
  NVIC_SetPriority(USART2_IRQn, 1);
  NVIC_EnableIRQ(USART2_IRQn);
}

// The independent watchdog, on its own 32 kHz oscillator: 100 ms without a kick resets the chip.
void watchdog() {
  IWDG->KR = 0xCCCC;  // Start.
  IWDG->KR = 0x5555;  // Unlock PR and RLR.
  IWDG->PR = 3;       // /32: a 1 kHz count.
  IWDG->RLR = 100;
  while (IWDG->SR != 0) {
  }
  IWDG->KR = 0xAAAA;
}

}  // namespace

extern "C" void SysTick_Handler() {
  g_millis = g_millis + 1;
  const std::uint32_t cycles = DWT->CYCCNT;
  if (cycles < g_cycles_last) g_cycles_high = g_cycles_high + 1;
  g_cycles_last = cycles;
}

extern "C" void USART2_IRQHandler() {
  const std::uint32_t isr = USART2->ISR;
  // A byte lost to overrun or noise costs the frame it was in: COBS finds the next one.
  if ((isr & (USART_ISR_ORE | USART_ISR_FE | USART_ISR_NE)) != 0) {
    USART2->ICR = USART_ICR_ORECF | USART_ICR_FECF | USART_ICR_NECF;
  }
  if ((isr & USART_ISR_RXNE_RXFNE) != 0) {
    const auto byte = static_cast<std::uint8_t>(USART2->RDR);
    const auto head = g_rx_head;
    const auto next = static_cast<std::uint16_t>((head + 1u) % g_rx.size());
    if (next != g_rx_tail) {  // Full: drop it, as the line would have.
      g_rx[head] = byte;
      g_rx_head = next;
    }
  }
}

namespace board {

void init() {
  clocks();
  cycle_counter();
  SysTick_Config(kCoreHz / 1000);
  uart();
  watchdog();
}

std::uint32_t millis() { return g_millis; }

std::uint32_t micros() {
  __disable_irq();
  const std::uint32_t low = DWT->CYCCNT;
  std::uint32_t high = g_cycles_high;
  if (low < g_cycles_last) ++high;  // Wrapped since the last tick.
  __enable_irq();
  const std::uint64_t cycles = (static_cast<std::uint64_t>(high) << 32) | low;
  return static_cast<std::uint32_t>(cycles / (kCoreHz / 1'000'000));
}

void write(std::span<const std::uint8_t> bytes) {
  // A frame is at most 64 bytes: 0.7 ms at 921600 baud, so waiting on it beats a DMA channel.
  for (const std::uint8_t b : bytes) {
    while ((USART2->ISR & USART_ISR_TXE_TXFNF) == 0) {
    }
    USART2->TDR = b;
  }
}

std::optional<std::uint8_t> read() {
  const auto tail = g_rx_tail;
  if (tail == g_rx_head) return std::nullopt;
  const std::uint8_t byte = g_rx[tail];
  g_rx_tail = static_cast<std::uint16_t>((tail + 1u) % g_rx.size());
  return byte;
}

void kick() { IWDG->KR = 0xAAAA; }

void sleep() { __WFI(); }

std::uint16_t chip_id() {
  const auto* uid = reinterpret_cast<const std::uint32_t*>(UID_BASE);
  const std::uint32_t mixed = uid[0] ^ uid[1] ^ uid[2];
  return static_cast<std::uint16_t>((mixed ^ (mixed >> 16)) | 1u);
}

}  // namespace board
