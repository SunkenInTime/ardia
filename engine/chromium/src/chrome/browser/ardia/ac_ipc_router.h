// Copyright 2026 Ardia. Apache-2.0.

#ifndef CHROME_BROWSER_ARDIA_AC_IPC_ROUTER_H_
#define CHROME_BROWSER_ARDIA_AC_IPC_ROUTER_H_

#include <cstdint>
#include <string>

#include "chrome/browser/ardia/ac_ipc_frame.h"

namespace ardia::ipc {

enum class Routed { kHandled, kRefused, kShutdown };

class Router {
 public:
  explicit Router(uint64_t epoch) : encoder_(epoch) {}
  virtual ~Router() = default;

  Routed Route(const Frame& frame);

 protected:
  const FrameEncoder& encoder() const { return encoder_; }

  virtual void Send(std::string frame) = 0;
  virtual bool NavigateTab(uint64_t tab, const std::string& url) = 0;
  virtual void ResizeTab(uint64_t tab, int width, int height) = 0;
  virtual void CloseTab(uint64_t tab) = 0;

 private:
  bool Resized(const Resize& resize);

  const FrameEncoder encoder_;
};

}

#endif
