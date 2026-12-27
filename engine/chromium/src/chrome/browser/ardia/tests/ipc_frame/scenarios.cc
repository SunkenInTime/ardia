#include "chrome/browser/ardia/ac_ipc_frame.h"

#include <algorithm>
#include <cctype>
#include <cstdlib>
#include <cstring>
#include <fstream>
#include <iostream>
#include <map>
#include <random>
#include <sstream>
#include <string>

using namespace ardia::ipc;

namespace {

#define EXPECT(condition)                                                    \
  do {                                                                       \
    if (!(condition)) {                                                      \
      std::cerr << __LINE__ << ": " << #condition << "\n";                   \
      std::exit(1);                                                          \
    }                                                                        \
  } while (false)

using Rows = std::map<std::string, std::map<std::string, std::string>>;

Rows ReadFixture(const char* path) {
  std::ifstream file(path);
  Rows rows;
  for (std::string line; std::getline(file, line);) {
    std::istringstream fields(line);
    std::string side, name, hex, bytes;
    EXPECT(std::getline(fields, side, '\t') && std::getline(fields, name, '\t') && std::getline(fields, hex));
    EXPECT(hex.size() % 2 == 0 && std::ranges::all_of(hex, [](unsigned char digit) { return std::isxdigit(digit); }));
    for (size_t at = 0; at < hex.size(); at += 2) {
      bytes.push_back(static_cast<char>(std::stoi(hex.substr(at, 2), nullptr, 16)));
    }
    EXPECT(rows[side].emplace(name, bytes).second);
  }
  return rows;
}

struct Source {
  std::string bytes;
  size_t most;
  size_t* at;
  bool fail_at_end = false;

  std::optional<size_t> operator()(base::span<uint8_t> into) {
    if (*at == bytes.size() && fail_at_end) return std::nullopt;
    const size_t count = std::min({most, into.size(), bytes.size() - *at});
    if (count > 0) std::memcpy(into.data(), bytes.data() + *at, count);
    *at += count;
    return count;
  }
};

std::variant<Frame, ReadEnd> ReadOnce(const std::string& bytes, size_t most = 1 << 20) {
  size_t at = 0;
  return ReadFrame(Source{bytes, most, &at});
}

ReadEnd EndOf(const std::variant<Frame, ReadEnd>& read) {
  EXPECT(std::holds_alternative<ReadEnd>(read));
  return std::get<ReadEnd>(read);
}

std::optional<ShellMessage> Decoded(const std::string& bytes, size_t most = 1 << 20) {
  const auto read = ReadOnce(bytes, most);
  EXPECT(std::holds_alternative<Frame>(read));
  const Frame& frame = std::get<Frame>(read);
  EXPECT(frame.payload.size() == bytes.size() - kHeaderLen);
  return DecodeShellMessage(frame.kind, frame.payload);
}

template <typename T>
T DecodedAs(const std::string& bytes, size_t most) {
  const auto message = Decoded(bytes, most);
  EXPECT(message && std::holds_alternative<T>(*message));
  return std::get<T>(*message);
}

void ShellMessagesDecodeFromTheRustBytes(const std::map<std::string, std::string>& shell) {
  EXPECT(shell.size() == 7);
  for (const size_t most : {size_t{1}, size_t{3}, size_t{1} << 20}) {
    EXPECT(DecodedAs<Heartbeat>(shell.at("heartbeat"), most).nonce == 0x1122334455667788);
    const auto navigate = DecodedAs<Navigate>(shell.at("navigate"), most);
    EXPECT(navigate.seq == 7 && navigate.tab == 3 && navigate.url == "https://ardia.dev/");
    EXPECT(DecodedAs<Navigate>(shell.at("navigate-empty"), most).url.empty());
    EXPECT(DecodedAs<Navigate>(shell.at("navigate-unicode"), most).url == "https://\u00e9.example/\uffff\U0001f600");
    const auto resize = DecodedAs<Resize>(shell.at("resize"), most);
    EXPECT(resize.seq == 10 && resize.tab == 3 && resize.width == 1280 && resize.height == 800);
    EXPECT(resize.scale_bits == 0x40000000);
    const auto close = DecodedAs<Close>(shell.at("close"), most);
    EXPECT(close.seq == UINT64_MAX && close.tab == 3);
    DecodedAs<Shutdown>(shell.at("shutdown"), most);
  }
}

void EngineMessagesEncodeToTheRustBytes(const std::map<std::string, std::string>& engine) {
  const FrameEncoder encoder(0x0102030405060708);
  EXPECT(engine.size() == 7);
  EXPECT(encoder.Ready() == engine.at("ready"));
  EXPECT(encoder.HeartbeatAck(0x1122334455667788) == engine.at("heartbeat-ack"));
  EXPECT(encoder.CommandAck(7) == engine.at("command-ack"));
  EXPECT(encoder.NavigationCommitted(3, "about:blank") == engine.at("navigation-committed"));
  EXPECT(encoder.Surface(3, 9, MacCaContext{1, 2, 3, 4}) == engine.at("surface-mac"));
  EXPECT(encoder.Surface(3, 9, WindowsDxgiHandle{(1ull << 40) + 5, (1ull << 33) + 6, 2, 3, 4}) ==
         engine.at("surface-windows"));
  EXPECT(encoder.Surface(3, 9, LinuxDmaBuf{0x34325241, (1ull << 56) + 1, 2, 3, 8, 16, 4}) ==
         engine.at("surface-linux"));
  EXPECT(FrameEncoder(1).Ready() != FrameEncoder(2).Ready());
  EXPECT(!encoder.NavigationCommitted(3, "\xff\xfe"));
}

void RefusedBytesStayRefused(const Rows& rows) {
  EXPECT(rows.at("refused-header").size() == 4);
  for (const auto& [name, bytes] : rows.at("refused-header")) {
    EXPECT(!DecodeHeader(bytes.substr(0, kHeaderLen)));
    EXPECT(EndOf(ReadOnce(bytes)) == ReadEnd::kRefused);
  }
  EXPECT(rows.at("refused-message").size() == 13);
  for (const auto& [name, bytes] : rows.at("refused-message")) {
    if (Decoded(bytes)) {
      std::cerr << name << " was accepted\n";
      std::exit(1);
    }
  }
}

void EveryTruncationEndsTheStream(const std::map<std::string, std::string>& shell) {
  for (const auto& [name, bytes] : shell) {
    for (size_t cut = 0; cut < bytes.size(); ++cut) {
      const std::string head = bytes.substr(0, cut);
      EXPECT(EndOf(ReadOnce(head)) == (cut == 0 ? ReadEnd::kClosed : ReadEnd::kTruncated));
      size_t at = 0;
      EXPECT(EndOf(ReadFrame(Source{head, 1, &at, true})) == (cut == 0 ? ReadEnd::kClosed : ReadEnd::kTruncated));
    }
  }
}

void FramesReadBackToBackThenEnd(const std::map<std::string, std::string>& shell) {
  const std::string stream = shell.at("heartbeat") + shell.at("shutdown") + shell.at("navigate");
  size_t at = 0;
  for (const uint8_t kind : {1, 3, 2}) {
    const auto read = ReadFrame(Source{stream, 5, &at});
    EXPECT(std::holds_alternative<Frame>(read) && std::get<Frame>(read).kind == kind);
  }
  EXPECT(EndOf(ReadFrame(Source{stream, 5, &at})) == ReadEnd::kClosed);
}

void TheCapIsExact() {
  const std::string header("AE\x01\x01\x00\x00\x01\x00", 8);
  const auto read = ReadOnce(header + std::string(kMaxPayloadLen, 'x'), 1000);
  EXPECT(std::holds_alternative<Frame>(read) && std::get<Frame>(read).payload.size() == kMaxPayloadLen);
  const FrameEncoder encoder(1);
  const auto largest = encoder.NavigationCommitted(1, std::string(kMaxPayloadLen - 20, 'a'));
  EXPECT(largest && largest->size() == kHeaderLen + kMaxPayloadLen);
  EXPECT(DecodeHeader(std::string_view(*largest).substr(0, kHeaderLen)));
  EXPECT(!encoder.NavigationCommitted(1, std::string(kMaxPayloadLen - 19, 'a')));
}

void NoPayloadReadsOutOfBounds(const std::map<std::string, std::string>& shell) {
  std::mt19937 random(12430);
  for (int kind = 0; kind < 256; ++kind) {
    for (size_t size = 0; size < 48; ++size) {
      std::string payload(size, '\0');
      for (char& byte : payload) byte = static_cast<char>(random());
      const auto message = DecodeShellMessage(static_cast<uint8_t>(kind), payload);
      EXPECT(!message || (kind >= 1 && kind <= 3));
    }
  }
  for (const auto& [name, bytes] : shell) {
    for (size_t at = kHeaderLen; at < bytes.size(); ++at) {
      for (int value = 0; value < 256; ++value) {
        std::string payload = bytes.substr(kHeaderLen);
        payload[at - kHeaderLen] = static_cast<char>(value);
        DecodeShellMessage(static_cast<uint8_t>(bytes[3]), payload);
      }
    }
  }
}

}

int main(int argc, char** argv) {
  EXPECT(argc == 2);
  const Rows rows = ReadFixture(argv[1]);
  EXPECT(rows.size() == 4);
  ShellMessagesDecodeFromTheRustBytes(rows.at("shell"));
  EngineMessagesEncodeToTheRustBytes(rows.at("engine"));
  RefusedBytesStayRefused(rows);
  EveryTruncationEndsTheStream(rows.at("shell"));
  FramesReadBackToBackThenEnd(rows.at("shell"));
  TheCapIsExact();
  NoPayloadReadsOutOfBounds(rows.at("shell"));
  std::cout << "ipc frame scenarios passed\n";
  return 0;
}
