// The shared MPC flying the simulated vehicle at the 20-knot size: steps, braking from full speed, the envelope's
// ceiling, and its cost.
#include <algorithm>
#include <chrono>
#include <cstdio>

#include "autopilot.hpp"
#include "mpc.hpp"
#include "pid.hpp"
#include "plant.hpp"
#include "test.hpp"
#include "vec.hpp"

using namespace c2;
using namespace c2::wire;

namespace {

struct Flight {
  float top_speed = 0.0f;
  float top_accel = 0.0f;  // Commanded.
  float overshoot = 0.0f;  // Furthest past the target along the way in, m.
  float max_up = -1e9f;
  Vec3 end{};
  double solve_us_mean = 0.0;
  double solve_us_max = 0.0;
  int unconverged = 0;
};

// Flies from start to target for seconds, with the MPC or (for comparison) the proportional controller.
Flight fly(Vec3 start, const Target& target, float seconds, bool use_mpc = true, Envelope env = {}) {
  Plant plant(start, 80.0f, 7);
  Mpc<20> controller(env, Model{}, MpcTuning{});
  int unconverged_run = 0;
  Flight f;
  const Vec3 way = target.position - start;
  const float way_len = norm(way);
  const int cycles = static_cast<int>(seconds * 50.0f);
  double total_us = 0.0;
  for (int i = 0; i < cycles; ++i) {
    const Measured m = plant.measure();
    const auto t0 = std::chrono::steady_clock::now();
    const Vec3 a = use_mpc ? controller.step(target, m) : proportional(target, m, env);
    const double us = std::chrono::duration<double, std::micro>(std::chrono::steady_clock::now() - t0).count();
    total_us += us;
    f.solve_us_max = std::max(f.solve_us_max, us);
    unconverged_run = controller.stats().converged ? 0 : unconverged_run + 1;
    f.unconverged += use_mpc && unconverged_run >= 25 ? 1 : 0;
    plant.step(a, 0.02f);
    f.top_speed = std::max(f.top_speed, norm(plant.velocity()));
    f.top_accel = std::max(f.top_accel, norm(a));
    f.max_up = std::max(f.max_up, plant.position().u);
    if (!target.follow_velocity && way_len > 0.0f) {
      const Vec3 d = plant.position() - start;
      const float along = (d.e * way.e + d.n * way.n + d.u * way.u) / way_len;
      f.overshoot = std::max(f.overshoot, along - way_len);
    }
  }
  f.end = plant.position();
  f.solve_us_mean = total_us / cycles;
  return f;
}

Target go_to(Vec3 p, float speed) { return {p, {}, false, speed}; }

}  // namespace

int main() {
  const Envelope env{};

  // A 100 m step: there, without passing the speed limit, never commanding more than the envelope allows.
  const Flight step = fly({0, 0, 30}, go_to({100, 0, 30}, 15.0f), 25.0f);
  std::printf("step 100 m at 15 m/s: top %.2f m/s, overshoot %.2f m, end %.2f m off\n", step.top_speed,
              step.overshoot, norm(step.end - Vec3{100, 0, 30}));
  CHECK(step.top_speed < 15.0f * 1.03f);
  CHECK(step.top_accel <= env.max_accel + 1e-3f);
  CHECK(step.overshoot < 0.5f);
  CHECK(norm(step.end - Vec3{100, 0, 30}) < 0.5f);

  // Home from 300 m at full speed and climbing: where the proportional controller overshot by ~17 m (step 2).
  const Target home = go_to({0, 0, 60}, env.max_speed);
  const Flight mpc = fly({300, 0, 30}, home, 40.0f);
  const Flight pd = fly({300, 0, 30}, home, 40.0f, false);
  std::printf("home from 300 m at 20 m/s: overshoot MPC %.2f m, proportional %.2f m; top %.2f m/s\n", mpc.overshoot,
              pd.overshoot, mpc.top_speed);
  CHECK(mpc.overshoot < 1.0f);
  CHECK(pd.overshoot > 5.0f);  // The comparison still means something.
  CHECK(mpc.top_speed < env.max_speed * 1.03f);
  CHECK(norm(mpc.end - Vec3{0, 0, 60}) < 0.5f);

  // A diagonal move shares the limits between the axes: the 3D speed stays within the limit.
  const Flight diagonal = fly({0, 0, 30}, go_to({150, 150, 80}, 12.0f), 40.0f);
  std::printf("diagonal at 12 m/s: top %.2f m/s, overshoot %.2f m\n", diagonal.top_speed, diagonal.overshoot);
  CHECK(diagonal.top_speed < 12.0f * 1.05f);
  CHECK(diagonal.overshoot < 1.0f);
  CHECK(norm(diagonal.end - Vec3{150, 150, 80}) < 0.5f);

  // Climbing at 5 m/s under a 100 m ceiling stops under it: a few metres short, which is the safe side.
  Envelope low = env;
  low.max_alt = 100.0f;
  const Flight climb = fly({0, 0, 30}, {{}, {0, 0, 5}, true, 5.0f}, 40.0f, true, low);
  std::printf("climb at 5 m/s under 100 m: highest %.2f m, end %.2f m\n", climb.max_up, climb.end.u);
  CHECK(climb.max_up < 100.5f);
  CHECK(climb.end.u > 95.0f);

  // Velocity mode holds the velocity.
  Plant cruise_plant({0, 0, 50}, 80.0f, 3);
  Mpc<20> cruise(env, Model{}, MpcTuning{});
  for (int i = 0; i < 500; ++i) cruise_plant.step(cruise.step({{}, {8, -3, 0}, true, 10.0f}, cruise_plant.measure()), 0.02f);
  CHECK(norm(cruise_plant.velocity() - Vec3{8, -3, 0}) < 0.3f);

  std::printf("solve time on this PC: mean %.1f us, max %.1f us; unconverged-for-0.5s cycles %d; MPC state %zu bytes, "
              "whole autopilot %zu bytes\n",
              mpc.solve_us_mean, mpc.solve_us_max, mpc.unconverged, sizeof(Mpc<20>), sizeof(Autopilot));
  CHECK(mpc.unconverged == 0 && step.unconverged == 0 && diagonal.unconverged == 0);

  return c2::test::finish("mpc");
}
