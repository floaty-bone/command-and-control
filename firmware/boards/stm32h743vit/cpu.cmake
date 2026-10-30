# STM32H743VIT: Cortex-M7 with its double-precision FPU. Included before any target is defined, so the firmware
# core is built for it too.
set(C2_CPU_FLAGS -mcpu=cortex-m7 -mthumb -mfpu=fpv5-d16 -mfloat-abi=hard)
