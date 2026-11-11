#include "monitor.hpp"

#include <algorithm>
#include <cmath>

namespace c2::monitor {
namespace {

using wire::FenceKind;
using wire::GuardFence;
using wire::GuardLeg;

struct P2 {
  float e, n;
};

P2 flat(Vec3 v) { return {v.e, v.n}; }
float dist(P2 a, P2 b) { return std::hypot(a.e - b.e, a.n - b.n); }

// The point of segment a-b nearest p.
P2 closest(P2 p, P2 a, P2 b) {
  const float de = b.e - a.e, dn = b.n - a.n;
  const float len2 = de * de + dn * dn;
  const float t = len2 > 0.0f ? std::clamp(((p.e - a.e) * de + (p.n - a.n) * dn) / len2, 0.0f, 1.0f) : 0.0f;
  return {a.e + t * de, a.n + t * dn};
}

float cross(P2 o, P2 a, P2 b) { return (a.e - o.e) * (b.n - o.n) - (a.n - o.n) * (b.e - o.e); }

// Whether segments p-q and a-b cross (touching counts).
bool crosses(P2 p, P2 q, P2 a, P2 b) {
  const float d1 = cross(a, b, p), d2 = cross(a, b, q), d3 = cross(p, q, a), d4 = cross(p, q, b);
  return ((d1 > 0.0f) != (d2 > 0.0f) || d1 == 0.0f || d2 == 0.0f) &&
         ((d3 > 0.0f) != (d4 > 0.0f) || d3 == 0.0f || d4 == 0.0f) &&
         std::min(p.e, q.e) <= std::max(a.e, b.e) && std::min(a.e, b.e) <= std::max(p.e, q.e) &&
         std::min(p.n, q.n) <= std::max(a.n, b.n) && std::min(a.n, b.n) <= std::max(p.n, q.n);
}

P2 vertex(const GuardData& g, const GuardFence& f, std::size_t i) {
  const auto& v = g.vertex[f.first + i];
  return {v[0], v[1]};
}

// Horizontally inside the fence's polygon (even-odd) or circle.
bool inside(const GuardData& g, const GuardFence& f, P2 p) {
  if (f.vertices == 0) return dist(p, {f.center_e, f.center_n}) <= f.radius;
  bool in = false;
  for (std::size_t i = 0, j = f.vertices - 1u; i < f.vertices; j = i++) {
    const P2 a = vertex(g, f, i), b = vertex(g, f, j);
    if ((a.n > p.n) != (b.n > p.n) && p.e < (b.e - a.e) * (p.n - a.n) / (b.n - a.n) + a.e) in = !in;
  }
  return in;
}

// How far p is from the fence's edge, horizontally.
float to_edge(const GuardData& g, const GuardFence& f, P2 p) {
  if (f.vertices == 0) return std::fabs(dist(p, {f.center_e, f.center_n}) - f.radius);
  float d = INFINITY;
  for (std::size_t i = 0, j = f.vertices - 1u; i < f.vertices; j = i++) {
    const P2 a = vertex(g, f, i), b = vertex(g, f, j);
    d = std::min(d, dist(p, closest(p, a, b)));
  }
  return d;
}

// Whether the way p-q crosses the fence's edge.
bool crosses_edge(const GuardData& g, const GuardFence& f, P2 p, P2 q) {
  if (f.vertices == 0) {
    const P2 c{f.center_e, f.center_n};
    const float near = dist(c, closest(c, p, q));
    return near <= f.radius && std::max(dist(p, c), dist(q, c)) >= f.radius;
  }
  for (std::size_t i = 0, j = f.vertices - 1u; i < f.vertices; j = i++) {
    if (crosses(p, q, vertex(g, f, i), vertex(g, f, j))) return true;
  }
  return false;
}

// Between the fence's floor and ceiling (each only when it has one).
bool within_levels(const GuardFence& f, float u) {
  return (!(f.flags & wire::fence::kFloor) || u >= f.floor) && (!(f.flags & wire::fence::kCeiling) || u <= f.ceiling);
}

}  // namespace

std::size_t points(const GuardData& g, bool with_lost) {
  return g.legs + (with_lost ? g.lost_legs : 0u);
}

const GuardLeg& point(const GuardData& g, std::size_t k) {
  return k < g.legs ? g.leg[k] : g.lost[k - g.legs];
}

Where locate(const GuardData& g, std::size_t count, std::size_t from, Vec3 p) {
  Where best{};
  if (count < 2) return best;
  from = std::clamp<std::size_t>(from, 1, count - 1);
  const std::size_t to = std::min(count, from + kAhead + 1);
  float best_off = INFINITY;
  for (std::size_t k = from; k < to; ++k) {
    const P2 a = flat(point(g, k - 1).end), b = flat(point(g, k).end), x = flat(p);
    const float off = dist(x, closest(x, a, b));
    // Ties go to the later segment: at a route point the vehicle is on its way along the next leg.
    if (off <= best_off) {
      best_off = off;
      best = {k, off, dist(x, b)};
    }
  }
  return best;
}

Where nearest(const GuardData& g, std::size_t count, Vec3 p) {
  Where best{};
  float best_off = INFINITY;
  for (std::size_t from = 1; from < count; from += kAhead + 1) {
    const Where w = locate(g, count, from, p);
    if (w.segment != 0 && w.off < best_off) best_off = w.off, best = w;
  }
  return best;
}

float floor_of(const GuardData& g, std::size_t k) {
  if (k == 0) return -INFINITY;
  const GuardLeg& a = point(g, k - 1);
  const GuardLeg& b = point(g, k);
  return std::min(b.min_safe, std::min(a.end.u, b.end.u));
}

Terrain terrain(float floor, Vec3 p, Vec3 v, float climb_accel, const Limits& lim) {
  const float sink = std::max(0.0f, -v.u);
  const float lost = climb_accel > 0.0f ? sink * sink / (2.0f * climb_accel) : 0.0f;
  return {p.u + lim.terrain_tolerance_m < floor + lost, floor - p.u};
}

std::uint32_t unix_now(const GuardData& g, std::uint32_t node_ms_now) {
  return g.unix_s + static_cast<std::uint32_t>(static_cast<std::int32_t>(node_ms_now - g.node_ms) / 1000);
}

bool in_force(const GuardFence& f, std::uint32_t unix_s) {
  return !(f.flags & wire::fence::kWindow) || (unix_s >= f.start && unix_s < f.end);
}

FenceHit fences(const GuardData& g, std::uint32_t unix_s, Vec3 p, Vec3 q) {
  FenceHit hit{};
  float worst = INFINITY;
  const P2 a = flat(p), b = flat(q);
  for (std::uint8_t i = 0; i < g.fences; ++i) {
    const GuardFence& f = g.fence[i];
    if (!in_force(f, unix_s)) continue;
    const bool in_p = inside(g, f, a), in_q = inside(g, f, b);
    const bool across = crosses_edge(g, f, a, b);
    bool trip = false;
    float by = to_edge(g, f, a);
    if (f.kind == FenceKind::KeepOut) {
      const bool level = within_levels(f, p.u) || within_levels(f, q.u);
      trip = level && (in_p || in_q || across);
      if (in_p && within_levels(f, p.u)) by = -by;
    } else {
      const bool out_p = !in_p || !within_levels(f, p.u);
      trip = out_p || !in_q || !within_levels(f, q.u) || across;
      if (out_p) by = -by;
    }
    if (trip && by < worst) {
      worst = by;
      hit = {true, i, by};
    }
  }
  return hit;
}

float need(const wire::GuardSite& s, Vec3 p) {
  const float km = dist(flat(p), flat(s.position)) / 1000.0f;
  return std::max(0.0f, s.fuel_pct + s.pct_per_km * (km - s.distance_m / 1000.0f));
}

Fuel fuel(const GuardData& g, Vec3 p, float battery_pct) {
  Fuel out{};
  for (std::uint8_t i = 0; i < g.sites; ++i) {
    const float margin = battery_pct - need(g.site[i], p) - g.reserve_pct;
    if (!out.any || margin > out.margin) out = {true, false, i, margin};
  }
  out.trip = out.any && out.margin < 0.0f;
  return out;
}

bool Conformance::update(float off, std::uint32_t now_ms, const Limits& lim) {
  if (off <= lim.off_route_m) {
    off_ = false;
    return false;
  }
  if (!off_) {
    off_ = true;
    off_since_ = now_ms;
  }
  return now_ms - off_since_ > lim.off_route_ms;
}

}  // namespace c2::monitor
