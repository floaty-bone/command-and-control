# The same Cortex-M4F flags as the NUCLEO-G474RE, so the tests run on the instruction set the board runs.
set(C2_CPU_FLAGS -mcpu=cortex-m4 -mthumb -mfpu=fpv4-sp-d16 -mfloat-abi=hard)
