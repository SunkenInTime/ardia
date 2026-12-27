// Copyright 2026 Ardia. Apache-2.0.

#include "chrome/browser/ardia/ac_ipc_router.h"

#include <bit>
#include <cmath>
#include <optional>

namespace ardia::ipc {

namespace {

constexpr uint32_t kMaxPixels = 16384;
constexpr float kMinScale = 0.25f;
constexpr float kMaxScale = 16.0f;

}

Routed Router::Route(const Frame& frame) {
  const std::optional<ShellMessage> message =
      DecodeShellMessage(frame.kind, frame.payload);
  if (!message) {
    return Routed::kRefused;
  }
  bool done = true;
  if (const auto* heartbeat = std::get_if<Heartbeat>(&*message)) {
    Send(encoder_.HeartbeatAck(heartbeat->nonce));
  } else if (const auto* navigate = std::get_if<Navigate>(&*message)) {
    done = NavigateTab(navigate->tab, navigate->url);
    Send(encoder_.CommandAck(navigate->seq));
  } else if (const auto* resize = std::get_if<Resize>(&*message)) {
    done = Resized(*resize);
    Send(encoder_.CommandAck(resize->seq));
  } else if (const auto* close = std::get_if<Close>(&*message)) {
    CloseTab(close->tab);
    Send(encoder_.CommandAck(close->seq));
  } else {
    return Routed::kShutdown;
  }
  return done ? Routed::kHandled : Routed::kRefused;
}

bool Router::Resized(const Resize& resize) {
  const float scale = std::bit_cast<float>(resize.scale_bits);
  if (!(scale >= kMinScale && scale <= kMaxScale) ||
      resize.width > kMaxPixels || resize.height > kMaxPixels) {
    return false;
  }
  ResizeTab(resize.tab, static_cast<int>(std::lround(resize.width / scale)),
            static_cast<int>(std::lround(resize.height / scale)));
  return true;
}

}
