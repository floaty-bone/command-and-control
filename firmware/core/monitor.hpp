// The monitors guarding the held route (ROUTE_PLANNING_PLAN step 7.2; survey H, ASTM F3269, NASA EVAA): small
// checks of fixed worst-case time, each a function of the held upload and the vehicle's state, tested on its own.
// The autopilot runs them, starts a recovery when one trips and tells the node. Every loop here is bounded by the
// upload's fixed limits (guard:: in wire.hpp): no heap, no recursion, no search.
#pragma once

#include <cstddef>
#include <cstdint>

#include "guard.hpp"
#include "types.hpp"

namespace c2::monitor {

// The monitors' thresholds. The same for every vehicle for now.
struct Limits {
  float terrain_tolerance_m = 5.0f;  // Below the floor by less than this is noise, not a trip.
  float climb_margin_m = 30.0f;      // A climb recovery goes this far above the floor.
  float fence_look_s = 5.0f;         // A fence trips this long before the vehicle would reach it.
  float turn_away_m = 150.0f;        // How far back a turn away goes.
  float off_route_m = 150.0f;        // Conformance: off the route by more than this...
  std::uint32_t off_route_ms = 10000;  // ...for longer than this.
  float reach_m = 20.0f;             // A route point or a landing site is reached this near, horizontally.
  std::uint32_t fuel_every_ms = 1000;
  std::uint32_t settle_cycles = 5;   // Terrain and fence trip only after this many cycles in a row (100 ms).
  std::uint32_t own_hold_ms = 20000;  // On its own, a hold recovery lasts this long before the route goes on.
};
inline constexpr Limits kLimits{};

// The held routes as one path: the route's points, then the lost-link route's when with_lost.
std::size_t points(const GuardData& g, bool with_lost);
const wire::GuardLeg& point(const GuardData& g, std::size_t k);

// Where the vehicle is along the path: the segment k (from point k - 1 to point k) nearest it horizontally.
struct Where {
  std::size_t segment = 0;  // 0: no path (fewer than two points).
  float off = 0.0f;         // Horizontal distance from it.
  float left = 0.0f;        // Horizontal distance from the vehicle to the segment's end point.
};
// The nearest of the segments from `from` on, at most kAhead of them, so the time is fixed and a route that comes
// back on itself doesn't pull the vehicle back to an earlier pass.
inline constexpr std::size_t kAhead = 4;
Where locate(const GuardData& g, std::size_t count, std::size_t from, Vec3 p);
// The nearest of every segment, for joining the path from anywhere.
Where nearest(const GuardData& g, std::size_t count, Vec3 p);

// The lowest the vehicle may be on segment k: the leg's minimum safe altitude, but never above what the route
// itself flies there (a climb from A starts below the first leg's floor by design).
float floor_of(const GuardData& g, std::size_t k);

// Terrain floor: how far below the floor the vehicle is (negative above it), and whether that trips, allowing for
// the height it would lose before a climb at climb_accel arrests its sink.
struct Terrain {
  bool trip = false;
  float below = 0.0f;
};
Terrain terrain(float floor, Vec3 p, Vec3 v, float climb_accel, const Limits& lim = kLimits);

// The Unix time now, from the upload's clock and the node's heartbeat clock (extrapolated on the MCU's own while
// the node is silent).
std::uint32_t unix_now(const GuardData& g, std::uint32_t node_ms_now);
bool in_force(const wire::GuardFence& f, std::uint32_t unix_s);

// Fence: the vehicle now (p) and where it will be (q), against every fence in force. A keep-out trips when either
// is inside it or the way between crosses it; a keep-in when either is outside it or the way crosses its edge.
struct FenceHit {
  bool trip = false;
  std::uint8_t index = 0;
  float by = 0.0f;  // Metres from its edge, negative across it.
};
FenceHit fences(const GuardData& g, std::uint32_t unix_s, Vec3 p, Vec3 q);

// Fuel to site: the margin at each landing site, the battery less what it needs to get there and the reserve.
// best is the site with the most; a trip is that margin below zero: no site left with its reserve.
struct Fuel {
  bool any = false;
  bool trip = false;
  std::uint8_t best = 0;
  float margin = 0.0f;  // Percent of full.
};
Fuel fuel(const GuardData& g, Vec3 p, float battery_pct);
// What a site needs from p: fuel_pct + pct_per_km x (its distance now in km - distance_m / 1000), never below 0.
float need(const wire::GuardSite& s, Vec3 p);

// Conformance: off the route by more than off_route_m for longer than off_route_ms.
class Conformance {
 public:
  bool update(float off, std::uint32_t now_ms, const Limits& lim = kLimits);
  void reset() { off_since_ = 0, off_ = false; }

 private:
  bool off_ = false;
  std::uint32_t off_since_ = 0;
};

}  // namespace c2::monitor
