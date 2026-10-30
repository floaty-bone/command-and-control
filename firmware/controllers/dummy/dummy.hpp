// A stand-in for a vehicle's MPC until the real one is written. It commands what the proportional controller would
// (safe and simple), and spends the real solver's effort on a fake solve of the same shape: for each of Problems
// problems (3, one per axis, for a vehicle whose axes are controlled apart; 1 for a coupled model of the whole
// vehicle), ADMM's linear cost, backward pass, forward pass and projection over Horizon knots of States states and
// Inputs inputs, for the full iteration count every cycle, on its own arrays. So the vehicle's controller costs on each chip what its MPC
// will at worst, in time and in memory, before that MPC exists. The fake solve's numbers mean nothing for the flight.
#pragma once

#include <algorithm>
#include <array>
#include <cmath>
#include <cstdint>

#include "controller.hpp"
#include "mpc.hpp"
#include "pid.hpp"
#include "types.hpp"
#include "vec.hpp"

namespace c2 {

template <int Horizon, int States, int Inputs, int Problems = 3>
class DummyMpc final : public Controller {
 public:
  static_assert(Horizon >= 2 && States >= 1 && Inputs >= 1, "a horizon of at least two knots, a state, an input");
  static_assert(Problems == 1 || Problems == 3, "one problem per axis, or one for the whole vehicle");

  DummyMpc(const Envelope& envelope, int iterations) : env_(envelope), iterations_(iterations) {}

  Vec3 step(const Target& target, const Measured& m) override {
    const Vec3 accel = proportional(target, m, env_);
    float residual = 0.0f;
    const std::array<float, 3> start = {m.position.e, m.position.n, m.position.u};
    for (int i = 0; i < Problems; ++i) residual = std::max(residual, axes_[i].solve(start[i], iterations_));
    stats_.iterations = static_cast<std::uint16_t>(iterations_);
    stats_.residual = residual;
    stats_.converged = true;
    stats_.saturated = norm(accel) >= env_.max_accel * 0.999f;
    stats_.channels = {target.follow_velocity ? 0.0f : norm(target.position - m.position), norm(m.velocity),
                       norm(accel), 0.0f};
    return accel;
  }

  ControllerStats stats() const override { return stats_; }
  // Every step: the dummy always runs all its iterations.
  std::uint64_t ops_per_step() const { return admm_ops(Horizon, States, Inputs, iterations_, Problems); }

 private:
  static constexpr int N = Horizon, NX = States, NU = Inputs;
  using X = std::array<float, NX>;
  using U = std::array<float, NU>;

  // One fake problem: the arrays the real one keeps, and matrices of the real sizes with stable values.
  class Axis {
   public:
    // Returns the fake solve's final primal residual.
    float solve(float start, int iterations) {
      constexpr float kRho = 4.0f, kLimit = 1000.0f;
      float residual = 0.0f;
      for (int it = 0; it < iterations; ++it) {
        for (int k = 0; k < N; ++k) {
          for (int j = 0; j < NX; ++j) q_[k][j] = -kRho * (s_[k][j] - g_[k][j]);
          for (int j = 0; j < NU; ++j) r_[k][j] = -kRho * (z_[k][j] - y_[k][j]);
        }
        p_[N - 1] = q_[N - 1];
        for (int k = N - 2; k >= 0; --k) {
          U bp{};
          for (int a = 0; a < NU; ++a) {
            bp[a] = r_[k][a];
            for (int j = 0; j < NX; ++j) bp[a] += kB * p_[k + 1][j];
          }
          for (int a = 0; a < NU; ++a) {
            float v = 0.0f;
            for (int b = 0; b < NU; ++b) v += (a == b ? kQuuDiag : kQuuOff) * bp[b];
            d_[k][a] = v;
          }
          for (int j = 0; j < NX; ++j) {
            float v = q_[k][j];
            for (int l = 0; l < NX; ++l) v += (j == l ? kAmbDiag : kAmbOff) * p_[k + 1][l];
            for (int a = 0; a < NU; ++a) v -= kK * r_[k][a];
            p_[k][j] = v;
          }
        }
        x_[0].fill(start * 1e-3f);
        for (int k = 0; k < N - 1; ++k) {
          for (int a = 0; a < NU; ++a) {
            float v = -d_[k][a];
            for (int j = 0; j < NX; ++j) v -= kK * x_[k][j];
            u_[k][a] = v;
          }
          for (int j = 0; j < NX; ++j) {
            float v = 0.0f;
            for (int l = 0; l < NX; ++l) v += (j == l ? kADiag : kAOff) * x_[k][l];
            for (int a = 0; a < NU; ++a) v += kB * u_[k][a];
            x_[k + 1][j] = v;
          }
        }
        residual = 0.0f;
        for (int k = 0; k < N; ++k) {
          for (int j = 0; j < NX; ++j) {
            const float s = std::clamp(x_[k][j] + g_[k][j], -kLimit, kLimit);
            g_[k][j] += x_[k][j] - s;
            s_[k][j] = s;
            residual = std::max(residual, std::abs(x_[k][j] - s));
          }
          for (int a = 0; a < NU; ++a) {
            const float z = std::clamp(u_[k][a] + y_[k][a], -kLimit, kLimit);
            y_[k][a] += u_[k][a] - z;
            z_[k][a] = z;
          }
        }
      }
      if (!std::isfinite(residual)) *this = Axis{};
      return residual;
    }

   private:
    static constexpr float kADiag = 0.9f, kAOff = 0.01f, kB = 0.1f, kK = 0.1f;
    static constexpr float kAmbDiag = 0.5f, kAmbOff = 0.01f, kQuuDiag = 0.1f, kQuuOff = 0.01f;
    std::array<X, N> x_{}, s_{}, g_{}, q_{}, p_{};
    std::array<U, N> u_{}, z_{}, y_{}, r_{}, d_{};
  };

  Envelope env_;
  int iterations_;
  std::array<Axis, Problems> axes_{};
  ControllerStats stats_{};
};

}  // namespace c2
