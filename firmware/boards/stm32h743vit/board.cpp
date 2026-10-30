// STM32H743VIT on our own board: Cortex-M7 at 480 MHz from the internal 64 MHz oscillator, so the board needs no
// crystal yet; the LDO supplies the core. The link is USART1 on PA9 (TX) / PA10 (RX). Change those three here when
// the board's schematic settles. Registers directly, through ST's CMSIS header, as on the Nucleo.
#include <array>

#include "board.hpp"
#include "stm32h7xx.h"

namespace {

constexpr std::uint32_t kCoreHz = 480'000'000;
constexpr std::uint32_t kApbHz = 120'000'000;  // USART1's clock: APB2.
constexpr std::uint32_t kBaud = 921'600;

volatile std::uint32_t g_millis = 0;
// The cycle counter's high word, kept by the tick, so microseconds keep counting past its 9 s wrap.
volatile std::uint32_t g_cycles_high = 0;
volatile std::uint32_t g_cycles_last = 0;

// Bytes from the node, filled by the UART interrupt and emptied by the loop.
std::array<std::uint8_t, 512> g_rx{};
volatile std::uint16_t g_rx_head = 0;
volatile std::uint16_t g_rx_tail = 0;

// 480 MHz from HSI: PLL1 /4 ×60 /2. The core at 480, AXI and AHB at 240, every APB at 120. 480 MHz needs voltage
// scale 0 (overdrive), which revision V of the chip has; a revision Y chip stops at 400.
void clocks() {
  PWR->CR3 = (PWR->CR3 & ~(PWR_CR3_SCUEN | PWR_CR3_LDOEN | PWR_CR3_BYPASS)) | PWR_CR3_LDOEN;
  while ((PWR->CSR1 & PWR_CSR1_ACTVOSRDY) == 0) {
  }
  PWR->D3CR = PWR->D3CR | PWR_D3CR_VOS;  // Scale 1 first,
  while ((PWR->D3CR & PWR_D3CR_VOSRDY) == 0) {
  }
  RCC->APB4ENR = RCC->APB4ENR | RCC_APB4ENR_SYSCFGEN;
  (void)RCC->APB4ENR;
  SYSCFG->PWRCR = SYSCFG->PWRCR | SYSCFG_PWRCR_ODEN;  // then scale 0.
  while ((PWR->D3CR & PWR_D3CR_VOSRDY) == 0) {
  }
  FLASH->ACR = FLASH_ACR_LATENCY_4WS | (2u << FLASH_ACR_WRHIGHFREQ_Pos);
  while ((FLASH->ACR & FLASH_ACR_LATENCY) != FLASH_ACR_LATENCY_4WS) {
  }
  RCC->PLLCKSELR = (RCC->PLLCKSELR & ~(RCC_PLLCKSELR_PLLSRC | RCC_PLLCKSELR_DIVM1)) | RCC_PLLCKSELR_PLLSRC_HSI |
                   (4u << RCC_PLLCKSELR_DIVM1_Pos);  // /4: 16 MHz in.
  constexpr std::uint32_t kPll1 = RCC_PLLCFGR_PLL1FRACEN | RCC_PLLCFGR_PLL1VCOSEL | RCC_PLLCFGR_PLL1RGE |
                                  RCC_PLLCFGR_DIVP1EN | RCC_PLLCFGR_DIVQ1EN | RCC_PLLCFGR_DIVR1EN;
  RCC->PLLCFGR = (RCC->PLLCFGR & ~kPll1) | (3u << RCC_PLLCFGR_PLL1RGE_Pos)  // 8–16 MHz in, wide VCO
                 | RCC_PLLCFGR_DIVP1EN;                                      // only P: the core
  RCC->PLL1DIVR = ((60u - 1u) << RCC_PLL1DIVR_N1_Pos)  // ×60: 960 MHz
                  | ((2u - 1u) << RCC_PLL1DIVR_P1_Pos)  // /2: 480 MHz
                  | ((4u - 1u) << RCC_PLL1DIVR_Q1_Pos) | ((2u - 1u) << RCC_PLL1DIVR_R1_Pos);
  RCC->CR = RCC->CR | RCC_CR_PLL1ON;
  while ((RCC->CR & RCC_CR_PLL1RDY) == 0) {
  }
  RCC->D1CFGR = (8u << RCC_D1CFGR_HPRE_Pos) | (4u << RCC_D1CFGR_D1PPRE_Pos);       // AHB /2, APB3 /2
  RCC->D2CFGR = (4u << RCC_D2CFGR_D2PPRE1_Pos) | (4u << RCC_D2CFGR_D2PPRE2_Pos);  // APB1 /2, APB2 /2
  RCC->D3CFGR = (4u << RCC_D3CFGR_D3PPRE_Pos);                                    // APB4 /2
  RCC->CFGR = (RCC->CFGR & ~RCC_CFGR_SW) | RCC_CFGR_SW_PLL1;
  while ((RCC->CFGR & RCC_CFGR_SWS) != RCC_CFGR_SWS_PLL1) {
  }
}

// The M7's caches: code and constants run from flash at full speed. The firmware's RAM is the DTCM, which the
// D-cache leaves alone, and there is no DMA, so nothing has to be kept coherent.
void caches() {
  SCB_EnableICache();
  SCB_EnableDCache();
}

void cycle_counter() {
  CoreDebug->DEMCR = CoreDebug->DEMCR | CoreDebug_DEMCR_TRCENA_Msk;
  DWT->LAR = 0xC5ACCE55;  // The M7's DWT is locked until this is written.
  DWT->CYCCNT = 0;
  DWT->CTRL = DWT->CTRL | DWT_CTRL_CYCCNTENA_Msk;
}

void uart() {
  RCC->AHB4ENR = RCC->AHB4ENR | RCC_AHB4ENR_GPIOAEN;
  RCC->APB2ENR = RCC->APB2ENR | RCC_APB2ENR_USART1EN;
  (void)RCC->APB2ENR;
  // PA9 (TX) and PA10 (RX) to alternate function 7, fast.
  GPIOA->MODER = (GPIOA->MODER & ~((3u << 18) | (3u << 20))) | (2u << 18) | (2u << 20);
  GPIOA->OSPEEDR = GPIOA->OSPEEDR | (3u << 18) | (3u << 20);
  GPIOA->AFR[1] = (GPIOA->AFR[1] & ~((0xFu << 4) | (0xFu << 8))) | (7u << 4) | (7u << 8);
  USART1->BRR = (kApbHz + kBaud / 2) / kBaud;
  USART1->CR1 = USART_CR1_TE | USART_CR1_RE | USART_CR1_RXNEIE_RXFNEIE | USART_CR1_UE;
  NVIC_SetPriority(USART1_IRQn, 1);
  NVIC_EnableIRQ(USART1_IRQn);
}

// The independent watchdog, on its own 32 kHz oscillator: 100 ms without a kick resets the chip.
void watchdog() {
  IWDG1->KR = 0xCCCC;  // Start.
  IWDG1->KR = 0x5555;  // Unlock PR and RLR.
  IWDG1->PR = 3;       // /32: a 1 kHz count.
  IWDG1->RLR = 100;
  while (IWDG1->SR != 0) {
  }
  IWDG1->KR = 0xAAAA;
}

}  // namespace

extern "C" void SysTick_Handler() {
  g_millis = g_millis + 1;
  const std::uint32_t cycles = DWT->CYCCNT;
  if (cycles < g_cycles_last) g_cycles_high = g_cycles_high + 1;
  g_cycles_last = cycles;
}

extern "C" void USART1_IRQHandler() {
  const std::uint32_t isr = USART1->ISR;
  // A byte lost to overrun or noise costs the frame it was in: COBS finds the next one.
  if ((isr & (USART_ISR_ORE | USART_ISR_FE | USART_ISR_NE)) != 0) {
    USART1->ICR = USART_ICR_ORECF | USART_ICR_FECF | USART_ICR_NECF;
  }
  if ((isr & USART_ISR_RXNE_RXFNE) != 0) {
    const auto byte = static_cast<std::uint8_t>(USART1->RDR);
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
  caches();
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
    while ((USART1->ISR & USART_ISR_TXE_TXFNF) == 0) {
    }
    USART1->TDR = b;
  }
}

std::optional<std::uint8_t> read() {
  const auto tail = g_rx_tail;
  if (tail == g_rx_head) return std::nullopt;
  const std::uint8_t byte = g_rx[tail];
  g_rx_tail = static_cast<std::uint16_t>((tail + 1u) % g_rx.size());
  return byte;
}

void kick() { IWDG1->KR = 0xAAAA; }

void sleep() { __WFI(); }

std::uint16_t chip_id() {
  const auto* uid = reinterpret_cast<const std::uint32_t*>(UID_BASE);
  const std::uint32_t mixed = uid[0] ^ uid[1] ^ uid[2];
  return static_cast<std::uint16_t>((mixed ^ (mixed >> 16)) | 1u);
}

}  // namespace board
