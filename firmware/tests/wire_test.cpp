// The wire contract: each message against its golden frame, and every way a frame can be bad.
#include <cstdio>
#include <fstream>
#include <map>
#include <string>
#include <vector>

#include "test.hpp"
#include "wire.hpp"

using namespace c2::wire;

namespace {

std::map<std::string, std::vector<std::uint8_t>> load_vectors() {
  std::map<std::string, std::vector<std::uint8_t>> out;
  std::ifstream file{C2_VECTORS};
  std::string name, hex;
  while (file >> name) {
    if (name.starts_with('#')) {
      std::getline(file, hex);
      continue;
    }
    file >> hex;
    std::vector<std::uint8_t> bytes;
    for (std::size_t i = 0; i + 1 < hex.size(); i += 2) {
      bytes.push_back(static_cast<std::uint8_t>(std::stoul(hex.substr(i, 2), nullptr, 16)));
    }
    out[name] = bytes;
  }
  return out;
}

// The values behind each golden frame, as listed in MCU_CONTRACT.md.
const std::map<std::string, Frame> kGolden = {
    {"heartbeat", {0x1234, 1, Heartbeat{1000}}},
    {"setpoint",
     {0x1234, 2, Setpoint{Mode::Position, {100.5f, -20.25f, 120.0f}, {0, 0, 0}, 90.0f, 15.0f, 500}}},
    {"arm_return", {0x1234, 3, ArmContingency{Contingency::Return}}},
    {"resume", {0x1234, 4, Resume{}}},
    {"state",
     {0x00AB, 7,
      State{Mode::Position, Contingency::None, Contingency::Return, {1.5f, 2.5f, 30.0f}, {0.25f, -0.5f, 0.0f},
            45.0f, 82, 2, 123456}}},
    {"health", {0x00AB, 8, Health{0b10010, 1, 2, 3, 4, 850, 0}}},
    {"controller",
     {0x00AB, 9,
      ControllerReport{123456, 850, 12, 0.03125f, report::kConverged | report::kSaturated, {12.5f, 8.0f, 3.75f, 0.0f}}}},
    {"identity", {0x00AB, 10, Identity{name("quadcopter"), name("nucleo-g474re")}}},
    {"guard_begin", {0x1234, 5, GuardBegin{7, 1794268800u, 2000, 2, 1, 1, 4, 1, LostKind::LostLink, 5.0f}}},
    {"guard_leg", {0x1234, 6, GuardLeg{7, LegRoute::Main, 1, {1200.5f, -350.25f, 450.0f}, 32.5f, 380.0f}}},
    {"guard_fence",
     {0x1234, 7,
      GuardFence{7, 0, FenceKind::KeepOut, fence::kFloor | fence::kCeiling | fence::kWindow, 0, 4, 100.0f, 900.0f,
                 1794270600u, 1794277800u, 500.0f, 250.0f, 300.0f}}},
    {"guard_vertices",
     {0x1234, 8,
      GuardVertices{7, 0, 4, {{{300.0f, 100.0f}, {700.0f, 100.0f}, {700.0f, 400.0f}, {300.0f, 400.0f}, {0.0f, 0.0f}}}}}},
    {"guard_site",
     {0x1234, 9, GuardSite{7, 0, SiteKind::Airfield, {-2500.0f, 4000.0f, -120.5f}, 18.5f, 4717.0f, 3.875f}}},
    {"guard_end", {0x1234, 10, GuardEnd{7}}},
    {"guard_status", {0x00AB, 11, GuardStatus{7, 2, 1, 1, 1, 6, GuardWhy::Incomplete}}},
    {"guard_trip",
     {0x00AB, 12, GuardTrip{2, Monitor::Fuel, Recovery::Divert, 0, 7, {850.5f, -1200.25f, 140.0f}, 3.5f}}},
    {"state_route",
     {0x00AB, 13,
      State{Mode::Hold, Contingency::Route, Contingency::Return, {-400.0f, 1250.5f, 120.0f}, {0.0f, 12.5f, 0.0f},
            0.0f, 41, 9, 654321}}},
};

std::vector<std::uint8_t> encoded(const Frame& f) {
  std::array<std::uint8_t, kMaxFrame> buf{};
  const std::size_t n = encode(f, buf);
  return {buf.begin(), buf.begin() + static_cast<std::ptrdiff_t>(n)};
}

// Feeds bytes to a fresh reader and returns every result it yields.
std::vector<Decoded> read_all(const std::vector<std::uint8_t>& bytes) {
  Reader r;
  std::vector<Decoded> out;
  for (const auto b : bytes) {
    if (auto d = r.push(b)) out.push_back(*d);
  }
  return out;
}

std::vector<std::uint8_t> raw_frame(std::uint8_t version, std::uint8_t type, std::vector<std::uint8_t> body) {
  std::vector<std::uint8_t> raw = {version, type, 0x34, 0x12, 9, 0, 0, 0};
  raw.insert(raw.end(), body.begin(), body.end());
  const std::uint32_t c = crc32(raw);
  for (int i = 0; i < 4; ++i) raw.push_back(static_cast<std::uint8_t>(c >> (8 * i)));
  // COBS by hand, for frames encode() would refuse to make.
  std::vector<std::uint8_t> out{0};
  std::size_t code_at = 0;
  for (const auto b : raw) {
    if (b == 0) {
      out[code_at] = static_cast<std::uint8_t>(out.size() - code_at);
      code_at = out.size();
      out.push_back(0);
    } else {
      out.push_back(b);
    }
  }
  out[code_at] = static_cast<std::uint8_t>(out.size() - code_at);
  out.push_back(0);
  return out;
}

std::optional<Error> error_of(const std::vector<std::uint8_t>& bytes) {
  const auto results = read_all(bytes);
  CHECK(results.size() == 1);
  return results.empty() ? std::nullopt : results[0].error;
}

}  // namespace

int main() {
  const std::string check = "123456789";
  CHECK(crc32({reinterpret_cast<const std::uint8_t*>(check.data()), check.size()}) == 0xCBF43926u);

  const auto vectors = load_vectors();
  CHECK(vectors.size() == kGolden.size());
  for (const auto& [name, frame] : kGolden) {
    const auto it = vectors.find(name);
    CHECK(it != vectors.end());
    if (it == vectors.end()) continue;
    const auto& golden = it->second;
    CHECK(encoded(frame) == golden);
    CHECK(golden.size() <= kMaxFrame);
    const auto results = read_all(golden);
    CHECK(results.size() == 1 && !results[0].error && results[0].frame == frame);
  }

  // A stream of every golden frame, with idle delimiters between, reads back in order.
  std::vector<std::uint8_t> stream = {0, 0};
  for (const auto& [name, frame] : kGolden) {
    const auto bytes = encoded(frame);
    stream.insert(stream.end(), bytes.begin(), bytes.end());
    stream.push_back(0);
  }
  auto results = read_all(stream);
  CHECK(results.size() == kGolden.size());

  const auto& good = vectors.at("setpoint");

  // Every single flipped bit is caught, and the next good frame still reads.
  for (std::size_t i = 0; i + 1 < good.size(); ++i) {
    for (int bit = 0; bit < 8; ++bit) {
      auto bad = good;
      bad[i] ^= static_cast<std::uint8_t>(1u << bit);
      bad.insert(bad.end(), good.begin(), good.end());
      results = read_all(bad);
      CHECK(!results.empty() && results.back().error == std::nullopt);
      for (std::size_t k = 0; k + 1 < results.size(); ++k) CHECK(results[k].error.has_value());
    }
  }

  // A frame cut short.
  std::vector<std::uint8_t> cut(good.begin(), good.begin() + 10);
  cut.push_back(0);
  CHECK(error_of(cut).has_value());

  // Garbage before a frame costs nothing but itself.
  std::vector<std::uint8_t> noisy = {0x55, 0xAA, 0x13, 0x00};
  noisy.insert(noisy.end(), good.begin(), good.end());
  results = read_all(noisy);
  CHECK(results.size() == 2 && results[0].error && !results[1].error);

  // An overlong run without a delimiter is dropped as one frame.
  std::vector<std::uint8_t> flood(200, 0x41);
  flood.push_back(0);
  flood.insert(flood.end(), good.begin(), good.end());
  results = read_all(flood);
  CHECK(results.size() == 2 && results[0].error == Error::Length && !results[1].error);

  // Well-formed frames the contract still refuses.
  CHECK(error_of(raw_frame(2, 0x01, {0xE8, 0x03, 0, 0})) == Error::Version);
  CHECK(error_of(raw_frame(1, 0x7F, {})) == Error::Type);
  CHECK(error_of(raw_frame(1, 0x01, {0xE8, 0x03, 0})) == Error::Length);
  CHECK(error_of(raw_frame(1, 0x03, {0})) == Error::Field);  // Arming "none".
  CHECK(error_of(raw_frame(1, 0x03, {4})) == Error::Field);  // The route: never armed.
  CHECK(error_of(raw_frame(1, 0x03, {5})) == Error::Field);  // No such contingency.
  std::vector<std::uint8_t> nan_setpoint(35, 0);
  nan_setpoint[1] = 0x00, nan_setpoint[2] = 0x00, nan_setpoint[3] = 0xC0, nan_setpoint[4] = 0x7F;
  CHECK(error_of(raw_frame(1, 0x02, nan_setpoint)) == Error::Field);
  CHECK(!error_of(raw_frame(1, 0x02, std::vector<std::uint8_t>(35, 0))).has_value());
  std::vector<std::uint8_t> report(29, 0);
  report[12] = 8;  // No such flag.
  CHECK(error_of(raw_frame(1, 0x83, report)) == Error::Field);
  std::vector<std::uint8_t> identity(32, 0);
  identity[0] = 'a', identity[2] = 'b';  // Something after the padding.
  CHECK(error_of(raw_frame(1, 0x84, identity)) == Error::Field);
  identity[1] = '\n';  // Not printable.
  CHECK(error_of(raw_frame(1, 0x84, identity)) == Error::Field);
  identity[1] = 'c';
  CHECK(!error_of(raw_frame(1, 0x84, identity)).has_value());

  // The guard data's own fields.
  std::vector<std::uint8_t> begin(22, 0);
  CHECK(error_of(raw_frame(1, 0x05, begin)) == Error::Field);  // Upload 0.
  begin[0] = 7;
  CHECK(!error_of(raw_frame(1, 0x05, begin)).has_value());
  begin[17] = 3;  // No such lost-link route.
  CHECK(error_of(raw_frame(1, 0x05, begin)) == Error::Field);
  std::vector<std::uint8_t> leg(26, 0);
  leg[4] = 2;  // No such route.
  CHECK(error_of(raw_frame(1, 0x06, leg)) == Error::Field);
  std::vector<std::uint8_t> fence_body(37, 0);
  CHECK(error_of(raw_frame(1, 0x07, fence_body)) == Error::Field);  // Kind 0.
  fence_body[5] = 2;
  CHECK(!error_of(raw_frame(1, 0x07, fence_body)).has_value());
  fence_body[6] = 8;  // No such flag.
  CHECK(error_of(raw_frame(1, 0x07, fence_body)) == Error::Field);
  std::vector<std::uint8_t> vertices(46, 0);
  CHECK(error_of(raw_frame(1, 0x08, vertices)) == Error::Field);  // None in the frame.
  vertices[5] = 6;
  CHECK(error_of(raw_frame(1, 0x08, vertices)) == Error::Field);  // More than five.
  vertices[5] = 5;
  CHECK(!error_of(raw_frame(1, 0x08, vertices)).has_value());
  std::vector<std::uint8_t> site(30, 0);
  site[5] = 3;  // No such kind.
  CHECK(error_of(raw_frame(1, 0x09, site)) == Error::Field);
  std::vector<std::uint8_t> status(13, 0);
  status[12] = 4;  // No such reason.
  CHECK(error_of(raw_frame(1, 0x85, status)) == Error::Field);
  std::vector<std::uint8_t> trip(25, 0);
  CHECK(error_of(raw_frame(1, 0x86, trip)) == Error::Field);  // Monitor 0.
  trip[2] = 4;
  CHECK(!error_of(raw_frame(1, 0x86, trip)).has_value());
  trip[3] = 5;  // No such recovery.
  CHECK(error_of(raw_frame(1, 0x86, trip)) == Error::Field);
  std::vector<std::uint8_t> state(40, 0);
  state[1] = 4;  // Flying the route on its own.
  CHECK(!error_of(raw_frame(1, 0x81, state)).has_value());
  state[2] = 4;  // The route armed: never.
  CHECK(error_of(raw_frame(1, 0x81, state)) == Error::Field);

  return c2::test::finish("wire");
}
