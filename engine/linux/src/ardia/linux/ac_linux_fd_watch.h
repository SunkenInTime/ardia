#ifndef ARDIA_LINUX_AC_LINUX_FD_WATCH_H_
#define ARDIA_LINUX_AC_LINUX_FD_WATCH_H_

#include <cstdint>
#include <map>
#include <memory>

#include "ardia/linux/public/ardia_engine_api.h"

namespace ardiacore::linux_app {

class LinuxFdWatchRegistry {
 public:
  LinuxFdWatchRegistry();
  LinuxFdWatchRegistry(const LinuxFdWatchRegistry&) = delete;
  LinuxFdWatchRegistry& operator=(const LinuxFdWatchRegistry&) = delete;
  ~LinuxFdWatchRegistry();

  uint64_t Watch(int32_t fd,
                 uint32_t interest,
                 ArdiaEngineFdReady ready,
                 void* context);
  void Unwatch(uint64_t watch_id);
  void StopAll();
  size_t Count() const;

 private:
  struct Entry;
  uint64_t next_id_ = 0;
  std::map<uint64_t, std::unique_ptr<Entry>> entries_;
};

}

#endif
