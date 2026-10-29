# NUCLEO-G474RE: Cortex-M4 with its single-precision FPU. Included before any target is defined, so the firmware
# core is built for it too.
set(C2_CPU_FLAGS -mcpu=cortex-m4 -mthumb -mfpu=fpv4-sp-d16 -mfloat-abi=hard)
