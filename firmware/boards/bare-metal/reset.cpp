// From power-on to the firmware: the FPU on, .data copied from flash, .bss cleared, constructors run. Shared by
// every board; each board's vectors.cpp points the reset vector here.
#include <cstdint>

extern "C" {
// From the board's linker script.
extern std::uint32_t _sidata, _sdata, _edata, _sbss, _ebss;
void __libc_init_array();

void Reset_Handler();
void Default_Handler();
// Newlib's __libc_init_array calls these; with no C runtime start files there is nothing for them to do.
void _init() {}
void _fini() {}
// A pure virtual called by mistake: stop, and let the watchdog reset the chip.
void __cxa_pure_virtual() { Default_Handler(); }
}

[[noreturn]] void firmware_main();

void Reset_Handler() {
  // Full access to the FPU (CP10, CP11) before anything compiled for hard float runs.
  volatile std::uint32_t& cpacr = *reinterpret_cast<volatile std::uint32_t*>(0xE000ED88u);
  cpacr = cpacr | (0xFu << 20);
  asm volatile("dsb\n isb" ::: "memory");

  for (std::uint32_t *src = &_sidata, *dst = &_sdata; dst < &_edata;) *dst++ = *src++;
  for (std::uint32_t* dst = &_sbss; dst < &_ebss;) *dst++ = 0;
  __libc_init_array();
  firmware_main();
}

// Every interrupt nobody handles, and every fault: stop here, and the watchdog resets the chip.
void Default_Handler() {
  for (;;) asm volatile("");
}
