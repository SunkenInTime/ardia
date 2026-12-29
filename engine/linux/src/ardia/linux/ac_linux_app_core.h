#ifndef ARDIA_LINUX_AC_LINUX_APP_CORE_H_
#define ARDIA_LINUX_AC_LINUX_APP_CORE_H_

#include <cstddef>
#include <cstdint>
#include <functional>
#include <mutex>
#include <optional>
#include <set>
#include <string>
#include <string_view>
#include <thread>
#include <vector>

#include "ardia/desktop/ac_desktop_layout_sync.h"
#include "ardia/linux/public/ardia_engine_api.h"

namespace ardiacore::linux_app {

enum class AppPhase {
  kIdle,
  kStarting,
  kRunning,
  kStopping,
  kStopped,
};

struct TableSelection {
  const ArdiaEngineApi* table = nullptr;
  std::string refusal;
};

TableSelection SelectEngineApiTable(uint32_t app_abi_version,
                                    const ArdiaEngineApi* v1_table,
                                    const ArdiaEngineApi* v2_table);

class AppLifecycle {
 public:
  AppLifecycle() = default;
  AppLifecycle(const AppLifecycle&) = delete;
  AppLifecycle& operator=(const AppLifecycle&) = delete;

  void BeginStart(std::thread::id ui_thread);
  void FinishStart(bool started_ok);
  bool BeginStop();
  void FinishStop();

  AppPhase phase() const;
  bool OnUiThread() const;
  bool CanDeliverCallback() const;
  bool CanDeliverReply(bool is_inline) const;

  void EnterInlineCall();
  void LeaveInlineCall();

  int32_t TryAdmitTask(const std::function<bool()>& enqueue);

  class ScopedInlineCall {
   public:
    explicit ScopedInlineCall(AppLifecycle& lifecycle);
    ~ScopedInlineCall();
    ScopedInlineCall(const ScopedInlineCall&) = delete;
    ScopedInlineCall& operator=(const ScopedInlineCall&) = delete;

   private:
    AppLifecycle& lifecycle_;
  };

 private:
  mutable std::mutex mutex_;
  AppPhase phase_ = AppPhase::kIdle;
  std::thread::id ui_thread_;
  int inline_call_depth_ = 0;
};

bool ValidFdWatchArgs(int32_t fd, uint32_t interest, ArdiaEngineFdReady ready);

uint32_t ReadyBitsFromPollEvents(uint32_t interest,
                                 bool readable,
                                 bool writable,
                                 bool hup_or_error);

int32_t ValidateWindowSurface(const ArdiaEngineWindowSurface* surface,
                              uint32_t active_display_kind,
                              const void* expected_native_display);

class AttachedWindows {
 public:
  bool Attach(uint64_t handle);
  bool Detach(uint64_t handle);
  bool Contains(uint64_t handle) const;
  std::set<uint64_t> Snapshot() const;
  void Clear();
  size_t Count() const;

 private:
  std::set<uint64_t> handles_;
};

inline constexpr uint64_t kFirstHiddenParent = uint64_t{1} << 62;
inline constexpr uint64_t kHiddenParentEnd = uint64_t{1} << 63;

bool IsHiddenParent(uint64_t handle);

class HiddenParents {
 public:
  std::optional<uint64_t> Mint();

 private:
  uint64_t minted_ = 0;
};

template <typename Hosted>
std::vector<typename Hosted::key_type> PagesOfHiddenParent(const Hosted& hosted,
                                                           uint64_t parent) {
  std::vector<typename Hosted::key_type> pages;
  if (!IsHiddenParent(parent)) {
    return pages;
  }
  for (const auto& [page, state] : hosted) {
    if (state.parent == parent) {
      pages.push_back(page);
    }
  }
  return pages;
}

using FrameRect = ardia::desktop_layout_sync::PixelRect;

std::optional<int> CheckedInt(double value);

std::optional<FrameRect> ScaleFrameRect(double x,
                         double y,
                         double width,
                         double height,
                         bool unit_is_px,
                         double device_scale);

class QuestionExchange {
 public:
  std::optional<std::string> Ask(ArdiaEngineAsk handler,
                                 void* context,
                                 std::string_view question_json);

 private:
  struct AnswerSlot {
    bool answered = false;
    std::string json;
  };
  struct ActiveRegistry;

  static ActiveRegistry& Registry();
  static void ARDIA_CALL OnAnswer(void* context, const char* json);
};

std::string FormatDecimalUint64(uint64_t value);
std::optional<uint64_t> ParseDecimalUint64(std::string_view text);

}

#endif
