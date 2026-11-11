# The firmware's test suites built for the Cortex-M4F and run under QEMU (mps2-an386) by ctest. The C
# runtime is newlib's rdimon: printing and reading files go to the host through semihosting.
set(BOARD_DIR ${CMAKE_CURRENT_LIST_DIR})

# ctest runs each test as: <emulator…> <test.elf>.
find_program(C2_QEMU qemu-system-arm)
set(CMAKE_CROSSCOMPILING_EMULATOR
  ${C2_QEMU} -M mps2-an386 -nographic -monitor none -serial none
  -semihosting-config enable=on,target=native -kernel)

enable_testing()
foreach(suite wire autopilot mpc monitor)
  add_executable(${suite}_test tests/${suite}_test.cpp ${BOARD_DIR}/vectors.cpp)
  target_link_libraries(${suite}_test PRIVATE c2_firmware)
  target_link_options(${suite}_test PRIVATE -T${BOARD_DIR}/link.ld --specs=rdimon.specs -Wl,--gc-sections -Wl,--no-warn-rwx-segments)
  set_target_properties(${suite}_test PROPERTIES SUFFIX .elf LINK_DEPENDS ${BOARD_DIR}/link.ld)
  add_test(NAME ${suite} COMMAND ${suite}_test)
  # Semihosting can't be trusted to carry the exit code through every QEMU, so a pass is the suite saying so.
  set_tests_properties(${suite} PROPERTIES PASS_REGULAR_EXPRESSION "${suite}: ok" TIMEOUT 600)
endforeach()
target_compile_definitions(wire_test PRIVATE C2_VECTORS="${CMAKE_CURRENT_SOURCE_DIR}/contract/vectors.txt")

# The vehicle being built, flown on the Cortex-M4F.
add_executable(flight_test tests/flight_test.cpp ${BOARD_DIR}/vectors.cpp)
target_link_libraries(flight_test PRIVATE c2_${C2_VEHICLE})
target_link_options(flight_test PRIVATE -T${BOARD_DIR}/link.ld --specs=rdimon.specs -Wl,--gc-sections -Wl,--no-warn-rwx-segments)
set_target_properties(flight_test PROPERTIES SUFFIX .elf LINK_DEPENDS ${BOARD_DIR}/link.ld)
add_test(NAME flight COMMAND flight_test)
set_tests_properties(flight PROPERTIES PASS_REGULAR_EXPRESSION "flight: ok" TIMEOUT 600)
