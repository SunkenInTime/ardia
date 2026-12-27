// Copyright 2026 Ardia. Apache-2.0.

#include "chrome/browser/ardia/ac_ipc_frame.h"

#include "base/strings/string_util.h"

namespace ardia::ipc {

namespace {

constexpr std::string_view kMagicAndVersion("AE\x01", 3);

enum ShellKind : uint8_t { kHeartbeat = 1, kCommand, kShutdown };
enum CommandKind : uint8_t { kNavigate = 1, kResize, kClose };
enum EngineKind : uint8_t {
  kReady = 1,
  kHeartbeatAck,
  kCommandAck,
  kNavigationCommitted,
  kSurface,
};
enum SurfaceTag : uint8_t { kMac = 1, kWindows, kLinux };

class Cursor {
 public:
  explicit Cursor(std::string_view bytes) : bytes_(bytes) {}

  template <typename T>
  bool Number(T& out) {
    if (bytes_.size() < sizeof(T)) {
      return false;
    }
    uint64_t value = 0;
    for (size_t i = sizeof(T); i > 0; --i) {
      value = (value << 8) | static_cast<uint8_t>(bytes_[i - 1]);
    }
    bytes_.remove_prefix(sizeof(T));
    out = static_cast<T>(value);
    return true;
  }

  bool Text(std::string& out) {
    uint32_t len = 0;
    if (!Number(len) || bytes_.size() < len) {
      return false;
    }
    const std::string_view text = bytes_.substr(0, len);
    if (!base::IsStringUTF8AllowingNoncharacters(text)) {
      return false;
    }
    bytes_.remove_prefix(len);
    out = std::string(text);
    return true;
  }

  bool Finished() const { return bytes_.empty(); }

 private:
  std::string_view bytes_;
};

class Payload {
 public:
  explicit Payload(uint64_t epoch) { Number(epoch); }

  template <typename... T>
  Payload& Number(T... values) {
    (Append(values), ...);
    return *this;
  }

  Payload& Text(std::string_view text) {
    Number(static_cast<uint32_t>(text.size()));
    bytes_.append(text);
    return *this;
  }

  std::string Framed(uint8_t kind) const {
    Payload header;
    header.bytes_ = kMagicAndVersion;
    header.Number(kind, static_cast<uint32_t>(bytes_.size()));
    return header.bytes_ + bytes_;
  }

 private:
  Payload() = default;

  template <typename T>
  void Append(T value) {
    for (size_t i = 0; i < sizeof(T); ++i) {
      bytes_.push_back(static_cast<char>(static_cast<uint64_t>(value) >> (8 * i)));
    }
  }

  std::string bytes_;
};

std::optional<ShellMessage> DecodeCommand(Cursor& cursor) {
  uint64_t seq = 0;
  uint8_t command = 0;
  uint64_t tab = 0;
  if (!cursor.Number(seq) || !cursor.Number(command) || !cursor.Number(tab)) {
    return std::nullopt;
  }
  if (command == kNavigate) {
    Navigate navigate{seq, tab, {}};
    return cursor.Text(navigate.url) ? std::optional<ShellMessage>(navigate)
                                     : std::nullopt;
  }
  if (command == kResize) {
    Resize resize{seq, tab};
    const bool read = cursor.Number(resize.width) &&
                      cursor.Number(resize.height) &&
                      cursor.Number(resize.scale_bits);
    return read ? std::optional<ShellMessage>(resize) : std::nullopt;
  }
  return command == kClose ? std::optional<ShellMessage>(Close{seq, tab})
                                  : std::nullopt;
}

}

std::optional<FrameHeader> DecodeHeader(std::string_view header) {
  if (header.size() != kHeaderLen || !header.starts_with(kMagicAndVersion)) {
    return std::nullopt;
  }
  FrameHeader decoded;
  Cursor cursor(header.substr(kMagicAndVersion.size()));
  cursor.Number(decoded.kind);
  cursor.Number(decoded.payload_len);
  return decoded.payload_len <= kMaxPayloadLen ? std::optional(decoded)
                                               : std::nullopt;
}

std::optional<ShellMessage> DecodeShellMessage(uint8_t kind,
                                               std::string_view payload) {
  Cursor cursor(payload);
  std::optional<ShellMessage> message;
  if (kind == kHeartbeat) {
    Heartbeat heartbeat;
    if (cursor.Number(heartbeat.nonce)) {
      message = heartbeat;
    }
  } else if (kind == kCommand) {
    message = DecodeCommand(cursor);
  } else if (kind == kShutdown) {
    message = Shutdown();
  }
  return cursor.Finished() ? message : std::nullopt;
}

std::string FrameEncoder::Ready() const {
  return Payload(epoch_).Framed(kReady);
}

std::string FrameEncoder::HeartbeatAck(uint64_t nonce) const {
  return Payload(epoch_).Number(nonce).Framed(kHeartbeatAck);
}

std::string FrameEncoder::CommandAck(uint64_t seq) const {
  return Payload(epoch_).Number(seq).Framed(kCommandAck);
}

std::optional<std::string> FrameEncoder::NavigationCommitted(
    uint64_t tab,
    std::string_view url) const {
  constexpr size_t kFixedLen = 8 + 8 + 4;
  if (url.size() > kMaxPayloadLen - kFixedLen ||
      !base::IsStringUTF8AllowingNoncharacters(url)) {
    return std::nullopt;
  }
  return Payload(epoch_).Number(tab).Text(url).Framed(kNavigationCommitted);
}

std::string FrameEncoder::Surface(uint64_t tab,
                                  uint64_t frame_seq,
                                  const SurfaceHandle& handle) const {
  Payload payload(epoch_);
  payload.Number(tab, frame_seq);
  if (const auto* mac = std::get_if<MacCaContext>(&handle)) {
    payload.Number(kMac, mac->context_id, mac->width, mac->height,
                   mac->scale_bits);
  } else if (const auto* win = std::get_if<WindowsDxgiHandle>(&handle)) {
    payload.Number(kWindows, win->shared_handle, win->adapter_luid,
                   win->width, win->height, win->scale_bits);
  } else if (const auto* dma = std::get_if<LinuxDmaBuf>(&handle)) {
    payload.Number(kLinux, dma->fourcc, dma->modifier, dma->width,
                   dma->height, dma->stride, dma->offset, dma->scale_bits);
  }
  return payload.Framed(kSurface);
}

}
