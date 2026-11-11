#include "guard.hpp"

#include <bit>
#include <variant>

namespace c2 {

using namespace wire;

std::optional<GuardStatus> Guard::take(const Message& message) {
  if (const auto* m = std::get_if<GuardBegin>(&message)) {
    // A new upload: whatever was half-received is dropped; the one held stays until this one is complete.
    staged_ = {};
    staged_.id = m->id;
    staged_.unix_s = m->unix_s;
    staged_.node_ms = m->node_ms;
    staged_.lost_kind = m->lost_kind;
    staged_.reserve_pct = m->reserve_pct;
    staged_.legs = m->legs;
    staged_.lost_legs = m->lost_legs;
    staged_.fences = m->fences;
    staged_.vertices = m->vertices;
    staged_.sites = m->sites;
    staging_ = true;
    too_large_ = m->legs > guard::kMaxLegs || m->lost_legs > guard::kMaxLostLegs || m->fences > guard::kMaxFences ||
                 m->vertices > guard::kMaxVertices || m->sites > guard::kMaxSites;
    inconsistent_ = false;
    seen_legs_ = {};
    seen_lost_ = {};
    seen_fences_ = {};
    seen_vertices_ = {};
    seen_sites_ = {};
    return std::nullopt;
  }
  if (const auto* m = std::get_if<GuardLeg>(&message)) {
    if (!staging_ || m->id != staged_.id || too_large_) return std::nullopt;
    if (m->route == LegRoute::Main && m->index < staged_.legs) {
      staged_.leg[m->index] = *m;
      seen_legs_.set(m->index);
    } else if (m->route == LegRoute::Lost && m->index < staged_.lost_legs) {
      staged_.lost[m->index] = *m;
      seen_lost_.set(m->index);
    } else {
      inconsistent_ = true;
    }
    return std::nullopt;
  }
  if (const auto* m = std::get_if<GuardFence>(&message)) {
    if (!staging_ || m->id != staged_.id || too_large_) return std::nullopt;
    const bool fits = m->index < staged_.fences && m->first + m->vertices <= staged_.vertices &&
                      (m->vertices == 0 || m->vertices >= 3);
    if (fits) {
      staged_.fence[m->index] = *m;
      seen_fences_.set(m->index);
    } else {
      inconsistent_ = true;
    }
    return std::nullopt;
  }
  if (const auto* m = std::get_if<GuardVertices>(&message)) {
    if (!staging_ || m->id != staged_.id || too_large_) return std::nullopt;
    if (m->first + m->count > staged_.vertices) {
      inconsistent_ = true;
      return std::nullopt;
    }
    for (std::size_t k = 0; k < m->count; ++k) {
      staged_.vertex[m->first + k] = m->points[k];
      seen_vertices_.set(m->first + k);
    }
    return std::nullopt;
  }
  if (const auto* m = std::get_if<GuardSite>(&message)) {
    if (!staging_ || m->id != staged_.id || too_large_) return std::nullopt;
    if (m->index < staged_.sites) {
      staged_.site[m->index] = *m;
      seen_sites_.set(m->index);
    } else {
      inconsistent_ = true;
    }
    return std::nullopt;
  }
  if (const auto* m = std::get_if<GuardEnd>(&message)) {
    if (!staging_ || m->id != staged_.id) return std::nullopt;
    staging_ = false;
    why_ = verdict();
    if (why_ == GuardWhy::None) {
      held_ = staged_;
      held_.print = route_print(held_);
    } else {
      refused_ = staged_.id;
    }
    return status();
  }
  return std::nullopt;
}

GuardWhy Guard::verdict() const {
  if (too_large_) return GuardWhy::TooLarge;
  if (inconsistent_) return GuardWhy::Inconsistent;
  const bool complete = seen_legs_.all(staged_.legs) && seen_lost_.all(staged_.lost_legs) &&
                        seen_fences_.all(staged_.fences) && seen_vertices_.all(staged_.vertices) &&
                        seen_sites_.all(staged_.sites);
  return complete ? GuardWhy::None : GuardWhy::Incomplete;
}

std::uint32_t route_print(const GuardData& g) {
  std::uint32_t h = 2166136261u;
  const auto mix = [&h](std::uint32_t v) {
    for (int i = 0; i < 4; ++i, v >>= 8) h = (h ^ (v & 0xFFu)) * 16777619u;
  };
  mix(g.legs);
  for (std::size_t i = 0; i < g.legs; ++i) {
    mix(std::bit_cast<std::uint32_t>(g.leg[i].end.e));
    mix(std::bit_cast<std::uint32_t>(g.leg[i].end.n));
    mix(std::bit_cast<std::uint32_t>(g.leg[i].end.u));
  }
  return h;
}

GuardStatus Guard::status() const {
  return {held_.id, held_.legs, held_.lost_legs, held_.fences, held_.sites, refused_, why_};
}

}  // namespace c2
