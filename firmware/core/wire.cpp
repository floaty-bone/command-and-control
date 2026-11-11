#include "wire.hpp"

#include <bit>
#include <cmath>
#include <cstring>

namespace c2::wire {
namespace {

constexpr std::size_t kHeader = 8;
constexpr std::size_t kCrc = 4;
// The largest raw frame (header + body + CRC). COBS adds one byte per 254 and the delimiter one more.
constexpr std::size_t kMaxRaw = kMaxFrame - 2;

constexpr std::array<std::uint32_t, 256> make_crc_table() {
  std::array<std::uint32_t, 256> table{};
  for (std::uint32_t i = 0; i < 256; ++i) {
    std::uint32_t c = i;
    for (int k = 0; k < 8; ++k) c = (c & 1u) ? (0xEDB88320u ^ (c >> 1)) : (c >> 1);
    table[i] = c;
  }
  return table;
}
constexpr auto kCrcTable = make_crc_table();

// Writes little-endian fields into a fixed buffer.
class Writer {
 public:
  explicit Writer(std::span<std::uint8_t> out) : out_(out) {}
  void u8(std::uint8_t v) { out_[n_++] = v; }
  void u16(std::uint16_t v) {
    u8(static_cast<std::uint8_t>(v));
    u8(static_cast<std::uint8_t>(v >> 8));
  }
  void u32(std::uint32_t v) {
    u16(static_cast<std::uint16_t>(v));
    u16(static_cast<std::uint16_t>(v >> 16));
  }
  void f32(float v) { u32(std::bit_cast<std::uint32_t>(v)); }
  void vec3(const Vec3& v) {
    f32(v.e);
    f32(v.n);
    f32(v.u);
  }
  void name(const Name& s) {
    for (const char c : s) u8(static_cast<std::uint8_t>(c));
  }
  std::size_t size() const { return n_; }

 private:
  std::span<std::uint8_t> out_;
  std::size_t n_ = 0;
};

// Reads little-endian fields, remembering whether any of them was invalid.
class Parser {
 public:
  explicit Parser(std::span<const std::uint8_t> in) : in_(in) {}
  std::uint8_t u8() { return in_[n_++]; }
  std::uint16_t u16() {
    const std::uint16_t lo = u8();
    return static_cast<std::uint16_t>(lo | (u8() << 8));
  }
  std::uint32_t u32() {
    const std::uint32_t lo = u16();
    return lo | (static_cast<std::uint32_t>(u16()) << 16);
  }
  float f32() {
    const float v = std::bit_cast<float>(u32());
    if (!std::isfinite(v)) bad_ = true;
    return v;
  }
  Vec3 vec3() {
    const float e = f32();
    const float n = f32();
    return {e, n, f32()};
  }
  Mode mode() {
    const std::uint8_t v = u8();
    if (v > static_cast<std::uint8_t>(Mode::Velocity)) bad_ = true;
    return static_cast<Mode>(v);
  }
  Contingency contingency() {
    const std::uint8_t v = u8();
    if (v > static_cast<std::uint8_t>(Contingency::Route)) bad_ = true;
    return static_cast<Contingency>(v);
  }
  // Printable ASCII, then zeros to the end.
  Name name() {
    Name s{};
    bool ended = false;
    for (char& c : s) {
      const std::uint8_t v = u8();
      ended = ended || v == 0;
      if (ended ? v != 0 : v < 0x20 || v > 0x7E) bad_ = true;
      c = static_cast<char>(v);
    }
    return s;
  }
  // A one-byte enum whose values run from lo to hi.
  template <typename E>
  E one_of(std::uint8_t lo, std::uint8_t hi) {
    const std::uint8_t v = u8();
    if (v < lo || v > hi) bad_ = true;
    return static_cast<E>(v);
  }
  void reject() { bad_ = true; }
  bool bad() const { return bad_; }

 private:
  std::span<const std::uint8_t> in_;
  std::size_t n_ = 0;
  bool bad_ = false;
};

constexpr std::optional<std::size_t> body_size(std::uint8_t type) {
  switch (static_cast<Type>(type)) {
    case Type::Heartbeat: return 4;
    case Type::Setpoint: return 35;
    case Type::ArmContingency: return 1;
    case Type::Resume: return 0;
    case Type::State: return 40;
    case Type::Health: return 16;
    case Type::ControllerReport: return 29;
    case Type::Identity: return 32;
    case Type::GuardBegin: return 22;
    case Type::GuardLeg: return 26;
    case Type::GuardFence: return 37;
    case Type::GuardVertices: return 46;
    case Type::GuardSite: return 30;
    case Type::GuardEnd: return 4;
    case Type::GuardStatus: return 13;
    case Type::GuardTrip: return 25;
  }
  return std::nullopt;
}

struct BodyWriter {
  Writer& w;
  Type operator()(const Heartbeat& m) const {
    w.u32(m.node_ms);
    return Type::Heartbeat;
  }
  Type operator()(const Setpoint& m) const {
    w.u8(static_cast<std::uint8_t>(m.mode));
    w.vec3(m.position);
    w.vec3(m.velocity);
    w.f32(m.heading_deg);
    w.f32(m.speed_limit);
    w.u16(m.valid_for_ms);
    return Type::Setpoint;
  }
  Type operator()(const ArmContingency& m) const {
    w.u8(static_cast<std::uint8_t>(m.action));
    return Type::ArmContingency;
  }
  Type operator()(const Resume&) const { return Type::Resume; }
  Type operator()(const State& m) const {
    w.u8(static_cast<std::uint8_t>(m.mode));
    w.u8(static_cast<std::uint8_t>(m.contingency));
    w.u8(static_cast<std::uint8_t>(m.armed));
    w.vec3(m.position);
    w.vec3(m.velocity);
    w.f32(m.heading_deg);
    w.u8(m.battery_pct);
    w.u32(m.last_seq);
    w.u32(m.uptime_ms);
    return Type::State;
  }
  Type operator()(const Health& m) const {
    w.u32(m.faults);
    w.u16(m.bad_frame);
    w.u16(m.bad_version);
    w.u16(m.out_of_sequence);
    w.u16(m.out_of_envelope);
    w.u16(m.solve_us_max);
    w.u16(m.overruns);
    return Type::Health;
  }
  Type operator()(const ControllerReport& m) const {
    w.u32(m.uptime_ms);
    w.u16(m.solve_us_max);
    w.u16(m.iterations);
    w.f32(m.residual);
    w.u8(m.flags);
    for (const float c : m.channels) w.f32(c);
    return Type::ControllerReport;
  }
  Type operator()(const Identity& m) const {
    w.name(m.vehicle);
    w.name(m.board);
    return Type::Identity;
  }
  Type operator()(const GuardBegin& m) const {
    w.u32(m.id);
    w.u32(m.unix_s);
    w.u32(m.node_ms);
    w.u8(m.legs);
    w.u8(m.lost_legs);
    w.u8(m.fences);
    w.u8(m.vertices);
    w.u8(m.sites);
    w.u8(static_cast<std::uint8_t>(m.lost_kind));
    w.f32(m.reserve_pct);
    return Type::GuardBegin;
  }
  Type operator()(const GuardLeg& m) const {
    w.u32(m.id);
    w.u8(static_cast<std::uint8_t>(m.route));
    w.u8(m.index);
    w.vec3(m.end);
    w.f32(m.airspeed);
    w.f32(m.min_safe);
    return Type::GuardLeg;
  }
  Type operator()(const GuardFence& m) const {
    w.u32(m.id);
    w.u8(m.index);
    w.u8(static_cast<std::uint8_t>(m.kind));
    w.u8(m.flags);
    w.u8(m.first);
    w.u8(m.vertices);
    w.f32(m.floor);
    w.f32(m.ceiling);
    w.u32(m.start);
    w.u32(m.end);
    w.f32(m.center_e);
    w.f32(m.center_n);
    w.f32(m.radius);
    return Type::GuardFence;
  }
  Type operator()(const GuardVertices& m) const {
    w.u32(m.id);
    w.u8(m.first);
    w.u8(m.count);
    for (const auto& p : m.points) {
      w.f32(p[0]);
      w.f32(p[1]);
    }
    return Type::GuardVertices;
  }
  Type operator()(const GuardSite& m) const {
    w.u32(m.id);
    w.u8(m.index);
    w.u8(static_cast<std::uint8_t>(m.kind));
    w.vec3(m.position);
    w.f32(m.fuel_pct);
    w.f32(m.distance_m);
    w.f32(m.pct_per_km);
    return Type::GuardSite;
  }
  Type operator()(const GuardEnd& m) const {
    w.u32(m.id);
    return Type::GuardEnd;
  }
  Type operator()(const GuardStatus& m) const {
    w.u32(m.held);
    w.u8(m.legs);
    w.u8(m.lost_legs);
    w.u8(m.fences);
    w.u8(m.sites);
    w.u32(m.refused);
    w.u8(static_cast<std::uint8_t>(m.why));
    return Type::GuardStatus;
  }
  Type operator()(const GuardTrip& m) const {
    w.u16(m.trip);
    w.u8(static_cast<std::uint8_t>(m.monitor));
    w.u8(static_cast<std::uint8_t>(m.recovery));
    w.u8(m.index);
    w.u32(m.upload);
    w.vec3(m.position);
    w.f32(m.by);
    return Type::GuardTrip;
  }
};

Message parse_body(Type type, Parser& p) {
  switch (type) {
    case Type::Heartbeat: return Heartbeat{p.u32()};
    case Type::Setpoint: {
      Setpoint m{};
      m.mode = p.mode();
      m.position = p.vec3();
      m.velocity = p.vec3();
      m.heading_deg = p.f32();
      m.speed_limit = p.f32();
      m.valid_for_ms = p.u16();
      return m;
    }
    case Type::ArmContingency: {
      const ArmContingency m{p.contingency()};
      // Never none, and never the route: that one is the MCU's own, flown only when it holds a route.
      if (m.action == Contingency::None || m.action == Contingency::Route) p.reject();
      return m;
    }
    case Type::Resume: return Resume{};
    case Type::State: {
      State m{};
      m.mode = p.mode();
      m.contingency = p.contingency();
      m.armed = p.contingency();
      if (m.armed == Contingency::Route) p.reject();
      m.position = p.vec3();
      m.velocity = p.vec3();
      m.heading_deg = p.f32();
      m.battery_pct = p.u8();
      m.last_seq = p.u32();
      m.uptime_ms = p.u32();
      return m;
    }
    case Type::Health: {
      Health m{};
      m.faults = p.u32();
      m.bad_frame = p.u16();
      m.bad_version = p.u16();
      m.out_of_sequence = p.u16();
      m.out_of_envelope = p.u16();
      m.solve_us_max = p.u16();
      m.overruns = p.u16();
      return m;
    }
    case Type::ControllerReport: {
      ControllerReport m{};
      m.uptime_ms = p.u32();
      m.solve_us_max = p.u16();
      m.iterations = p.u16();
      m.residual = p.f32();
      m.flags = p.u8();
      for (float& c : m.channels) c = p.f32();
      if (m.flags > (report::kConverged | report::kSaturated | report::kFellBack)) p.reject();
      return m;
    }
    case Type::Identity: return Identity{p.name(), p.name()};
    case Type::GuardBegin: {
      GuardBegin m{};
      m.id = p.u32();
      m.unix_s = p.u32();
      m.node_ms = p.u32();
      m.legs = p.u8();
      m.lost_legs = p.u8();
      m.fences = p.u8();
      m.vertices = p.u8();
      m.sites = p.u8();
      m.lost_kind = p.one_of<LostKind>(0, 2);
      m.reserve_pct = p.f32();
      if (m.id == 0) p.reject();
      return m;
    }
    case Type::GuardLeg: {
      GuardLeg m{};
      m.id = p.u32();
      m.route = p.one_of<LegRoute>(0, 1);
      m.index = p.u8();
      m.end = p.vec3();
      m.airspeed = p.f32();
      m.min_safe = p.f32();
      return m;
    }
    case Type::GuardFence: {
      GuardFence m{};
      m.id = p.u32();
      m.index = p.u8();
      m.kind = p.one_of<FenceKind>(1, 2);
      m.flags = p.u8();
      m.first = p.u8();
      m.vertices = p.u8();
      m.floor = p.f32();
      m.ceiling = p.f32();
      m.start = p.u32();
      m.end = p.u32();
      m.center_e = p.f32();
      m.center_n = p.f32();
      m.radius = p.f32();
      if (m.flags > (fence::kFloor | fence::kCeiling | fence::kWindow)) p.reject();
      return m;
    }
    case Type::GuardVertices: {
      GuardVertices m{};
      m.id = p.u32();
      m.first = p.u8();
      m.count = p.u8();
      for (auto& v : m.points) {
        v[0] = p.f32();
        v[1] = p.f32();
      }
      if (m.count == 0 || m.count > guard::kVerticesPerFrame) p.reject();
      return m;
    }
    case Type::GuardSite: {
      GuardSite m{};
      m.id = p.u32();
      m.index = p.u8();
      m.kind = p.one_of<SiteKind>(0, 2);
      m.position = p.vec3();
      m.fuel_pct = p.f32();
      m.distance_m = p.f32();
      m.pct_per_km = p.f32();
      return m;
    }
    case Type::GuardEnd: return GuardEnd{p.u32()};
    case Type::GuardStatus: {
      GuardStatus m{};
      m.held = p.u32();
      m.legs = p.u8();
      m.lost_legs = p.u8();
      m.fences = p.u8();
      m.sites = p.u8();
      m.refused = p.u32();
      m.why = p.one_of<GuardWhy>(0, 3);
      return m;
    }
    case Type::GuardTrip: {
      GuardTrip m{};
      m.trip = p.u16();
      m.monitor = p.one_of<Monitor>(1, 4);
      m.recovery = p.one_of<Recovery>(0, 4);
      m.index = p.u8();
      m.upload = p.u32();
      m.position = p.vec3();
      m.by = p.f32();
      return m;
    }
  }
  return Resume{};  // Unreachable: the type was checked against body_size.
}

// COBS: replaces every zero so the only zero on the link is the delimiter.
std::size_t cobs_encode(std::span<const std::uint8_t> in, std::span<std::uint8_t> out) {
  std::size_t code_at = 0;
  std::size_t n = 1;
  std::uint8_t code = 1;
  for (const std::uint8_t b : in) {
    if (b != 0) {
      out[n++] = b;
      ++code;
    }
    if (b == 0 || code == 0xFF) {
      out[code_at] = code;
      code_at = n++;
      code = 1;
    }
  }
  out[code_at] = code;
  return n;
}

std::optional<std::size_t> cobs_decode(std::span<const std::uint8_t> in, std::span<std::uint8_t> out) {
  std::size_t i = 0;
  std::size_t n = 0;
  while (i < in.size()) {
    const std::uint8_t code = in[i++];
    if (code == 0 || i + code - 1 > in.size()) return std::nullopt;
    for (std::uint8_t k = 1; k < code; ++k) {
      if (in[i] == 0 || n == out.size()) return std::nullopt;
      out[n++] = in[i++];
    }
    if (code != 0xFF && i < in.size()) {
      if (n == out.size()) return std::nullopt;
      out[n++] = 0;
    }
  }
  return n;
}

}  // namespace

std::uint32_t crc32(std::span<const std::uint8_t> bytes) {
  std::uint32_t c = 0xFFFFFFFFu;
  for (const std::uint8_t b : bytes) c = kCrcTable[(c ^ b) & 0xFFu] ^ (c >> 8);
  return c ^ 0xFFFFFFFFu;
}

std::size_t encode(const Frame& frame, std::span<std::uint8_t, kMaxFrame> out) {
  std::array<std::uint8_t, kMaxRaw> raw{};
  Writer w{raw};
  w.u8(kVersion);
  w.u8(0);  // The type, filled in once the body says what it is.
  w.u16(frame.session);
  w.u32(frame.seq);
  raw[1] = static_cast<std::uint8_t>(std::visit(BodyWriter{w}, frame.message));
  w.u32(crc32(std::span{raw}.first(w.size())));
  const std::size_t n = cobs_encode(std::span{raw}.first(w.size()), out);
  out[n] = 0;
  return n + 1;
}

Decoded decode(std::span<const std::uint8_t> bytes) {
  std::array<std::uint8_t, kMaxFrame> raw{};
  const auto n = cobs_decode(bytes, raw);
  if (!n) return {Error::Cobs, {}};
  if (*n < kHeader + kCrc || *n > kMaxRaw) return {Error::Length, {}};

  const auto body = std::span{raw}.first(*n - kCrc);
  Parser crc{std::span{raw}.subspan(*n - kCrc, kCrc)};
  if (crc.u32() != crc32(body)) return {Error::Crc, {}};

  Parser p{body};
  if (p.u8() != kVersion) return {Error::Version, {}};
  const std::uint8_t type = p.u8();
  const auto size = body_size(type);
  if (!size) return {Error::Type, {}};
  if (body.size() != kHeader + *size) return {Error::Length, {}};

  Frame frame{};
  frame.session = p.u16();
  frame.seq = p.u32();
  frame.message = parse_body(static_cast<Type>(type), p);
  if (p.bad()) return {Error::Field, {}};
  return {std::nullopt, frame};
}

std::optional<Decoded> Reader::push(std::uint8_t byte) {
  if (byte != 0) {
    if (len_ == buf_.size()) {
      overflow_ = true;
    } else {
      buf_[len_++] = byte;
    }
    return std::nullopt;
  }
  const std::size_t len = len_;
  const bool overflow = overflow_;
  len_ = 0;
  overflow_ = false;
  if (overflow) return Decoded{Error::Length, {}};
  if (len == 0) return std::nullopt;  // Back-to-back delimiters: an idle line, not a frame.
  return decode(std::span{buf_}.first(len));
}

}  // namespace c2::wire
