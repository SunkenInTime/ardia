// Copyright 2026 Ardia. Apache-2.0.

#ifndef CHROME_BROWSER_ARDIA_AC_IPC_FRAME_H_
#define CHROME_BROWSER_ARDIA_AC_IPC_FRAME_H_

#include <cstddef>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>
#include <variant>

#include "base/containers/span.h"

namespace ardia::ipc {

inline constexpr size_t kHeaderLen = 8;
inline constexpr size_t kMaxPayloadLen = 64 * 1024;

struct FrameHeader {
  uint8_t kind = 0;
  uint32_t payload_len = 0;
};

struct Frame {
  uint8_t kind = 0;
  std::string payload;
};

enum class ReadEnd { kClosed, kTruncated, kRefused };

struct Heartbeat {
  uint64_t nonce = 0;
};

struct Navigate {
  uint64_t seq = 0;
  uint64_t tab = 0;
  std::string url;
};

struct Resize {
  uint64_t seq = 0;
  uint64_t tab = 0;
  uint32_t width = 0;
  uint32_t height = 0;
  uint32_t scale_bits = 0;
};

struct Close {
  uint64_t seq = 0;
  uint64_t tab = 0;
};

struct Shutdown {};

using ShellMessage = std::variant<Heartbeat, Navigate, Resize, Close, Shutdown>;

struct MacCaContext {
  uint32_t context_id = 0;
  uint32_t width = 0;
  uint32_t height = 0;
  uint32_t scale_bits = 0;
};

struct WindowsDxgiHandle {
  uint64_t shared_handle = 0;
  uint64_t adapter_luid = 0;
  uint32_t width = 0;
  uint32_t height = 0;
  uint32_t scale_bits = 0;
};

struct LinuxDmaBuf {
  uint32_t fourcc = 0;
  uint64_t modifier = 0;
  uint32_t width = 0;
  uint32_t height = 0;
  uint32_t stride = 0;
  uint32_t offset = 0;
  uint32_t scale_bits = 0;
};

using SurfaceHandle = std::variant<MacCaContext, WindowsDxgiHandle, LinuxDmaBuf>;

std::optional<FrameHeader> DecodeHeader(std::string_view header);
std::optional<ShellMessage> DecodeShellMessage(uint8_t kind,
                                               std::string_view payload);

class FrameEncoder {
 public:
  explicit FrameEncoder(uint64_t epoch) : epoch_(epoch) {}

  std::string Ready() const;
  std::string HeartbeatAck(uint64_t nonce) const;
  std::string CommandAck(uint64_t seq) const;
  std::optional<std::string> NavigationCommitted(uint64_t tab,
                                                 std::string_view url) const;
  std::string Surface(uint64_t tab,
                      uint64_t frame_seq,
                      const SurfaceHandle& handle) const;

 private:
  uint64_t epoch_;
};

template <typename Read>
size_t Fill(Read& read, base::span<uint8_t> into) {
  size_t filled = 0;
  while (filled < into.size()) {
    const std::optional<size_t> got = read(into.subspan(filled));
    if (!got || *got == 0) {
      break;
    }
    filled += *got;
  }
  return filled;
}

template <typename Read>
std::variant<Frame, ReadEnd> ReadFrame(Read read) {
  std::string header(kHeaderLen, '\0');
  const size_t got = Fill(read, base::as_writable_byte_span(header));
  if (got < kHeaderLen) {
    return got == 0 ? ReadEnd::kClosed : ReadEnd::kTruncated;
  }
  const std::optional<FrameHeader> decoded = DecodeHeader(header);
  if (!decoded) {
    return ReadEnd::kRefused;
  }
  Frame frame{decoded->kind, std::string(decoded->payload_len, '\0')};
  if (Fill(read, base::as_writable_byte_span(frame.payload)) <
      frame.payload.size()) {
    return ReadEnd::kTruncated;
  }
  return frame;
}

}

#endif
