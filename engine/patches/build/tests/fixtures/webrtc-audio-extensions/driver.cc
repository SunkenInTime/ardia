#include <cstdio>
#include <cstdlib>
#include <map>
#include <string>
#include <string_view>
#include <utility>
#include <vector>

#define RTC_CHECK(x) \
  if (!(x)) (std::fprintf(stderr, "Check failed: " #x "\n"), std::exit(134))
#define RTC_DCHECK(x) RTC_CHECK(x)
#define RTC_DCHECK_RUN_ON(x)
#define RTC_LOG(severity) Log()

struct Log {
  template <typename T>
  Log& operator<<(const T&) { return *this; }
};

namespace absl {
using std::string_view;
}

namespace webrtc {

struct RtpHeaderExtensionId {
  int value = 0;
  bool IsSet() const { return value != 0; }
  bool operator==(const RtpHeaderExtensionId&) const = default;
};

#define EXTENSION(name, text) \
  struct name {               \
    static const char* Uri() { return text; } \
  }
EXTENSION(AudioLevelExtension, "audio-level");
EXTENSION(AbsoluteSendTime, "abs-send-time");
EXTENSION(TransportSequenceNumber, "transport-cc");
EXTENSION(RtpMid, "mid");
EXTENSION(AbsoluteCaptureTimeExtension, "abs-capture-time");

struct RtpExtension {
  static constexpr const char* kAudioLevelUri = "audio-level";
  static constexpr const char* kAbsSendTimeUri = "abs-send-time";
  static constexpr const char* kTransportSequenceNumberUri = "transport-cc";
  static constexpr const char* kMidUri = "mid";
  static constexpr const char* kRidUri = "rid";
  static constexpr const char* kRepairedRidUri = "repaired-rid";
  static constexpr const char* kAbsoluteCaptureTimeUri = "abs-capture-time";
  std::string uri;
  RtpHeaderExtensionId id;
};

struct RtpModule {
  std::map<std::string, int> numbers;
  void SetExtmapAllowMixed(bool) {}
  void DeregisterSendRtpHeaderExtension(absl::string_view uri) { numbers.erase(std::string(uri)); }
  void RegisterRtpHeaderExtension(absl::string_view uri, RtpHeaderExtensionId id) {
    bool registered = true;
    for (const auto& [other, number] : numbers)
      if ((other == uri) != (number == id.value)) registered = false;
    RTC_CHECK(registered);
    numbers[std::string(uri)] = id.value;
  }
};

struct AudioEncoder {
  int GetFrameLengthRange() { return 0; }
  int GetBitrateRange() { return 0; }
};

struct ChannelSend {
  RtpModule* module;
  void SetSendAudioLevelIndicationStatus(RtpHeaderExtensionId id) {
    if (id.IsSet())
      module->RegisterRtpHeaderExtension(AudioLevelExtension::Uri(), id);
    else
      module->DeregisterSendRtpHeaderExtension(AudioLevelExtension::Uri());
  }
  void SetRTCP_CNAME(const std::string&) {}
  void SetFrameEncryptor(int) {}
  void SetSframeOptions(int) {}
  void SetEncoderToPacketizerFrameTransformer(int) {}
  void SetCsrcs(int) {}
  void ResetSenderCongestionControlObjects() {}
  void RegisterSenderCongestionControlObjects(void*) {}
  template <typename F>
  void CallEncoder(F) {}
};

struct Transport {
  void EnablePeriodicAlrProbing(bool) {}
};

enum class RTCErrorType { INTERNAL_ERROR };
struct RTCError {
  RTCError() = default;
  RTCError(RTCErrorType, const char*) {}
  static RTCError OK() { return {}; }
};
using SetParametersCallback = int;
inline void InvokeSetParametersCallback(SetParametersCallback&, RTCError) {}

struct AudioSendStream {
  struct Config {
    int send_transport = 0, frame_encryptor = 0, sframe_options = 0, frame_transformer = 0;
    struct Rtp {
      int ssrc = 0, csrcs = 0;
      std::string mid = "0", c_name;
      bool extmap_allow_mixed = false;
      std::vector<RtpExtension> extensions;
    } rtp;
    std::string ToString() const { return ""; }
  };
};

struct Environment {
  int event_log() const { return 0; }
};
inline void UpdateEventLogStreamConfig(int, const AudioSendStream::Config&, const AudioSendStream::Config*) {}

namespace internal {

struct AudioSendStream : webrtc::AudioSendStream {
  struct ExtensionIds {
    RtpHeaderExtensionId audio_level, abs_send_time, abs_capture_time, transport_sequence_number, mid, rid, repaired_rid;
  };
  static ExtensionIds FindExtensionIds(const std::vector<RtpExtension>& extensions);
  static RtpHeaderExtensionId TransportSeqNumId(const Config& config);
  void ConfigureStream(const webrtc::AudioSendStream::Config& new_config, bool first_time,
                       SetParametersCallback callback);
  bool ReconfigureSendCodec(const Config&) { return true; }
  void ReconfigureBitrateObserver(const Config&) {}
  void UpdateOverheadPerPacket() {}

  RtpModule module;
  ChannelSend channel{&module};
  ChannelSend* channel_send_ = &channel;
  RtpModule* rtp_rtcp_module_ = &module;
  Transport transport;
  Transport* rtp_transport_ = &transport;
  Environment env_;
  Config config_;
  bool sending_ = false, allocate_audio_without_feedback_ = false, enable_audio_alr_probing_ = false;
  int network_thread_checker_ = 0, frame_length_range_ = 0, bitrate_range_ = 0;
};

}
}

#include "third_party/webrtc/audio/audio_send_stream.cc"

using Numbers = std::map<std::string, int>;

const std::map<std::string, std::vector<Numbers>> kCalls = {
    {"nothing-moves", {{{"mid", 4}, {"audio-level", 1}}, {{"mid", 4}, {"audio-level", 1}}}},
    {"mid-moves", {{{"mid", 4}, {"audio-level", 1}}, {{"mid", 10}, {"audio-level", 1}}}},
    {"audio-level-moves", {{{"mid", 4}, {"audio-level", 1}}, {{"mid", 4}, {"audio-level", 5}}}},
    {"audio-level-takes-a-dropped-mid-number", {{{"mid", 4}}, {}, {{"audio-level", 4}}}},
    {"abs-send-time-takes-a-dropped-mid-number", {{{"mid", 4}}, {}, {{"abs-send-time", 4}}}},
    {"mid-comes-back-under-another-number", {{{"mid", 4}}, {}, {{"mid", 10}}}},
    {"numbers-are-exchanged",
     {{{"mid", 4}, {"audio-level", 1}, {"abs-send-time", 2}, {"transport-cc", 3}, {"abs-capture-time", 5}},
      {{"mid", 1}, {"audio-level", 2}, {"abs-send-time", 3}, {"transport-cc", 5}, {"abs-capture-time", 4}}}},
};

int main(int, char** argv) {
  webrtc::internal::AudioSendStream stream;
  bool first_time = true;
  Numbers offered;
  for (const Numbers& numbers : kCalls.at(argv[1])) {
    webrtc::AudioSendStream::Config config;
    for (const auto& [uri, id] : numbers) config.rtp.extensions.push_back({uri, {id}});
    stream.ConfigureStream(config, std::exchange(first_time, false), 0);
    offered = numbers;
  }
  for (const auto& [uri, id] : stream.module.numbers) std::printf("%s=%d\n", uri.c_str(), id);
  return stream.module.numbers == offered ? 0 : 1;
}
