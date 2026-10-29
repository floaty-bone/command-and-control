#include "mpc.hpp"

#include <algorithm>
#include <cmath>

#include "vec.hpp"

namespace c2 {
namespace {

constexpr float kDt = AxisMpc::kStep;
constexpr float kDrag = 0.05f;  // 1/s, as the airframe is modelled.
// x' = A x + B u, with x = (position, velocity).
constexpr float kA01 = kDt;
constexpr float kA11 = 1.0f - kDrag * kDt;
constexpr float kB0 = 0.5f * kDt * kDt;
constexpr float kB1 = kDt;

constexpr float kTolerance = 0.05f;  // m, m/s and m/s²: inside the sensors' noise.
// Each axis gets at least this share of the 3D limits, so it can still correct across the direction of travel.
constexpr float kMinShare = 0.3f;

float clamp(float x, float lo, float hi) { return std::min(std::max(x, lo), hi); }

}  // namespace

MpcCache make_cache(float q_pos, float q_vel, float r, float rho, float drag) {
  const float a01 = kDt, a11 = 1.0f - drag * kDt;
  const float qp = q_pos + rho, qv = q_vel + rho, rr = r + rho;
  // P ← Q + AᵀPA − AᵀPB (R + BᵀPB)⁻¹ BᵀPA, until it settles.
  float p00 = qp, p01 = 0.0f, p11 = qv;
  float k0 = 0.0f, k1 = 0.0f, quu_inv = 0.0f;
  for (int i = 0; i < 2000; ++i) {
    // PB and PA.
    const float pb0 = p00 * kB0 + p01 * kB1, pb1 = p01 * kB0 + p11 * kB1;
    const float btpb = kB0 * pb0 + kB1 * pb1;
    quu_inv = 1.0f / (rr + btpb);
    // BᵀPA = (BᵀP) A, a row.
    const float bpa0 = pb0;
    const float bpa1 = pb0 * a01 + pb1 * a11;
    k0 = quu_inv * bpa0;
    k1 = quu_inv * bpa1;
    // AᵀPA.
    const float pa00 = p00, pa01 = p00 * a01 + p01 * a11;
    const float pa10 = p01, pa11 = p01 * a01 + p11 * a11;
    const float apa00 = pa00;
    const float apa01 = pa01;
    const float apa11 = a01 * pa01 + a11 * pa11;
    (void)pa10;
    // AᵀPB Kinf = (BᵀPA)ᵀ K.
    const float n00 = qp + apa00 - bpa0 * k0;
    const float n01 = apa01 - bpa0 * k1;
    const float n11 = qv + apa11 - bpa1 * k1;
    const float change = std::abs(n00 - p00) + std::abs(n01 - p01) + std::abs(n11 - p11);
    p00 = n00, p01 = n01, p11 = n11;
    if (change < 1e-7f) break;
  }
  MpcCache c{};
  c.q_pos = q_pos, c.q_vel = q_vel, c.r = r, c.rho = rho;
  c.k = {k0, k1};
  c.p = {{{p00, p01}, {p01, p11}}};
  c.quu_inv = quu_inv;
  // (A − BK)ᵀ
  const float m00 = 1.0f - kB0 * k0, m01 = a01 - kB0 * k1;
  const float m10 = -kB1 * k0, m11 = a11 - kB1 * k1;
  c.amb = {{{m00, m10}, {m01, m11}}};
  return c;
}

bool AxisMpc::solve(const MpcCache& c, float p0, float v0, float p_ref, float v_ref, const Limits& lim,
                    float& accel) {
  const float rho = c.rho;
  // A target further than the horizon can reach only makes ADMM slow to settle on "go flat out": aim at the
  // furthest point it can reach instead, which gives the same plan for the first knots.
  const float reach = lim.v_max * (N - 1) * kStep;
  p_ref = clamp(p_ref, p0 - reach, p0 + reach);
  // The reference's pull: −Q x_ref, and at the end −(P − ρI) x_ref, since P already holds the ρ the penalty adds.
  const float ref_p = -c.q_pos * p_ref, ref_v = -c.q_vel * v_ref;
  const float end_p = -(c.p[0][0] * p_ref + c.p[0][1] * v_ref) + rho * p_ref;
  const float end_v = -(c.p[1][0] * p_ref + c.p[1][1] * v_ref) + rho * v_ref;

  bool converged = false;
  for (int it = 0; it < kMaxIterations && !converged; ++it) {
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
      d_[k] = c.quu_inv * (kB0 * pp_[k + 1] + kB1 * pv_[k + 1] + r_[k]);
      pp_[k] = qp_[k] + c.amb[0][0] * pp_[k + 1] + c.amb[0][1] * pv_[k + 1] - c.k[0] * r_[k];
      pv_[k] = qv_[k] + c.amb[1][0] * pp_[k + 1] + c.amb[1][1] * pv_[k + 1] - c.k[1] * r_[k];
    }
    // Forward pass from where the vehicle is.
    xp_[0] = p0, xv_[0] = v0;
    for (int k = 0; k < N - 1; ++k) {
      u_[k] = -(c.k[0] * xp_[k] + c.k[1] * xv_[k]) - d_[k];
      xp_[k + 1] = xp_[k] + kA01 * xv_[k] + kB0 * u_[k];
      xv_[k + 1] = kA11 * xv_[k] + kB1 * u_[k];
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
    converged = primal < kTolerance && rho * dual < kTolerance;
  }
  accel = clamp(z_[0], -lim.a_max, lim.a_max);
  if (!std::isfinite(accel)) {
    // Start again from nothing next cycle rather than carry a broken warm start.
    *this = AxisMpc{};
    accel = 0.0f;
    return false;
  }
  return converged;
}

Mpc::Mpc(const Envelope& envelope)
    : env_(envelope),
      position_(make_cache(1.0f, 2.0f, 0.3f, 4.0f, kDrag)),
      velocity_(make_cache(0.0f, 1.0f, 0.1f, 4.0f, kDrag)) {}

Vec3 Mpc::step(const Target& target, const Measured& m, bool& converged) {
  const float speed = std::min(target.speed_limit, env_.max_speed);
  // Share the 3D limits between the axes along the way the vehicle should be going.
  const Vec3 way = target.follow_velocity ? target.velocity : target.position - m.position;
  const float way_norm = wire::norm(way);
  const auto share = [&](float axis) {
    return way_norm > 0.5f ? std::max(std::abs(axis) / way_norm, kMinShare) : 1.0f / std::sqrt(3.0f);
  };
  const std::array<float, 3> shares = {share(way.e), share(way.n), share(way.u)};
  const std::array<float, 3> p0 = {m.position.e, m.position.n, m.position.u};
  const std::array<float, 3> v0 = {m.velocity.e, m.velocity.n, m.velocity.u};
  const std::array<float, 3> p_ref = {target.position.e, target.position.n, target.position.u};
  const std::array<float, 3> v_ref = {target.velocity.e, target.velocity.n, target.velocity.u};
  const MpcCache& cache = target.follow_velocity ? velocity_ : position_;

  converged = true;
  std::array<float, 3> a{};
  for (int i = 0; i < 3; ++i) {
    const bool up = i == 2;
    const AxisMpc::Limits lim{up ? env_.min_alt : -env_.max_range, up ? env_.max_alt : env_.max_range,
                              speed * shares[i], env_.max_accel * shares[i]};
    // Velocity mode has no position to go to: only the end of the horizon weighs position, so aim it where the
    // velocity would take the vehicle.
    const float ref = target.follow_velocity ? p0[i] + v_ref[i] * (AxisMpc::kHorizon - 1) * AxisMpc::kStep : p_ref[i];
    converged &= axes_[i].solve(cache, p0[i], v0[i], ref, target.follow_velocity ? v_ref[i] : 0.0f, lim, a[i]);
  }
  return wire::clamp_norm({a[0], a[1], a[2]}, env_.max_accel);
}

}  // namespace c2
