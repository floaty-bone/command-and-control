// Model predictive control, as TinyMPC does it (ADMM over an LQR whose Riccati solution is cached at start-up),
// written for this one problem at a fixed size: no Eigen, no heap, the same work every cycle.
//
// The vehicle's translational dynamics separate into three axes, each a double integrator with drag: position and
// velocity, driven by acceleration. Each axis gets its own small MPC with box limits on position (the envelope),
// velocity and acceleration. The 3D speed and acceleration limits are shared between the axes in proportion to
// where the vehicle is heading, so a straight-line move respects them as a whole.
#pragma once

#include <array>
#include <cstdint>

#include "types.hpp"

namespace c2 {

// The LQR solution one axis's MPC needs, for one set of weights. Computed once.
struct MpcCache {
  float q_pos, q_vel, r, rho;
  std::array<float, 2> k;                   // Feedback gain Kinf.
  std::array<std::array<float, 2>, 2> p;    // Cost-to-go Pinf.
  float quu_inv;                            // (R + rho + B'PB)⁻¹
  std::array<std::array<float, 2>, 2> amb;  // (A − BK)ᵀ
};

class AxisMpc {
 public:
  static constexpr int kHorizon = 20;    // Knots.
  static constexpr float kStep = 0.25f;  // s between knots: a 5 s look-ahead, enough to brake from full speed.
  static constexpr int kMaxIterations = 60;

  struct Limits {
    float p_min, p_max;  // m
    float v_max;         // m/s, either way
    float a_max;         // m/s², either way
  };

  // The acceleration to command now, from position p0 and velocity v0, towards (p_ref, v_ref). Returns whether
  // ADMM converged within its iterations; the acceleration is usable either way.
  bool solve(const MpcCache& cache, float p0, float v0, float p_ref, float v_ref, const Limits& limits, float& accel);

 private:
  static constexpr int N = kHorizon;
  // Primal: the predicted trajectory.
  std::array<float, N> xp_{}, xv_{};
  std::array<float, N - 1> u_{};
  // Slacks (the trajectory projected onto the limits) and their scaled duals, kept between cycles as a warm start.
  std::array<float, N> sp_{}, sv_{}, gp_{}, gv_{};
  std::array<float, N - 1> z_{}, y_{};
  // The linear cost terms and the backward pass.
  std::array<float, N> qp_{}, qv_{}, pp_{}, pv_{};
  std::array<float, N - 1> r_{}, d_{};
};

class Mpc {
 public:
  explicit Mpc(const Envelope& envelope);

  // The acceleration to command. Sets converged to whether every axis's ADMM converged.
  Vec3 step(const Target& target, const Measured& m, bool& converged);

 private:
  Envelope env_;
  MpcCache position_;  // Weights for flying to a point.
  MpcCache velocity_;  // Weights for holding a velocity.
  std::array<AxisMpc, 3> axes_;
};

// Solves the discrete Riccati equation for one axis by iteration. drag is the model's linear drag, 1/s.
MpcCache make_cache(float q_pos, float q_vel, float r, float rho, float drag);

}  // namespace c2
