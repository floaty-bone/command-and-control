#include "mpc.hpp"

#include <cmath>

namespace c2 {

MpcCache make_cache(float step_s, float drag, float q_pos, float q_vel, float r, float rho) {
  const float a01 = step_s, a11 = 1.0f - drag * step_s;
  const float b0 = 0.5f * step_s * step_s, b1 = step_s;
  const float qp = q_pos + rho, qv = q_vel + rho, rr = r + rho;
  // P ← Q + AᵀPA − AᵀPB (R + BᵀPB)⁻¹ BᵀPA, until it settles.
  float p00 = qp, p01 = 0.0f, p11 = qv;
  float k0 = 0.0f, k1 = 0.0f, quu_inv = 0.0f;
  for (int i = 0; i < 2000; ++i) {
    // PB.
    const float pb0 = p00 * b0 + p01 * b1, pb1 = p01 * b0 + p11 * b1;
    const float btpb = b0 * pb0 + b1 * pb1;
    quu_inv = 1.0f / (rr + btpb);
    // BᵀPA = (BᵀP) A, a row.
    const float bpa0 = pb0;
    const float bpa1 = pb0 * a01 + pb1 * a11;
    k0 = quu_inv * bpa0;
    k1 = quu_inv * bpa1;
    // AᵀPA.
    const float pa01 = p00 * a01 + p01 * a11;
    const float pa11 = p01 * a01 + p11 * a11;
    const float apa00 = p00;
    const float apa01 = pa01;
    const float apa11 = a01 * pa01 + a11 * pa11;
    // AᵀPB Kinf = (BᵀPA)ᵀ K.
    const float n00 = qp + apa00 - bpa0 * k0;
    const float n01 = apa01 - bpa0 * k1;
    const float n11 = qv + apa11 - bpa1 * k1;
    const float change = std::abs(n00 - p00) + std::abs(n01 - p01) + std::abs(n11 - p11);
    p00 = n00, p01 = n01, p11 = n11;
    if (change < 1e-7f) break;
  }
  MpcCache c{};
  c.a01 = a01, c.a11 = a11, c.b0 = b0, c.b1 = b1;
  c.q_pos = q_pos, c.q_vel = q_vel, c.r = r, c.rho = rho;
  c.k = {k0, k1};
  c.p = {{{p00, p01}, {p01, p11}}};
  c.quu_inv = quu_inv;
  // (A − BK)ᵀ
  const float m00 = 1.0f - b0 * k0, m01 = a01 - b0 * k1;
  const float m10 = -b1 * k0, m11 = a11 - b1 * k1;
  c.amb = {{{m00, m10}, {m01, m11}}};
  return c;
}

}  // namespace c2
