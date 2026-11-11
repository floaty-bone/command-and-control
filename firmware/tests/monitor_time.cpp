// The monitors' worst-case time (ROUTE_PLANNING_PLAN step 7.2): the autopilot's own pass over them, timed by the
// autopilot as it times the controller, on the largest upload the MCU takes (48 legs, 24 lost-link legs, 16 fences
// with all 128 vertices, every one in force, 3 sites), flying it alone so the lost-link route is guarded too, with
// a new upload arriving (the vehicle found on it afresh) and fuel due in the same cycle.
//
// Under QEMU (boards/qemu-m7: the H743's Cortex-M7 and its flags, `-icount shift=0`, one instruction a nanosecond)
// the clock is SysTick on the emulated 25 MHz: a tick is 40 instructions. On this PC it is microseconds.
#include <algorithm>
#include <chrono>
#include <cmath>
#include <cstdio>
#include <vector>

#include "autopilot.hpp"
#include "pid.hpp"
#include "plant.hpp"
#include "test.hpp"

using namespace c2;
using namespace c2::wire;

namespace {

#if defined(__arm__)
constexpr const char* kUnit = "SysTick ticks (40 instructions each)";
std::uint32_t clock_now() {
  auto* const csr = reinterpret_cast<volatile std::uint32_t*>(0xE000E010u);
  auto* const rvr = reinterpret_cast<volatile std::uint32_t*>(0xE000E014u);
  auto* const cvr = reinterpret_cast<volatile std::uint32_t*>(0xE000E018u);
  static bool started = false;
  static std::uint32_t last = 0, total = 0;
  if (!started) {
    *rvr = 0xFFFFFFu;
    *cvr = 0;
    *csr = 5u;  // On, from the processor clock, no interrupt.
    started = true;
    last = *cvr;
  }
  const std::uint32_t now = *cvr;
  total += (last - now) & 0xFFFFFFu;  // It counts down, 24 bits.
  last = now;
  return total;
}
#else
constexpr const char* kUnit = "us";
std::uint32_t clock_now() {
  static const auto start = std::chrono::steady_clock::now();
  return static_cast<std::uint32_t>(
      std::chrono::duration_cast<std::chrono::microseconds>(std::chrono::steady_clock::now() - start).count());
}
#endif

struct Null final : Link {
  void write(std::span<const std::uint8_t>) override {}
};

std::vector<Message> largest(std::uint32_t id) {
  std::vector<Message> out;
  out.push_back(GuardBegin{id, 1794268800u, 0, guard::kMaxLegs, guard::kMaxLostLegs, guard::kMaxFences,
                           guard::kMaxVertices, guard::kMaxSites, LostKind::LostLink, 5.0f});
  // A zigzag east, 50 m each way, then back west north of it.
  for (std::uint8_t i = 0; i < guard::kMaxLegs; ++i) {
    const float e = 60.0f * static_cast<float>(i), n = static_cast<float>(i % 2) * 50.0f;
    out.push_back(GuardLeg{id, LegRoute::Main, i, {e, n, 100.0f}, 15.0f, 40.0f});
  }
  for (std::uint8_t i = 0; i < guard::kMaxLostLegs; ++i) {
    const float e = 60.0f * static_cast<float>(guard::kMaxLegs - 1) - 120.0f * static_cast<float>(i);
    out.push_back(GuardLeg{id, LegRoute::Lost, i, {e, 300.0f + static_cast<float>(i % 2) * 50.0f, 100.0f}, 15.0f, 40.0f});
  }
  // Sixteen octagons, 8 vertices each, in a row 2 km north: all in force, none tripped.
  std::vector<std::array<float, 2>> v;
  for (std::uint8_t f = 0; f < guard::kMaxFences; ++f) {
    const float ce = 200.0f * static_cast<float>(f), cn = 2000.0f, r = 80.0f;
    for (int k = 0; k < 8; ++k) {
      const float a = 0.785398f * static_cast<float>(k);
      v.push_back({ce + r * std::cos(a), cn + r * std::sin(a)});
    }
    out.push_back(GuardFence{id, f, FenceKind::KeepOut, fence::kFloor | fence::kCeiling | fence::kWindow,
                             static_cast<std::uint8_t>(8u * f), 8, 0.0f, 900.0f, 1794268000u, 1794300000u, ce, cn, r});
  }
  for (std::size_t i = 0; i < v.size(); i += 5) {
    GuardVertices m{id, static_cast<std::uint8_t>(i), static_cast<std::uint8_t>(std::min<std::size_t>(5, v.size() - i)), {}};
    for (std::size_t k = 0; k < m.count; ++k) m.points[k] = v[i + k];
    out.push_back(m);
  }
  for (std::uint8_t s = 0; s < guard::kMaxSites; ++s) {
    out.push_back(GuardSite{id, s, SiteKind::Airfield, {-1000.0f * static_cast<float>(s), -500.0f, 0.0f}, 5.0f, 1000.0f, 1.0f});
  }
  out.push_back(GuardEnd{id});
  return out;
}

}  // namespace

int main() {
  Null link;
  Proportional controller{Envelope{}};
  Autopilot ap(Envelope{}, controller, {name("test"), name("qemu")}, 0x00AB, link, clock_now);
  Plant plant({100.0f, 20.0f, 100.0f}, 90);
  std::uint16_t seq = 0;
  std::uint32_t now = 0;
  const auto send = [&](const Message& m) {
    std::array<std::uint8_t, kMaxFrame> buf{};
    const std::size_t n = encode({0x1234, ++seq, m}, buf);
    for (std::size_t i = 0; i < n; ++i) ap.receive(buf[i], now);
  };
  const auto run = [&](std::uint32_t ms, bool heartbeat) {
    for (const std::uint32_t end = now + ms; now < end; now += Autopilot::kPeriodMs) {
      if (heartbeat && now % 100 == 0) send(Heartbeat{now});
      plant.step(ap.step(now, plant.measure()), Autopilot::kPeriodMs / 1000.0f);
    }
  };

  for (const auto& m : largest(1)) send(m);
  run(2000, true);
  run(2000, false);  // Silent: flying it alone, the lost-link route guarded too.
  CHECK(ap.contingency() == Contingency::Route && ap.guard().held().id == 1 && ap.trips() == 0);
  std::uint32_t worst = 0;
  for (std::uint32_t id = 2; id < 12; ++id) {
    // A new upload each second (found on afresh), fuel due each second.
    for (const auto& m : largest(id)) send(m);
    run(1000, false);
    worst = std::max(worst, ap.monitor_us_max());
  }
  CHECK(ap.trips() == 0 && worst > 0);
  std::printf("monitors, worst case in a cycle: %u %s\n", static_cast<unsigned>(worst), kUnit);
#if defined(__arm__)
  // One instruction a nanosecond: the H743 at 480 MHz takes instructions x cycles-per-instruction / 480 MHz. Held to
  // a millisecond of the 20 ms loop even at three cycles an instruction.
  const std::uint32_t instructions = worst * 40u;
  std::printf("  = %u instructions: %.0f us on the H743 at 480 MHz at one cycle each, %.0f at three\n",
              static_cast<unsigned>(instructions), instructions / 480.0, instructions * 3.0 / 480.0);
  CHECK(instructions * 3u / 480u < 1000u);
#endif
  return c2::test::finish("monitor-time");
}
