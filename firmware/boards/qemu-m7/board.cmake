# The H743's Cortex-M7, under QEMU (mps2-an500), for the monitors' worst-case time (ROUTE_PLANNING_PLAN step 7.2):
# built with the H743's flags, run with -icount shift=0 so the emulated clock counts instructions, one a nanosecond.
# The monitor suite runs here too. Start-up, link script and semihosting as boards/qemu-m4f.
set(M4F_DIR ${CMAKE_CURRENT_SOURCE_DIR}/boards/qemu-m4f)

find_program(C2_QEMU qemu-system-arm)
set(CMAKE_CROSSCOMPILING_EMULATOR
  ${C2_QEMU} -M mps2-an500 -icount shift=0 -nographic -monitor none -serial none
  -semihosting-config enable=on,target=native -kernel)

enable_testing()
foreach(name monitor_test monitor_time)
  add_executable(${name} tests/${name}.cpp ${M4F_DIR}/vectors.cpp)
  target_link_libraries(${name} PRIVATE c2_firmware)
  target_link_options(${name} PRIVATE -T${M4F_DIR}/link.ld --specs=rdimon.specs -Wl,--gc-sections -Wl,--no-warn-rwx-segments)
  set_target_properties(${name} PROPERTIES SUFFIX .elf LINK_DEPENDS ${M4F_DIR}/link.ld)
endforeach()
add_test(NAME monitor COMMAND monitor_test)
set_tests_properties(monitor PROPERTIES PASS_REGULAR_EXPRESSION "monitor: ok" TIMEOUT 600)
add_test(NAME monitor-time COMMAND monitor_time)
set_tests_properties(monitor-time PROPERTIES PASS_REGULAR_EXPRESSION "monitor-time: ok" TIMEOUT 600)
