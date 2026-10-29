// Just enough of a test framework: CHECK records a failure and carries on, finish() reports and sets the exit code.
#pragma once

#include <cstdio>

namespace c2::test {

inline int failures = 0;

inline void fail(const char* expr, const char* file, int line) {
  std::printf("%s:%d: CHECK failed: %s\n", file, line, expr);
  ++failures;
}

inline int finish(const char* suite) {
  if (failures == 0) {
    std::printf("%s: ok\n", suite);
    return 0;
  }
  std::printf("%s: %d failed\n", suite, failures);
  return 1;
}

}  // namespace c2::test

#define CHECK(expr) ((expr) ? (void)0 : c2::test::fail(#expr, __FILE__, __LINE__))
