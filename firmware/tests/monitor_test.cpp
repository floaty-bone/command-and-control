// The monitors (ROUTE_PLANNING_PLAN step 7.2), each on its own: where the vehicle is on the route, the terrain
// floor, the fences and their windows, fuel to site and conformance, each tripping and not.
#include <cmath>

#include "monitor.hpp"
#include "test.hpp"

using namespace c2;
using namespace c2::wire;
namespace mon = c2::monitor;

namespace {

constexpr std::uint32_t kUnix = 1794268800u;  // The upload's wall clock, at node clock 2000 ms.

GuardLeg leg(std::uint8_t i, Vec3 end, float min_safe, LegRoute route = LegRoute::Main) {
  return {1, route, i, end, 15.0f, min_safe};
}

// A route east then north, 100 m up over a floor of 80; a lost-link route back west; a home site.
GuardData route() {
  GuardData g{};
  g.id = 1;
  g.unix_s = kUnix;
  g.node_ms = 2000;
  g.reserve_pct = 5.0f;
  g.legs = 3;
  g.leg[0] = leg(0, {0.0f, 0.0f, 30.0f}, 20.0f);
  g.leg[1] = leg(1, {1000.0f, 0.0f, 100.0f}, 80.0f);
  g.leg[2] = leg(2, {1000.0f, 1000.0f, 100.0f}, 80.0f);
  g.lost_legs = 2;
  g.lost[0] = leg(0, {1000.0f, 1000.0f, 100.0f}, 80.0f, LegRoute::Lost);
  g.lost[1] = leg(1, {0.0f, 1000.0f, 60.0f}, 50.0f, LegRoute::Lost);
  return g;
}

// A square keep-out, 300-700 east by 100-400 north, from 100 m up to 900.
void add_square(GuardData& g, FenceKind kind = FenceKind::KeepOut, std::uint8_t flags = fence::kFloor | fence::kCeiling) {
  const std::uint8_t first = g.vertices;
  g.vertex[first + 0] = {300.0f, 100.0f};
  g.vertex[first + 1] = {700.0f, 100.0f};
  g.vertex[first + 2] = {700.0f, 400.0f};
  g.vertex[first + 3] = {300.0f, 400.0f};
  g.vertices = static_cast<std::uint8_t>(first + 4);
  g.fence[g.fences] = {1, g.fences, kind, flags, first, 4, 100.0f, 900.0f, 0, 0, 500.0f, 250.0f, 300.0f};
  ++g.fences;
}

void where_on_the_route() {
  const GuardData g = route();
  const auto w = mon::locate(g, mon::points(g, false), 1, {400.0f, 30.0f, 100.0f});
  CHECK(w.segment == 1 && std::fabs(w.off - 30.0f) < 0.01f && std::fabs(w.left - std::hypot(600.0f, 30.0f)) < 0.1f);
  const auto n = mon::locate(g, mon::points(g, false), 1, {990.0f, 500.0f, 100.0f});
  CHECK(n.segment == 2 && std::fabs(n.off - 10.0f) < 0.01f);
  // Not back to an earlier segment once past it.
  CHECK(mon::locate(g, mon::points(g, false), 2, {400.0f, 0.0f, 100.0f}).segment == 2);
  // From anywhere, on the route and the lost-link route both.
  CHECK(mon::nearest(g, mon::points(g, true), {500.0f, 990.0f, 100.0f}).segment == 4);
  CHECK(mon::nearest(g, mon::points(g, false), {500.0f, 990.0f, 100.0f}).segment == 2);
  CHECK(mon::locate(g, 1, 1, {}).segment == 0);  // One point is no path.
  // The floor: the leg's minimum safe altitude, but no higher than the route flies there.
  CHECK(mon::floor_of(g, 1) == 30.0f && mon::floor_of(g, 2) == 80.0f && mon::floor_of(g, 4) == 50.0f);
}

void terrain_floor() {
  const float floor = 80.0f;
  // Over the floor, or under it by less than the tolerance: no trip.
  CHECK(!mon::terrain(floor, {0, 0, 100.0f}, {}, 4.0f).trip);
  CHECK(!mon::terrain(floor, {0, 0, 76.0f}, {}, 4.0f).trip);
  // Under it: a trip, by how much.
  const auto low = mon::terrain(floor, {0, 0, 70.0f}, {}, 4.0f);
  CHECK(low.trip && low.below == 10.0f);
  // Over it, but sinking faster than a climb could stop above it: 20 m/s down loses 50 m at 4 m/s².
  CHECK(mon::terrain(floor, {0, 0, 110.0f}, {0, 0, -20.0f}, 4.0f).trip);
  // Sinking slowly, or climbing, at the same height: no trip.
  CHECK(!mon::terrain(floor, {0, 0, 110.0f}, {0, 0, -5.0f}, 4.0f).trip);
  CHECK(!mon::terrain(floor, {0, 0, 110.0f}, {0, 0, 20.0f}, 4.0f).trip);
}

void fences_and_their_windows() {
  GuardData g = route();
  add_square(g);
  const std::uint32_t now = kUnix;
  // Outside it, and going past it: no trip.
  CHECK(!mon::fences(g, now, {200.0f, 50.0f, 150.0f}, {800.0f, 50.0f, 150.0f}).trip);
  // Inside it: a trip, negative by.
  const auto in = mon::fences(g, now, {500.0f, 300.0f, 150.0f}, {500.0f, 300.0f, 150.0f});
  CHECK(in.trip && in.index == 0 && std::fabs(in.by + 100.0f) < 0.01f);
  // Outside, but going into it: a trip, by its distance.
  const auto ahead = mon::fences(g, now, {250.0f, 250.0f, 150.0f}, {350.0f, 250.0f, 150.0f});
  CHECK(ahead.trip && std::fabs(ahead.by - 50.0f) < 0.01f);
  // Both ends outside, the way between across it.
  CHECK(mon::fences(g, now, {250.0f, 250.0f, 150.0f}, {750.0f, 250.0f, 150.0f}).trip);
  // Under its floor or over its ceiling: no trip.
  CHECK(!mon::fences(g, now, {500.0f, 300.0f, 50.0f}, {500.0f, 300.0f, 50.0f}).trip);
  CHECK(!mon::fences(g, now, {500.0f, 300.0f, 950.0f}, {500.0f, 300.0f, 950.0f}).trip);
  // Climbing into it from under its floor.
  CHECK(mon::fences(g, now, {500.0f, 300.0f, 80.0f}, {500.0f, 300.0f, 120.0f}).trip);

  // In force only in its window, told from the node's clock.
  g.fence[0].flags |= fence::kWindow;
  g.fence[0].start = kUnix + 60;
  g.fence[0].end = kUnix + 120;
  const Vec3 inside{500.0f, 300.0f, 150.0f};
  CHECK(!mon::fences(g, mon::unix_now(g, 2000), inside, inside).trip);
  CHECK(!mon::fences(g, mon::unix_now(g, 61000), inside, inside).trip);
  CHECK(mon::unix_now(g, 62000) == kUnix + 60);
  CHECK(mon::fences(g, mon::unix_now(g, 62000), inside, inside).trip);
  CHECK(!mon::fences(g, mon::unix_now(g, 122000), inside, inside).trip);

  // A circle.
  GuardData c = route();
  c.fences = 1;
  c.fence[0] = {1, 0, FenceKind::KeepOut, 0, 0, 0, 0.0f, 0.0f, 0, 0, 500.0f, 500.0f, 100.0f};
  CHECK(mon::fences(c, now, {500.0f, 450.0f, 50.0f}, {500.0f, 450.0f, 50.0f}).trip);
  CHECK(!mon::fences(c, now, {500.0f, 300.0f, 50.0f}, {700.0f, 300.0f, 50.0f}).trip);
  CHECK(mon::fences(c, now, {300.0f, 500.0f, 50.0f}, {700.0f, 500.0f, 50.0f}).trip);  // Across it.

  // A keep-in: inside is fine; outside, leaving, or above its ceiling trips.
  GuardData k = route();
  add_square(k, FenceKind::KeepIn);
  CHECK(!mon::fences(k, now, {500.0f, 250.0f, 150.0f}, {550.0f, 250.0f, 150.0f}).trip);
  const auto out = mon::fences(k, now, {800.0f, 250.0f, 150.0f}, {800.0f, 250.0f, 150.0f});
  CHECK(out.trip && std::fabs(out.by + 100.0f) < 0.01f);
  CHECK(mon::fences(k, now, {650.0f, 250.0f, 150.0f}, {750.0f, 250.0f, 150.0f}).trip);
  CHECK(mon::fences(k, now, {500.0f, 250.0f, 950.0f}, {500.0f, 250.0f, 950.0f}).trip);
}

void fuel_to_site() {
  GuardData g = route();
  g.sites = 2;
  // Home: 10 % from 1 km away, 6 %/km. An airfield 3 km east: 20 % from 2 km, 5 %/km.
  g.site[0] = {1, 0, SiteKind::Home, {0.0f, 0.0f, 0.0f}, 10.0f, 1000.0f, 6.0f};
  g.site[1] = {1, 1, SiteKind::Airfield, {3000.0f, 0.0f, 0.0f}, 20.0f, 2000.0f, 5.0f};
  CHECK(std::fabs(mon::need(g.site[0], {2000.0f, 0.0f, 100.0f}) - 16.0f) < 1e-4f);
  CHECK(mon::need(g.site[0], {0.0f, 0.0f, 100.0f}) == 4.0f);
  CHECK(mon::need(g.site[0], {10.0f, 0.0f, 100.0f}) >= 0.0f);
  // 2 km east with 30 %: home needs 16, the airfield 15; the airfield has most in hand.
  const auto ok = mon::fuel(g, {2000.0f, 0.0f, 100.0f}, 30.0f);
  CHECK(ok.any && !ok.trip && ok.best == 1 && std::fabs(ok.margin - 10.0f) < 1e-4f);
  // With 18 %, nowhere is left with its 5 % reserve.
  const auto short_ = mon::fuel(g, {2000.0f, 0.0f, 100.0f}, 18.0f);
  CHECK(short_.trip && short_.best == 1 && std::fabs(short_.margin + 2.0f) < 1e-4f);
  // No sites, no verdict.
  CHECK(!mon::fuel(route(), {}, 1.0f).any);
}

void conformance() {
  mon::Conformance c;
  // On the route, or off it but not for long: no trip.
  CHECK(!c.update(100.0f, 0));
  CHECK(!c.update(200.0f, 1000));
  CHECK(!c.update(200.0f, 10000));
  CHECK(!c.update(100.0f, 10500));  // Back on: the clock starts again.
  CHECK(!c.update(200.0f, 11000));
  CHECK(!c.update(200.0f, 21000));
  CHECK(c.update(200.0f, 21020));  // Off for longer than 10 s.
  c.reset();
  CHECK(!c.update(200.0f, 21040));
}

}  // namespace

int main() {
  where_on_the_route();
  terrain_floor();
  fences_and_their_windows();
  fuel_to_site();
  conformance();
  return c2::test::finish("monitor");
}
