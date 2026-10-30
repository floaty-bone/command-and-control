# STM32H743VIT, on our own board: the flight controller firmware, c2-fc.elf, with .bin and .hex beside it for flashing.
set(BOARD_DIR ${CMAKE_CURRENT_LIST_DIR})

add_executable(c2-fc
  boards/bare-metal/main.cpp
  boards/bare-metal/reset.cpp
  ${BOARD_DIR}/board.cpp
  ${BOARD_DIR}/vectors.cpp)
target_include_directories(c2-fc PRIVATE boards/bare-metal)
target_include_directories(c2-fc SYSTEM PRIVATE vendor/cmsis/core vendor/cmsis/device-h7)
target_compile_definitions(c2-fc PRIVATE STM32H743xx C2_BOARD_NAME="${C2_BOARD}")
target_link_libraries(c2-fc PRIVATE c2_${C2_VEHICLE})
target_link_options(c2-fc PRIVATE
  -T${BOARD_DIR}/link.ld
  -nostartfiles
  --specs=nano.specs
  --specs=nosys.specs
  -Wl,--gc-sections
  -Wl,--print-memory-usage
  -Wl,-Map=${CMAKE_CURRENT_BINARY_DIR}/c2-fc.map)
set_target_properties(c2-fc PROPERTIES SUFFIX .elf LINK_DEPENDS ${BOARD_DIR}/link.ld)
add_custom_command(TARGET c2-fc POST_BUILD
  COMMAND ${CMAKE_OBJCOPY} -O binary $<TARGET_FILE:c2-fc> ${CMAKE_CURRENT_BINARY_DIR}/c2-fc.bin
  COMMAND ${CMAKE_OBJCOPY} -O ihex $<TARGET_FILE:c2-fc> ${CMAKE_CURRENT_BINARY_DIR}/c2-fc.hex
  COMMAND ${CMAKE_SIZE} $<TARGET_FILE:c2-fc>
  VERBATIM)
