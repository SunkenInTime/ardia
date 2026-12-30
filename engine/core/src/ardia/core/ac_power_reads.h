#ifndef ARDIA_CORE_AC_POWER_READS_H_
#define ARDIA_CORE_AC_POWER_READS_H_

#include <optional>
#include <utility>

namespace ardiacore {

class PowerReads {
 public:
  bool Ask() {
    asked_again_ = reading_;
    return !std::exchange(reading_, true);
  }

  bool Answer(std::optional<bool> on_battery) {
    known_ = known_ || on_battery.has_value();
    on_battery_ = on_battery.value_or(on_battery_.value_or(false));
    reading_ = false;
    return std::exchange(asked_again_, false);
  }

  bool on_battery() const { return on_battery_.value_or(true); }

  bool NeedsRefresh(bool registered) const { return !known_ || !registered; }

 private:
  std::optional<bool> on_battery_;
  bool known_ = false;
  bool reading_ = false;
  bool asked_again_ = false;
};

}

#endif
