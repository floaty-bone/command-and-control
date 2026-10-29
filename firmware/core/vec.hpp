// Arithmetic on the wire's east-north-up vectors.
#pragma once

#include <cmath>

#include "wire.hpp"

namespace c2::wire {

constexpr Vec3 operator+(Vec3 a, Vec3 b) { return {a.e + b.e, a.n + b.n, a.u + b.u}; }
constexpr Vec3 operator-(Vec3 a, Vec3 b) { return {a.e - b.e, a.n - b.n, a.u - b.u}; }
constexpr Vec3 operator*(Vec3 a, float k) { return {a.e * k, a.n * k, a.u * k}; }

inline float norm(Vec3 a) { return std::sqrt(a.e * a.e + a.n * a.n + a.u * a.u); }
inline float horizontal(Vec3 a) { return std::sqrt(a.e * a.e + a.n * a.n); }

// a, shortened to at most max long.
inline Vec3 clamp_norm(Vec3 a, float max) {
  const float n = norm(a);
  return n > max && n > 0.0f ? a * (max / n) : a;
}

}  // namespace c2::wire
