#pragma once
#include <cassert>
#include <cstddef>
#include <cstdint>
#include <string>

namespace base {

template <typename T>
class span {
 public:
  span(T* data, size_t size) : data_(data), size_(size) {}
  T* data() const { return data_; }
  size_t size() const { return size_; }
  span subspan(size_t offset) const {
    assert(offset <= size_);
    return span(data_ + offset, size_ - offset);
  }

 private:
  T* data_;
  size_t size_;
};

inline span<uint8_t> as_writable_byte_span(std::string& text) {
  return span<uint8_t>(reinterpret_cast<uint8_t*>(text.data()), text.size());
}

inline span<const uint8_t> as_byte_span(const std::string& text) {
  return span<const uint8_t>(reinterpret_cast<const uint8_t*>(text.data()), text.size());
}

}
