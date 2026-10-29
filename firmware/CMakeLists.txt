cmake_minimum_required(VERSION 3.20)
project(c2_firmware LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

# The portable firmware: everything the board runs except its own drivers.
add_library(c2_core core/wire.cpp core/mpc.cpp core/controller.cpp core/plant.cpp core/vehicle.cpp)
target_include_directories(c2_core PUBLIC core)
if(MSVC)
  target_compile_options(c2_core PUBLIC /W4 /WX /permissive- /utf-8)
else()
  target_compile_options(c2_core PUBLIC -Wall -Wextra -Wconversion -Wshadow -Werror)
endif()

if(NOT CMAKE_CROSSCOMPILING)
  # The firmware on this PC, flying the simulated vehicle.
  add_executable(mcu-sitl sitl/main.cpp)
  target_link_libraries(mcu-sitl PRIVATE c2_core)
  if(WIN32)
    target_link_libraries(mcu-sitl PRIVATE ws2_32 winmm)
  endif()

  enable_testing()
  add_executable(wire_test tests/wire_test.cpp)
  target_link_libraries(wire_test PRIVATE c2_core)
  target_compile_definitions(wire_test PRIVATE C2_VECTORS="${CMAKE_CURRENT_SOURCE_DIR}/contract/vectors.txt")
  add_test(NAME wire COMMAND wire_test)

  add_executable(vehicle_test tests/vehicle_test.cpp)
  target_link_libraries(vehicle_test PRIVATE c2_core)
  add_test(NAME vehicle COMMAND vehicle_test)

  add_executable(mpc_test tests/mpc_test.cpp)
  target_link_libraries(mpc_test PRIVATE c2_core)
  add_test(NAME mpc COMMAND mpc_test)
endif()
