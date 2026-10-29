cmake_minimum_required(VERSION 3.20)
project(c2_firmware LANGUAGES CXX)

set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

# The portable firmware: everything the board runs except its own drivers.
add_library(c2_core core/wire.cpp)
target_include_directories(c2_core PUBLIC core)
if(MSVC)
  target_compile_options(c2_core PUBLIC /W4 /WX /permissive- /utf-8)
else()
  target_compile_options(c2_core PUBLIC -Wall -Wextra -Wconversion -Wshadow -Werror)
endif()

if(NOT CMAKE_CROSSCOMPILING)
  enable_testing()
  add_executable(wire_test tests/wire_test.cpp)
  target_link_libraries(wire_test PRIVATE c2_core)
  target_compile_definitions(wire_test PRIVATE C2_VECTORS="${CMAKE_CURRENT_SOURCE_DIR}/contract/vectors.txt")
  add_test(NAME wire COMMAND wire_test)
endif()
