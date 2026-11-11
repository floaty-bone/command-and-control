// The route and its guard data, as the node uploads them (ROUTE_PLANNING_PLAN step 7.1): the route's legs, the
// lost-link route's, the fences along them and the best landing sites. An upload is taken whole or not at all, and
// the one held stays until a complete one replaces it, so the monitors (step 7.2) always guard something consistent,
// and keep guarding it when the companion goes silent. No terrain: each leg carries its minimum safe altitude.
#pragma once

#include <array>
#include <cstddef>
#include <cstdint>
#include <optional>

#include "wire.hpp"

namespace c2 {

// One upload. Everything in metres from home, as setpoints are.
struct GuardData {
  std::uint32_t id = 0;  // 0: nothing held.
  std::uint32_t unix_s = 0;
  std::uint32_t node_ms = 0;
  wire::LostKind lost_kind = wire::LostKind::None;
  float reserve_pct = 0.0f;
  std::uint8_t legs = 0;
  std::uint8_t lost_legs = 0;
  std::uint8_t fences = 0;
  std::uint8_t vertices = 0;
  std::uint8_t sites = 0;
  std::array<wire::GuardLeg, wire::guard::kMaxLegs> leg{};
  std::array<wire::GuardLeg, wire::guard::kMaxLostLegs> lost{};
  std::array<wire::GuardFence, wire::guard::kMaxFences> fence{};
  std::array<std::array<float, 2>, wire::guard::kMaxVertices> vertex{};  // East, north.
  std::array<wire::GuardSite, wire::guard::kMaxSites> site{};
  // The route's legs, hashed when held: another means the node planned the route again (step 7.2's recoveries end).
  std::uint32_t print = 0;
};

// FNV-1a over the route's legs (where each goes and how high): what changes when the route does.
std::uint32_t route_print(const GuardData& g);

class Guard {
 public:
  // One guard frame from the node. Returns the status to send back when it ended an upload.
  std::optional<wire::GuardStatus> take(const wire::Message& message);

  const GuardData& held() const { return held_; }
  wire::GuardStatus status() const;

 private:
  // Which of up to N parts have come in.
  template <std::size_t N>
  struct Seen {
    std::array<std::uint32_t, (N + 31) / 32> words{};
    void set(std::size_t i) { words[i / 32] |= 1u << (i % 32); }
    bool all(std::size_t count) const {
      for (std::size_t i = 0; i < count; ++i) {
        if ((words[i / 32] & (1u << (i % 32))) == 0) return false;
      }
      return true;
    }
  };

  wire::GuardWhy verdict() const;

  GuardData held_{};
  GuardData staged_{};
  bool staging_ = false;
  bool too_large_ = false;
  bool inconsistent_ = false;
  Seen<wire::guard::kMaxLegs> seen_legs_{};
  Seen<wire::guard::kMaxLostLegs> seen_lost_{};
  Seen<wire::guard::kMaxFences> seen_fences_{};
  Seen<wire::guard::kMaxVertices> seen_vertices_{};
  Seen<wire::guard::kMaxSites> seen_sites_{};
  std::uint32_t refused_ = 0;
  wire::GuardWhy why_ = wire::GuardWhy::None;
};

}  // namespace c2
