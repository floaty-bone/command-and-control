cmake_minimum_required(VERSION 3.20)
project(c2_firmware LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

# The vehicles: one folder each in vehicles/.
file(GLOB C2_VEHICLES RELATIVE ${CMAKE_CURRENT_SOURCE_DIR}/vehicles ${CMAKE_CURRENT_SOURCE_DIR}/vehicles/*)

if(CMAKE_CROSSCOMPILING)
  # One vehicle on one board: a folder in vehicles/ and one in boards/. The board's CPU flags apply to everything.
  set(C2_VEHICLE quadcopter CACHE STRING "The vehicle to build for, a folder in vehicles/")
  set(C2_BOARD stm32h743vit CACHE STRING "The board to build for, a folder in boards/")
  include(boards/${C2_BOARD}/cpu.cmake)
  add_compile_options(${C2_CPU_FLAGS} -fno-exceptions -fno-rtti -fno-threadsafe-statics
                      -ffunction-sections -fdata-sections -fstack-usage)
  add_link_options(${C2_CPU_FLAGS})
  set(C2_VEHICLES ${C2_VEHICLE})
endif()

# The shared firmware, the same on every vehicle and board: the core, the controllers, the simulated vehicle.
add_library(c2_firmware
  core/wire.cpp
  core/autopilot.cpp
  core/guard.cpp
  core/monitor.cpp
  controllers/mpc/mpc.cpp
  controllers/pid/pid.cpp
  sim/plant.cpp)
target_include_directories(c2_firmware PUBLIC core controllers/mpc controllers/pid controllers/dummy sim)
if(MSVC)
  target_compile_options(c2_firmware PUBLIC /W4 /WX /permissive- /utf-8)
else()
  target_compile_options(c2_firmware PUBLIC -Wall -Wextra -Wconversion -Wshadow -Werror)
endif()

# Each vehicle: its profile on top of the shared firmware, as the library c2_<vehicle>.
foreach(vehicle ${C2_VEHICLES})
  add_library(c2_${vehicle} vehicles/${vehicle}/vehicle.cpp)
  target_include_directories(c2_${vehicle} PUBLIC vehicles/${vehicle})
  target_link_libraries(c2_${vehicle} PUBLIC c2_firmware)
endforeach()

if(NOT CMAKE_CROSSCOMPILING)
  # Every vehicle's firmware on this PC, flying its simulated airframe.
  foreach(vehicle ${C2_VEHICLES})
    add_executable(mcu-sitl-${vehicle} boards/pc/main.cpp)
    target_link_libraries(mcu-sitl-${vehicle} PRIVATE c2_${vehicle})
    if(WIN32)
      target_link_libraries(mcu-sitl-${vehicle} PRIVATE ws2_32 winmm)
    endif()
  endforeach()

  enable_testing()
  add_executable(wire_test tests/wire_test.cpp)
  target_link_libraries(wire_test PRIVATE c2_firmware)
  target_compile_definitions(wire_test PRIVATE C2_VECTORS="${CMAKE_CURRENT_SOURCE_DIR}/contract/vectors.txt")
  add_test(NAME wire COMMAND wire_test)

  add_executable(autopilot_test tests/autopilot_test.cpp)
  target_link_libraries(autopilot_test PRIVATE c2_firmware)
  add_test(NAME autopilot COMMAND autopilot_test)

  add_executable(mpc_test tests/mpc_test.cpp)
  target_link_libraries(mpc_test PRIVATE c2_firmware)
  add_test(NAME mpc COMMAND mpc_test)

  add_executable(monitor_test tests/monitor_test.cpp)
  target_link_libraries(monitor_test PRIVATE c2_firmware)
  add_test(NAME monitor COMMAND monitor_test)
  add_executable(monitor_time tests/monitor_time.cpp)
  target_link_libraries(monitor_time PRIVATE c2_firmware)
  add_test(NAME monitor-time COMMAND monitor_time)

  add_executable(dummy_test tests/dummy_test.cpp)
  target_link_libraries(dummy_test PRIVATE c2_firmware)
  add_test(NAME dummy COMMAND dummy_test)

  # Every vehicle flown on its own envelope, model and controller, and what its controller costs.
  foreach(vehicle ${C2_VEHICLES})
    add_executable(flight_test_${vehicle} tests/flight_test.cpp)
    target_link_libraries(flight_test_${vehicle} PRIVATE c2_${vehicle})
    add_test(NAME flight-${vehicle} COMMAND flight_test_${vehicle})
    add_executable(budget-${vehicle} tools/budget.cpp)
    target_link_libraries(budget-${vehicle} PRIVATE c2_${vehicle})
  endforeach()
else()
  include(boards/${C2_BOARD}/board.cmake)
endif()
