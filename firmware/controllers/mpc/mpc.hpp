// Model predictive control, as TinyMPC does it (ADMM over an LQR whose Riccati solution is cached at start-up),
// written for this one problem at a fixed size: no Eigen, no heap, the same work every cycle. Shared by every
// vehicle; each sizes it (the horizon, at build time) and tunes it (MpcTuning) in its profile.hpp.
//
// The vehicle's translational dynamics separate into three axes, each a double integrator with drag: position and
// velocity, driven by acceleration. Each axis gets its own small MPC with box limits on position (the envelope),
// velocity and acceleration. The 3D speed and acceleration limits are shared between the axes in proportion to
// where the vehicle is heading, so a straight-line move respects them as a whole.
#pragma once

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>

#include "controller.hpp"
#include "types.hpp"
#include "vec.hpp"

namespace c2 {

struct MpcTuning {
  float step_s = 0.25f;           // Between knots: with 20 knots, a 5 s look-ahead.
  int max_iterations = 60;        // ADMM iterations per step, at most.
  float tolerance = 0.05f;        // m, m/s and m/s²: converged once primal and dual residuals are under it.
  float q_pos = 1.0f, q_vel = 2.0f, r = 0.3f;  // Weights flying to a point.
  float hold_q_vel = 1.0f, hold_r = 0.1f;      // Weights holding a velocity.
  float rho = 4.0f;               // ADMM penalty.
  float min_share = 0.3f;         // Each axis gets at least this share of the 3D limits.
};

// The LQR solution one axis's MPC needs, for one set of weights, and the model it was solved for. Computed once.
struct MpcCache {
  float a01, a11, b0, b1;                   // x' = A x + B u, x = (position, velocity).
  float q_pos, q_vel, r, rho;
  std::array<float, 2> k;                   // Feedback gain Kinf.
  std::array<std::array<float, 2>, 2> p;    // Cost-to-go Pinf.
  float quu_inv;                            // (R + rho + B'PB)⁻¹
  std::array<std::array<float, 2>, 2> amb;  // (A − BK)ᵀ
};

// Solves the discrete Riccati equation for one axis by iteration. drag is the model's linear drag, 1/s.
MpcCache make_cache(float step_s, float drag, float q_pos, float q_vel, float r, float rho);

// The floating-point operations (a multiply-add counts two) one step of ADMM takes at most on `problems` separate
// problems (three axes, or one coupled model), each of n knots with nx states and nu inputs: the linear cost, the
// backward pass, the forward pass and the projection, every iteration. What the budget (tools/budget.cpp) estimates
// a chip's time from.
constexpr std::uint64_t admm_ops(int n, int nx, int nu, int iterations, int problems = 3) {
  const auto N = static_cast<std::uint64_t>(n), X = static_cast<std::uint64_t>(nx), U = static_cast<std::uint64_t>(nu);
  const std::uint64_t cost = N * (2 * X + 2 * U);
  const std::uint64_t backward = (N - 1) * (2 * U * X + 2 * U * U + X * (2 * X + 2 * U));
  const std::uint64_t forward = (N - 1) * (U * (2 * X + 1) + X * (2 * X + 2 * U));
  const std::uint64_t projection = N * (5 * X + 4 * U);
  return static_cast<std::uint64_t>(problems) * static_cast<std::uint64_t>(iterations) *
         (cost + backward + forward + projection);
}

template <int N>
class AxisMpc {
 public:
  struct Limits {
    float p_min, p_max;  // m
    float v_max;         // m/s, either way
    float a_max;         // m/s², either way
  };
  struct Result {
    int iterations;
    float residual;
    bool converged;
  };

  // The acceleration to command now, from position p0 and velocity v0, towards (p_ref, v_ref). The acceleration is
  // usable whether or not ADMM converged within its iterations.
  Result solve(const MpcCache& c, const MpcTuning& tune, float p0, float v0, float p_ref, float v_ref,
               const Limits& lim, float& accel);

 private:
  static float clamp(float x, float lo, float hi) { return std::min(std::max(x, lo), hi); }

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

template <int Horizon>
class Mpc final : public Controller {
 public:
  static_assert(Horizon >= 2, "the horizon needs at least two knots");

  Mpc(const Envelope& envelope, const Model& model, const MpcTuning& tuning)
      : env_(envelope),
        tune_(tuning),
        position_(make_cache(tuning.step_s, model.drag, tuning.q_pos, tuning.q_vel, tuning.r, tuning.rho)),
        velocity_(make_cache(tuning.step_s, model.drag, 0.0f, tuning.hold_q_vel, tuning.hold_r, tuning.rho)) {}

  Vec3 step(const Target& target, const Measured& m) override;
  ControllerStats stats() const override { return stats_; }
  // At most, when every axis runs all its iterations.
  std::uint64_t ops_per_step() const { return admm_ops(Horizon, 2, 1, tune_.max_iterations); }

 private:
  Envelope env_;
  MpcTuning tune_;
  MpcCache position_;  // Weights for flying to a point.
  MpcCache velocity_;  // Weights for holding a velocity.
  std::array<AxisMpc<Horizon>, 3> axes_;
  ControllerStats stats_{};
};

template <int N>
typename AxisMpc<N>::Result AxisMpc<N>::solve(const MpcCache& c, const MpcTuning& tune, float p0, float v0,
                                              float p_ref, float v_ref, const Limits& lim, float& accel) {
  const float rho = c.rho;
  // A target further than the horizon can reach only makes ADMM slow to settle on "go flat out": aim at the
  // furthest point it can reach instead, which gives the same plan for the first knots.
  const float reach = lim.v_max * static_cast<float>(N - 1) * tune.step_s;
  p_ref = clamp(p_ref, p0 - reach, p0 + reach);
  // The reference's pull: −Q x_ref, and at the end −(P − ρI) x_ref, since P already holds the ρ the penalty adds.
  const float ref_p = -c.q_pos * p_ref, ref_v = -c.q_vel * v_ref;
  const float end_p = -(c.p[0][0] * p_ref + c.p[0][1] * v_ref) + rho * p_ref;
  const float end_v = -(c.p[1][0] * p_ref + c.p[1][1] * v_ref) + rho * v_ref;

  Result out{0, 0.0f, false};
  while (out.iterations < tune.max_iterations && !out.converged) {
    ++out.iterations;
    // Linear cost from the current slacks and duals.
    for (int k = 0; k < N - 1; ++k) r_[k] = -rho * (z_[k] - y_[k]);
    for (int k = 0; k < N; ++k) {
      qp_[k] = ref_p - rho * (sp_[k] - gp_[k]);
      qv_[k] = ref_v - rho * (sv_[k] - gv_[k]);
    }
    pp_[N - 1] = end_p - rho * (sp_[N - 1] - gp_[N - 1]);
    pv_[N - 1] = end_v - rho * (sv_[N - 1] - gv_[N - 1]);

    // Backward pass over the cached Riccati solution.
    for (int k = N - 2; k >= 0; --k) {
      d_[k] = c.quu_inv * (c.b0 * pp_[k + 1] + c.b1 * pv_[k + 1] + r_[k]);
      pp_[k] = qp_[k] + c.amb[0][0] * pp_[k + 1] + c.amb[0][1] * pv_[k + 1] - c.k[0] * r_[k];
      pv_[k] = qv_[k] + c.amb[1][0] * pp_[k + 1] + c.amb[1][1] * pv_[k + 1] - c.k[1] * r_[k];
    }
    // Forward pass from where the vehicle is.
    xp_[0] = p0, xv_[0] = v0;
    for (int k = 0; k < N - 1; ++k) {
      u_[k] = -(c.k[0] * xp_[k] + c.k[1] * xv_[k]) - d_[k];
      xp_[k + 1] = xp_[k] + c.a01 * xv_[k] + c.b0 * u_[k];
      xv_[k + 1] = c.a11 * xv_[k] + c.b1 * u_[k];
    }

    // Project onto the limits, update the duals, and measure how far apart the two are.
    float primal = 0.0f, dual = 0.0f;
    for (int k = 0; k < N - 1; ++k) {
      const float z = clamp(u_[k] + y_[k], -lim.a_max, lim.a_max);
      dual = std::max(dual, std::abs(z - z_[k]));
      z_[k] = z;
      y_[k] += u_[k] - z;
      primal = std::max(primal, std::abs(u_[k] - z));
    }
    // The first knot is where the vehicle is: nothing to project.
    sp_[0] = xp_[0], sv_[0] = xv_[0], gp_[0] = 0.0f, gv_[0] = 0.0f;
    for (int k = 1; k < N; ++k) {
      const float sp = clamp(xp_[k] + gp_[k], lim.p_min, lim.p_max);
      const float sv = clamp(xv_[k] + gv_[k], -lim.v_max, lim.v_max);
      dual = std::max(dual, std::max(std::abs(sp - sp_[k]), std::abs(sv - sv_[k])));
      sp_[k] = sp, sv_[k] = sv;
      gp_[k] += xp_[k] - sp;
      gv_[k] += xv_[k] - sv;
      primal = std::max(primal, std::max(std::abs(xp_[k] - sp), std::abs(xv_[k] - sv)));
    }
    out.residual = std::max(primal, rho * dual);
    out.converged = primal < tune.tolerance && rho * dual < tune.tolerance;
  }
  accel = clamp(z_[0], -lim.a_max, lim.a_max);
  if (!std::isfinite(accel)) {
    // Start again from nothing next cycle rather than carry a broken warm start.
    *this = AxisMpc{};
    accel = 0.0f;
    out.converged = false;
  }
  return out;
}

template <int Horizon>
Vec3 Mpc<Horizon>::step(const Target& target, const Measured& m) {
  const float speed = std::min(target.speed_limit, env_.max_speed);
  // Share the 3D limits between the axes along the way the vehicle should be going.
  const Vec3 way = target.follow_velocity ? target.velocity : target.position - m.position;
  const float way_norm = norm(way);
  const auto share = [&](float axis) {
    return way_norm > 0.5f ? std::max(std::abs(axis) / way_norm, tune_.min_share) : 1.0f / std::sqrt(3.0f);
  };
  const std::array<float, 3> shares = {share(way.e), share(way.n), share(way.u)};
  const std::array<float, 3> p0 = {m.position.e, m.position.n, m.position.u};
  const std::array<float, 3> v0 = {m.velocity.e, m.velocity.n, m.velocity.u};
  const std::array<float, 3> p_ref = {target.position.e, target.position.n, target.position.u};
  const std::array<float, 3> v_ref = {target.velocity.e, target.velocity.n, target.velocity.u};
  const MpcCache& cache = target.follow_velocity ? velocity_ : position_;
  const float ahead = static_cast<float>(Horizon - 1) * tune_.step_s;

  stats_ = {};
  std::array<float, 3> a{};
  for (int i = 0; i < 3; ++i) {
    const bool up = i == 2;
    const typename AxisMpc<Horizon>::Limits lim{up ? env_.min_alt : -env_.max_range,
                                                up ? env_.max_alt : env_.max_range, speed * shares[i],
                                                env_.max_accel * shares[i]};
    // Velocity mode has no position to go to: only the end of the horizon weighs position, so aim it where the
    // velocity would take the vehicle.
    const float ref = target.follow_velocity ? p0[i] + v_ref[i] * ahead : p_ref[i];
    const auto r = axes_[i].solve(cache, tune_, p0[i], v0[i], ref, target.follow_velocity ? v_ref[i] : 0.0f, lim, a[i]);
    stats_.iterations = static_cast<std::uint16_t>(std::max<int>(stats_.iterations, r.iterations));
    stats_.residual = std::max(stats_.residual, r.residual);
    stats_.converged = stats_.converged && r.converged;
    stats_.saturated = stats_.saturated || std::abs(a[i]) >= lim.a_max * 0.999f;
  }
  const Vec3 accel = wire::clamp_norm({a[0], a[1], a[2]}, env_.max_accel);
  stats_.channels = {target.follow_velocity ? 0.0f : norm(target.position - m.position), norm(m.velocity),
                     norm(accel), 0.0f};
  return accel;
}

}  // namespace c2
