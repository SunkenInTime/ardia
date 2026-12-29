#include "chrome/browser/ardia/ac_ipc_router.h"

#include <bit>
#include <cstdlib>
#include <iostream>
#include <limits>
#include <string>
#include <vector>

using namespace ardia::ipc;

namespace {

#define EXPECT(condition)                                  \
  do {                                                     \
    if (!(condition)) {                                    \
      std::cerr << __LINE__ << ": " << #condition << "\n"; \
      std::exit(1);                                        \
    }                                                      \
  } while (false)

constexpr uint64_t kEpoch = 5;

std::string Little(uint64_t value, size_t bytes) {
  std::string out;
  for (size_t i = 0; i < bytes; ++i) out.push_back(static_cast<char>(value >> (8 * i)));
  return out;
}

Frame NavigateFrame(uint64_t seq, uint64_t tab, const std::string& url) {
  return {2, Little(seq, 8) + Little(1, 1) + Little(tab, 8) + Little(url.size(), 4) + url};
}

Frame ResizeFrame(uint64_t seq, uint64_t tab, uint32_t width, uint32_t height, float scale) {
  return {2, Little(seq, 8) + Little(2, 1) + Little(tab, 8) + Little(width, 4) + Little(height, 4) +
                 Little(std::bit_cast<uint32_t>(scale), 4)};
}

Frame CloseFrame(uint64_t seq, uint64_t tab) {
  return {2, Little(seq, 8) + Little(3, 1) + Little(tab, 8)};
}

class Recorder : public Router {
 public:
  Recorder() : Router(kEpoch) {}
  std::vector<std::string> log;

 private:
  void Send(std::string frame) override { log.push_back("send:" + frame); }
  bool NavigateTab(uint64_t tab, const std::string& url) override {
    log.push_back("navigate:" + std::to_string(tab) + ":" + url);
    return url != "bad";
  }
  void ResizeTab(uint64_t tab, int width, int height) override {
    log.push_back("resize:" + std::to_string(tab) + ":" + std::to_string(width) + "x" + std::to_string(height));
  }
  void CloseTab(uint64_t tab) override { log.push_back("close:" + std::to_string(tab)); }
};

struct Step {
  Frame frame;
  Routed routed;
  std::vector<std::string> log;
};

std::vector<Step> Steps() {
  const FrameEncoder encoder(kEpoch);
  const auto ack = [&](uint64_t seq) { return "send:" + encoder.CommandAck(seq); };
  return {
      {{1, Little(9, 8)}, Routed::kHandled, {"send:" + encoder.HeartbeatAck(9)}},
      {NavigateFrame(1, 3, "https://a/"), Routed::kHandled, {"navigate:3:https://a/", ack(1)}},
      {NavigateFrame(2, 3, "bad"), Routed::kRefused, {"navigate:3:bad", ack(2)}},
      {ResizeFrame(3, 3, 1281, 800, 2.0f), Routed::kHandled, {"resize:3:641x400", ack(3)}},
      {ResizeFrame(4, 3, 16385, 1, 1.0f), Routed::kRefused, {ack(4)}},
      {CloseFrame(5, 3), Routed::kHandled, {"close:3", ack(5)}},
      {{4, Little(1, 8)}, Routed::kRefused, {}},
      {{3, ""}, Routed::kShutdown, {}},
  };
}

void EveryThreeStepSequenceLogsExactlyItsSteps() {
  const std::vector<Step> steps = Steps();
  for (const Step& first : steps) {
    for (const Step& second : steps) {
      for (const Step& third : steps) {
        Recorder router;
        std::vector<std::string> wanted;
        for (const Step* step : {&first, &second, &third}) {
          EXPECT(router.Route(step->frame) == step->routed);
          wanted.insert(wanted.end(), step->log.begin(), step->log.end());
          EXPECT(router.log == wanted);
        }
      }
    }
  }
}

void OnlyUsableSizesReachATab() {
  const auto resized = [](uint32_t width, uint32_t height, float scale) {
    Recorder router;
    const Routed routed = router.Route(ResizeFrame(1, 2, width, height, scale));
    EXPECT(router.log.size() == (routed == Routed::kHandled ? 2u : 1u));
    return routed == Routed::kHandled ? router.log.front() : std::string("refused");
  };
  EXPECT(resized(16384, 16384, 1.0f) == "resize:2:16384x16384");
  EXPECT(resized(0, 0, 1.0f) == "resize:2:0x0");
  EXPECT(resized(100, 50, 0.25f) == "resize:2:400x200");
  EXPECT(resized(160, 32, 16.0f) == "resize:2:10x2");
  EXPECT(resized(1, 16385, 1.0f) == "refused");
  EXPECT(resized(std::numeric_limits<uint32_t>::max(), 1, 1.0f) == "refused");
  using Float = std::numeric_limits<float>;
  for (const float scale : {0.0f, -1.0f, 0.24f, 16.5f, Float::quiet_NaN(), Float::infinity(), -Float::infinity(),
                            Float::denorm_min()}) {
    EXPECT(resized(100, 100, scale) == "refused");
  }
}

}

int main() {
  EveryThreeStepSequenceLogsExactlyItsSteps();
  OnlyUsableSizesReachATab();
  std::cout << "ipc router scenarios passed\n";
  return 0;
}
