// mcu-sitl-<vehicle>: the firmware's loop on this PC, in real time, flying that vehicle's simulated airframe. A TCP
// socket stands in for the UART: the node (or firmware/tools/fly.py) connects to it and speaks the MCU link.
//
//   mcu-sitl-quadcopter [--port 5760] [--battery 64] [--start-alt 0]
//
// --start-alt starts the vehicle hovering that high above home, as if it had already taken off.
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <ctime>
#include <thread>

#include "autopilot.hpp"
#include "plant.hpp"
#include "vec.hpp"
#include "vehicle.hpp"

#ifdef _WIN32
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <winsock2.h>
#include <ws2tcpip.h>
#include <windows.h>
#include <timeapi.h>
using Socket = SOCKET;
constexpr Socket kNoSocket = INVALID_SOCKET;
void close_socket(Socket s) { closesocket(s); }
void set_nonblocking(Socket s) {
  u_long on = 1;
  ioctlsocket(s, FIONBIO, &on);
}
bool would_block() { return WSAGetLastError() == WSAEWOULDBLOCK; }
#else
#include <arpa/inet.h>
#include <fcntl.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <sys/socket.h>
#include <unistd.h>

#include <cerrno>
using Socket = int;
constexpr Socket kNoSocket = -1;
void close_socket(Socket s) { close(s); }
void set_nonblocking(Socket s) { fcntl(s, F_SETFL, fcntl(s, F_GETFL) | O_NONBLOCK); }
bool would_block() { return errno == EAGAIN || errno == EWOULDBLOCK; }
#endif

namespace {

using Clock = std::chrono::steady_clock;
const Clock::time_point kStart = Clock::now();

std::uint32_t micros() {
  return static_cast<std::uint32_t>(
      std::chrono::duration_cast<std::chrono::microseconds>(Clock::now() - kStart).count());
}

// The connection to the node, one at a time.
class TcpLink final : public c2::Link {
 public:
  Socket client = kNoSocket;

  void write(std::span<const std::uint8_t> bytes) override {
    if (client == kNoSocket) return;
    const int sent = send(client, reinterpret_cast<const char*>(bytes.data()), static_cast<int>(bytes.size()), 0);
    if (sent < 0 && !would_block()) drop();
  }

  void drop() {
    if (client == kNoSocket) return;
    close_socket(client);
    client = kNoSocket;
    std::printf("node disconnected\n");
  }
};

const char* name(c2::wire::Mode m) {
  switch (m) {
    case c2::wire::Mode::Hold: return "hold";
    case c2::wire::Mode::Position: return "position";
    case c2::wire::Mode::Velocity: return "velocity";
  }
  return "?";
}

const char* name(c2::wire::Contingency c) {
  switch (c) {
    case c2::wire::Contingency::None: return "none";
    case c2::wire::Contingency::Loiter: return "loiter";
    case c2::wire::Contingency::Return: return "return";
    case c2::wire::Contingency::Land: return "land";
    case c2::wire::Contingency::Route: return "route";
  }
  return "?";
}

const char* name(c2::wire::Recovery r) {
  switch (r) {
    case c2::wire::Recovery::Ended: return "none";
    case c2::wire::Recovery::Climb: return "climb";
    case c2::wire::Recovery::TurnAway: return "turn-away";
    case c2::wire::Recovery::Divert: return "divert";
    case c2::wire::Recovery::Hold: return "hold";
  }
  return "?";
}

}  // namespace

int main(int argc, char** argv) {
  int port = 5760;
  float battery = 64.0f;
  float start_alt = 0.0f;
  for (int i = 1; i + 1 < argc; i += 2) {
    if (std::strcmp(argv[i], "--port") == 0) port = std::atoi(argv[i + 1]);
    if (std::strcmp(argv[i], "--battery") == 0) battery = static_cast<float>(std::atof(argv[i + 1]));
    if (std::strcmp(argv[i], "--start-alt") == 0) start_alt = static_cast<float>(std::atof(argv[i + 1]));
  }
  std::setvbuf(stdout, nullptr, _IONBF, 0);

#ifdef _WIN32
  WSADATA wsa;
  WSAStartup(MAKEWORD(2, 2), &wsa);
  timeBeginPeriod(1);  // Sleeps to the millisecond rather than Windows' default 15.6 ms.
  // The flight controller comes first on a busy PC, as it would have its own chip. It sleeps nearly all of each
  // 20 ms cycle, so it takes little from anything else.
  SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS);
  SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
#endif
  const Socket server = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
  sockaddr_in addr{};
  addr.sin_family = AF_INET;
  addr.sin_port = htons(static_cast<std::uint16_t>(port));
  inet_pton(AF_INET, "127.0.0.1", &addr.sin_addr);
  if (bind(server, reinterpret_cast<sockaddr*>(&addr), sizeof addr) != 0 || listen(server, 1) != 0) {
    std::printf("mcu-sitl: can't listen on 127.0.0.1:%d\n", port);
    return 1;
  }
  set_nonblocking(server);

  TcpLink link;
  // A new session on every start, so the node can tell the MCU restarted.
  const auto session = static_cast<std::uint16_t>((micros() ^ static_cast<std::uint32_t>(std::time(nullptr))) | 1);
  const c2::wire::Identity identity{c2::wire::name(c2::vehicle::name()), c2::wire::name("pc")};
  c2::Autopilot autopilot(c2::vehicle::envelope(), c2::vehicle::controller(), identity, session, link, micros);
  c2::Plant plant({0.0f, 0.0f, start_alt}, battery, session, c2::vehicle::model());
  std::printf("mcu-sitl: %s, link on 127.0.0.1:%d, session %04x, battery %.0f%%\n", c2::vehicle::name(), port,
              session, battery);

  constexpr auto kPeriod = std::chrono::milliseconds(c2::Autopilot::kPeriodMs);
  constexpr auto kStall = std::chrono::milliseconds(100);
  auto next = Clock::now();
  std::uint32_t cycle = 0;
  std::uint16_t trips = 0;
  for (;; ++cycle) {
    const Socket incoming = accept(server, nullptr, nullptr);
    if (incoming != kNoSocket && link.client != kNoSocket) {
      // One node at a time: a second connection is refused, not swapped in, so nothing can take the link
      // from a live node. A node that restarts closed its old connection when it stopped.
      close_socket(incoming);
    } else if (incoming != kNoSocket) {
      set_nonblocking(incoming);
      int on = 1;
      setsockopt(incoming, IPPROTO_TCP, TCP_NODELAY, reinterpret_cast<const char*>(&on), sizeof on);
      link.client = incoming;
      std::printf("node connected\n");
    }

    const auto now_ms = static_cast<std::uint32_t>(micros() / 1000);
    if (link.client != kNoSocket) {
      char buf[512];
      for (;;) {
        const int n = recv(link.client, buf, sizeof buf, 0);
        if (n > 0) {
          for (int i = 0; i < n; ++i) autopilot.receive(static_cast<std::uint8_t>(buf[i]), now_ms);
          continue;
        }
        if (n == 0 || !would_block()) link.drop();
        break;
      }
    }

    const c2::Vec3 accel = autopilot.step(now_ms, plant.measure());
    plant.step(accel, c2::Autopilot::kPeriodMs / 1000.0f);

    if (autopilot.trips() > trips) {
      const c2::Vec3 p = plant.position();
      std::printf("%7.1f s  TRIP %u  %s  e %7.1f  n %7.1f  u %6.1f\n", now_ms / 1000.0, autopilot.trips(),
                  name(autopilot.recovery()), p.e, p.n, p.u);
    }
    trips = autopilot.trips();

    if (cycle % 50 == 0) {
      const c2::Vec3 p = plant.position();
      const char* node = link.client == kNoSocket       ? "no node"
                         : !autopilot.node_heard()          ? "connected, not heard"
                         : autopilot.heartbeat_fresh(now_ms) ? "heartbeat ok"
                                                           : "HEARTBEAT LOST";
      const auto& h = autopilot.health();
      std::printf("%7.1f s  %-8s  e %7.1f  n %7.1f  u %6.1f  %5.1f m/s  bat %3d%%  %s armed  %s%s%s  solve %u us"
                  "  rejected %u  guard %u seg %u recovery %s monitors %u us\n",
                  now_ms / 1000.0, name(autopilot.mode()), p.e, p.n, p.u, c2::wire::norm(plant.velocity()),
                  plant.measure().battery_pct, name(autopilot.armed()), node,
                  autopilot.contingency() == c2::wire::Contingency::None ? "" : "  CONTINGENCY ",
                  autopilot.contingency() == c2::wire::Contingency::None ? "" : name(autopilot.contingency()),
                  autopilot.reported_solve_us(),
                  h.bad_frame + h.bad_version + h.out_of_sequence + h.out_of_envelope,
                  autopilot.guard().held().id, static_cast<unsigned>(autopilot.segment()),
                  name(autopilot.recovery()), autopilot.monitor_us_max());
    }

    next += kPeriod;
    // A PC isn't a real-time machine: a busy desktop delays a cycle now and then. Only a stall is an overrun
    // here; the board, on a hardware timer, holds the real 20 ms deadline (step 7).
    if (Clock::now() > next + kStall) {
      autopilot.note_overrun();
      next = Clock::now();  // Fall back in step rather than racing to catch up.
    }
    std::this_thread::sleep_until(next);
  }
}
