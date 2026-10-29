// The link between the node and the MCU: a dozen fixed messages, framed with COBS and a CRC-32.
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
// Header (8) + the largest body (State, 40) + CRC (4), COBS-encoded, plus the delimiter, fits with room to spare.
inline constexpr std::size_t kMaxFrame = 64;

enum class Type : std::uint8_t {
  Heartbeat = 0x01,
  Setpoint = 0x02,
  ArmContingency = 0x03,
  Resume = 0x04,
  State = 0x81,
  Health = 0x82,
  ControllerReport = 0x83,
  Identity = 0x84,
};

enum class Mode : std::uint8_t { Hold = 0, Position = 1, Velocity = 2 };
enum class Contingency : std::uint8_t { None = 0, Loiter = 1, Return = 2, Land = 3 };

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

using Message = std::variant<Heartbeat, Setpoint, ArmContingency, Resume, State, Health, ControllerReport, Identity>;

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
