// The link between the node and the MCU: sixteen fixed messages, framed with COBS and a CRC-32.
// docs/reference/MCU_CONTRACT.md is the specification; node/c2-node/src/mcu/wire.rs is the other side.
#pragma once

#include <array>
#include <cstddef>
#include <cstdint>
#include <optional>
#include <span>
#include <variant>

namespace c2::wire {

inline constexpr std::uint8_t kVersion = 1;
// Header (8) + the largest body (GuardVertices, 46) + CRC (4), COBS-encoded, plus the delimiter: 60.
inline constexpr std::size_t kMaxFrame = 64;

enum class Type : std::uint8_t {
  Heartbeat = 0x01,
  Setpoint = 0x02,
  ArmContingency = 0x03,
  Resume = 0x04,
  GuardBegin = 0x05,
  GuardLeg = 0x06,
  GuardFence = 0x07,
  GuardVertices = 0x08,
  GuardSite = 0x09,
  GuardEnd = 0x0A,
  State = 0x81,
  Health = 0x82,
  ControllerReport = 0x83,
  Identity = 0x84,
  GuardStatus = 0x85,
  GuardTrip = 0x86,
};

enum class Mode : std::uint8_t { Hold = 0, Position = 1, Velocity = 2 };
// What the MCU flies on its own. Route (step 7.2) is never armed: with a route held, losing the node means flying
// the rest of it, then its lost-link route, then landing at that route's end; with none, the armed one is flown.
enum class Contingency : std::uint8_t { None = 0, Loiter = 1, Return = 2, Land = 3, Route = 4 };

// Local east-north-up metres (or metres per second) from home.
struct Vec3 {
  float e, n, u;
  bool operator==(const Vec3&) const = default;
};

// Node to MCU.
struct Heartbeat {
  std::uint32_t node_ms;  // The node's monotonic clock, for measuring the link.
  bool operator==(const Heartbeat&) const = default;
};
struct Setpoint {
  Mode mode;
  Vec3 position;
  Vec3 velocity;
  float heading_deg;  // Clockwise from north, [0, 360).
  float speed_limit;  // m/s.
  std::uint16_t valid_for_ms;
  bool operator==(const Setpoint&) const = default;
};
struct ArmContingency {
  Contingency action;  // Never None.
  bool operator==(const ArmContingency&) const = default;
};
struct Resume {
  bool operator==(const Resume&) const = default;
};

// The route and its guard data (ROUTE_PLANNING_PLAN step 7.1): one upload is a GuardBegin, its legs, fences, the
// fences' vertices and its landing sites in any order, then a GuardEnd. The MCU takes it whole or not at all.
namespace guard {
// The most one upload holds; the node fits its upload to them.
inline constexpr std::size_t kMaxLegs = 48;
inline constexpr std::size_t kMaxLostLegs = 24;
inline constexpr std::size_t kMaxFences = 16;
inline constexpr std::size_t kMaxVertices = 128;
inline constexpr std::size_t kMaxSites = 3;
inline constexpr std::size_t kVerticesPerFrame = 5;
}  // namespace guard

enum class LegRoute : std::uint8_t { Main = 0, Lost = 1 };
enum class FenceKind : std::uint8_t { KeepIn = 1, KeepOut = 2 };
enum class SiteKind : std::uint8_t { Home = 0, Airfield = 1, Marked = 2 };
// Which stored route the lost-link legs are: none, Lost link (to the best divert), or Back (home, when that is best).
enum class LostKind : std::uint8_t { None = 0, LostLink = 1, Back = 2 };

namespace fence {
inline constexpr std::uint8_t kFloor = 1u << 0;    // floor holds; else it reaches the ground.
inline constexpr std::uint8_t kCeiling = 1u << 1;  // ceiling holds; else it is unlimited.
inline constexpr std::uint8_t kWindow = 1u << 2;   // In force from start to end; else always.
}  // namespace fence

struct GuardBegin {
  std::uint32_t id;       // The upload's, new for every change; never 0.
  std::uint32_t unix_s;   // The node's wall clock (Unix seconds) at node_ms, for the fences' windows.
  std::uint32_t node_ms;  // The node's monotonic clock, as in its heartbeat.
  std::uint8_t legs;      // The route's points, its start first.
  std::uint8_t lost_legs;  // The lost-link route's points, from the route's end.
  std::uint8_t fences;
  std::uint8_t vertices;  // Over every fence.
  std::uint8_t sites;
  LostKind lost_kind;
  float reserve_pct;  // The fuel to keep at a landing site, percent of full.
  bool operator==(const GuardBegin&) const = default;
};
// A point of the route: where it goes, how high, how fast, and the lowest it may be on the way there.
struct GuardLeg {
  std::uint32_t id;
  LegRoute route;
  std::uint8_t index;
  Vec3 end;               // Metres from home; up is the altitude to fly.
  float airspeed;         // m/s.
  float min_safe;         // The minimum safe altitude on the way there, metres above home.
  bool operator==(const GuardLeg&) const = default;
};
// A volume to stay inside (keep-in) or out of (keep-out): a polygon of vertices[first, first + vertices), or a
// circle when it has none; center and radius bound either.
struct GuardFence {
  std::uint32_t id;
  std::uint8_t index;
  FenceKind kind;
  std::uint8_t flags;  // fence:: bits.
  std::uint8_t first;
  std::uint8_t vertices;
  float floor;    // Metres above home.
  float ceiling;  // Metres above home.
  std::uint32_t start;  // Unix seconds.
  std::uint32_t end;
  float center_e, center_n, radius;
  bool operator==(const GuardFence&) const = default;
};
// Up to five of the fences' vertices (east, north), from first; the rest zero.
struct GuardVertices {
  std::uint32_t id;
  std::uint8_t first;
  std::uint8_t count;  // 1 to 5.
  std::array<std::array<float, 2>, guard::kVerticesPerFrame> points;
  bool operator==(const GuardVertices&) const = default;
};
// A landing site, best first. From where the vehicle was at the upload it needs fuel_pct to get there at its mass
// then, through the wind; elsewhere, fuel_pct + pct_per_km x (its distance in km - distance_m / 1000).
struct GuardSite {
  std::uint32_t id;
  std::uint8_t index;
  SiteKind kind;
  Vec3 position;  // Metres from home, on its ground.
  float fuel_pct;
  float distance_m;
  float pct_per_km;
  bool operator==(const GuardSite&) const = default;
};
struct GuardEnd {
  std::uint32_t id;
  bool operator==(const GuardEnd&) const = default;
};

// MCU to node.
struct State {
  Mode mode;
  Contingency contingency;  // The one being flown, or None.
  Contingency armed;        // The one that will be flown if the heartbeat stops.
  Vec3 position;
  Vec3 velocity;
  float heading_deg;
  std::uint8_t battery_pct;
  std::uint32_t last_seq;  // The last node frame accepted.
  std::uint32_t uptime_ms;
  bool operator==(const State&) const = default;
};

namespace fault {
inline constexpr std::uint32_t kHeartbeatLost = 1u << 0;
inline constexpr std::uint32_t kBatteryLow = 1u << 1;
inline constexpr std::uint32_t kSolverFailed = 1u << 2;
inline constexpr std::uint32_t kLoopOverrun = 1u << 3;
inline constexpr std::uint32_t kOutsideEnvelope = 1u << 4;
}  // namespace fault

struct Health {
  std::uint32_t faults;  // fault:: bits.
  // Frames rejected since start-up, saturating.
  std::uint16_t bad_frame;  // COBS, length, CRC, type or field.
  std::uint16_t bad_version;
  std::uint16_t out_of_sequence;
  std::uint16_t out_of_envelope;
  std::uint16_t solve_us_max;  // Slowest controller step in the last second.
  std::uint16_t overruns;      // Loop cycles that missed their deadline, saturating.
  bool operator==(const Health&) const = default;
};

namespace report {
inline constexpr std::uint8_t kConverged = 1u << 0;  // Every step since the last report.
inline constexpr std::uint8_t kSaturated = 1u << 1;  // Any step.
inline constexpr std::uint8_t kFellBack = 1u << 2;   // Any step: the autopilot flew the proportional controller.
}  // namespace report

// What the controller did over the last 100 ms (five steps), for monitoring it.
struct ControllerReport {
  std::uint32_t uptime_ms;
  std::uint16_t solve_us_max;  // The slowest step.
  std::uint16_t iterations;    // The most in one step.
  float residual;              // The largest a step stopped at.
  std::uint8_t flags;          // report:: bits.
  std::array<float, 4> channels;  // The last step's: what the vehicle's profile says each one is.
  bool operator==(const ControllerReport&) const = default;
};

// A name on the link: printable ASCII, padded with zeros.
using Name = std::array<char, 16>;
constexpr Name name(const char* s) {
  Name n{};
  for (std::size_t i = 0; i < n.size() && s[i] != '\0'; ++i) n[i] = s[i];
  return n;
}

// Which firmware this is, so the node can refuse one built for another vehicle.
struct Identity {
  Name vehicle;  // Its folder in firmware/vehicles.
  Name board;    // Its folder in firmware/boards.
  bool operator==(const Identity&) const = default;
};

// Why an upload was refused.
enum class GuardWhy : std::uint8_t {
  None = 0,
  Incomplete = 1,    // A leg, fence, vertex or site missing at its end.
  TooLarge = 2,      // More than guard:: allows.
  Inconsistent = 3,  // An index past its count, or a fence's vertices outside them or fewer than three.
};

// The guard data the MCU holds, at 1 Hz with Health and as soon as an upload ends.
struct GuardStatus {
  std::uint32_t held;  // The upload guarded, 0 for none.
  std::uint8_t legs;
  std::uint8_t lost_legs;
  std::uint8_t fences;
  std::uint8_t sites;
  std::uint32_t refused;  // The last upload refused, 0 for none.
  GuardWhy why;
  bool operator==(const GuardStatus&) const = default;
};

// The monitors guarding the held route (ROUTE_PLANNING_PLAN step 7.2), and what a trip made the MCU do.
enum class Monitor : std::uint8_t { Terrain = 1, Fence = 2, Fuel = 3, Conformance = 4 };
enum class Recovery : std::uint8_t {
  Ended = 0,     // The recovery is over: the node re-planned, an operator resumed, or (on its own) it was done.
  Climb = 1,     // Up to the leg's minimum safe altitude and a margin, where it is.
  TurnAway = 2,  // Back the way it came, away from the fence.
  Divert = 3,    // Direct to the landing site, and down there.
  Hold = 4,      // Holding where it is.
};

// A monitor tripped, at once and then each second while its recovery lasts, and once more when it ends.
struct GuardTrip {
  std::uint16_t trip;  // Its number this flight, from 1.
  Monitor monitor;
  Recovery recovery;
  std::uint8_t index;    // The leg (terrain, conformance), fence or site it concerns.
  std::uint32_t upload;  // The upload it was guarding.
  Vec3 position;         // Where it tripped.
  // By how much: metres below the floor (terrain; negative when above it but sinking too fast to stop there),
  // metres from the fence's edge (fence; negative across it), percent short of the reserve (fuel), metres off the
  // route (conformance).
  float by;
  bool operator==(const GuardTrip&) const = default;
};

using Message = std::variant<Heartbeat, Setpoint, ArmContingency, Resume, State, Health, ControllerReport, Identity,
                             GuardBegin, GuardLeg, GuardFence, GuardVertices, GuardSite, GuardEnd, GuardStatus,
                             GuardTrip>;

struct Frame {
  std::uint16_t session;  // The sender's, new each time it starts.
  std::uint32_t seq;      // Increases by at least one per frame within a session.
  Message message;
  bool operator==(const Frame&) const = default;
};

enum class Error : std::uint8_t {
  Cobs,     // Not valid COBS.
  Length,   // Too long, too short, or the wrong length for its type.
  Crc,
  Version,  // A version this firmware doesn't speak.
  Type,     // An unknown message type.
  Field,    // An enum out of range or a float that isn't finite.
};

struct Decoded {
  std::optional<Error> error;  // Set when the frame was rejected; frame is then meaningless.
  Frame frame;
};

// Encodes a frame, delimiter included, into out. Returns the number of bytes written.
std::size_t encode(const Frame& frame, std::span<std::uint8_t, kMaxFrame> out);

// Decodes one frame's bytes, without the delimiter.
Decoded decode(std::span<const std::uint8_t> bytes);

// Collects bytes from the link and yields a result each time a delimiter ends a frame. Bytes after an overlong
// frame are dropped up to the next delimiter, so a lost or corrupt byte costs one frame, never the stream.
class Reader {
 public:
  std::optional<Decoded> push(std::uint8_t byte);

 private:
  std::array<std::uint8_t, kMaxFrame> buf_{};
  std::size_t len_ = 0;
  bool overflow_ = false;
};

// CRC-32 as in Ethernet and zlib (reflected 0x04C11DB7, init and final xor 0xFFFFFFFF).
std::uint32_t crc32(std::span<const std::uint8_t> bytes);

}  // namespace c2::wire
