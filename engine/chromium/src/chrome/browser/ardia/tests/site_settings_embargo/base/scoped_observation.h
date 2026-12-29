#pragma once
namespace base {
template <typename Source, typename Observer>
class ScopedObservation {
 public:
  explicit ScopedObservation(Observer* observer) : observer_(observer) {}
  ~ScopedObservation() { Reset(); }
  void Observe(Source* source) {
    Reset();
    source_ = source;
    if (source_) source_->AddObserver(observer_);
  }
  void Reset() {
    if (source_) {
      source_->RemoveObserver(observer_);
      source_ = nullptr;
    }
  }

 private:
  Observer* observer_;
  Source* source_ = nullptr;
};
}
