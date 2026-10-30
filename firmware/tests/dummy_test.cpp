// The dummy MPC: it flies exactly as the proportional controller does, and its cost grows with its size the way the
// real MPC's will: in time with the horizon and the iterations, in memory with the horizon and the states.
#include <chrono>
#include <cstdio>

#include "dummy.hpp"
#include "plant.hpp"
#include "test.hpp"
#include "vec.hpp"

using namespace c2;

namespace {

// The slowest of a few runs' mean step time, in microseconds: steady enough to compare two sizes.
template <typename C>
double step_us(C& controller) {
  Plant plant({0.0f, 0.0f, 30.0f}, 80.0f, 3);
  const Target to{{200.0f, 100.0f, 50.0f}, {}, false, 15.0f};
  double best = 1e9;
  for (int run = 0; run < 5; ++run) {
    const auto t0 = std::chrono::steady_clock::now();
    for (int i = 0; i < 200; ++i) plant.step(controller.step(to, plant.measure()), 0.02f);
    best = std::min(best, std::chrono::duration<double, std::micro>(std::chrono::steady_clock::now() - t0).count() / 200);
  }
  return best;
}

}  // namespace

int main() {
  const Envelope env{};

  // Same commands as the proportional controller, step for step.
  DummyMpc<20, 2, 1> dummy(env, 60);
  Plant a({0.0f, 0.0f, 30.0f}, 80.0f, 9), b({0.0f, 0.0f, 30.0f}, 80.0f, 9);
  const Target to{{150.0f, -50.0f, 60.0f}, {}, false, 12.0f};
  bool same = true;
  for (int i = 0; i < 500; ++i) {
    const Measured ma = a.measure(), mb = b.measure();
    const Vec3 da = dummy.step(to, ma), db = proportional(to, mb, env);
    same = same && da == db;
    a.step(da, 0.02f);
    b.step(db, 0.02f);
  }
  CHECK(same);
  CHECK(dummy.stats().iterations == 60 && dummy.stats().converged);

  // Operations: in proportion to the horizon and to the iterations, and more with more states and inputs.
  CHECK(admm_ops(40, 2, 1, 60) > 19 * admm_ops(20, 2, 1, 60) / 10);
  CHECK(admm_ops(20, 2, 1, 120) == 2 * admm_ops(20, 2, 1, 60));
  CHECK(admm_ops(20, 4, 2, 60) > 3 * admm_ops(20, 2, 1, 60));
  CHECK(3 * admm_ops(20, 13, 4, 40, 1) == admm_ops(20, 13, 4, 40));
  using Coupled = DummyMpc<20, 13, 4, 1>;
  CHECK(Coupled(env, 40).ops_per_step() == admm_ops(20, 13, 4, 40, 1));

  // Memory: in proportion to the horizon.
  CHECK(sizeof(DummyMpc<40, 2, 1>) > 19 * sizeof(DummyMpc<20, 2, 1>) / 10);

  // Time: a horizon twice as long takes clearly longer (loosely: this PC is busy with other things).
  DummyMpc<20, 2, 1> short_one(env, 60);
  DummyMpc<40, 2, 1> long_one(env, 60);
  const double t20 = step_us(short_one), t40 = step_us(long_one);
  std::printf("dummy step on this PC: 20 knots %.1f us, 40 knots %.1f us (%.2fx); %zu and %zu bytes\n", t20, t40,
              t40 / t20, sizeof(DummyMpc<20, 2, 1>), sizeof(DummyMpc<40, 2, 1>));
  CHECK(t40 > 1.4 * t20);

  return c2::test::finish("dummy");
}
