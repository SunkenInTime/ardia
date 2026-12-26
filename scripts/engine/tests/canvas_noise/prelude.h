#ifndef ARDIA_CANVAS_NOISE_PRELUDE_H_
#define ARDIA_CANVAS_NOISE_PRELUDE_H_

#include <algorithm>
#include <array>
#include <bit>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <limits>
#include <optional>
#include <span>
#include <type_traits>
#include <utility>
#include <vector>

namespace base {

template <typename T, std::size_t N = std::dynamic_extent>
class span : public std::span<T, N> {
 public:
  using Base = std::span<T, N>;
  using Base::Base;
  span(Base other) : Base(other) {}
  template <typename U, std::size_t M>
    requires std::is_convertible_v<std::span<U, M>, Base>
  span(span<U, M> other) : Base(other) {}

  T& operator[](std::size_t i) const { return *subspan(i, 1).data(); }

  span<T> first(std::size_t count) const { return subspan(0, count); }
  span<T> subspan(std::size_t offset) const { return subspan(offset, this->size() - offset); }
  span<T> subspan(std::size_t offset, std::size_t count) const {
    if (offset > this->size() || count > this->size() - offset) {
      std::abort();
    }
    return std::span<T>(this->data() + offset, count);
  }
  template <std::size_t Count>
  span<T, Count> first() const {
    return subspan<0, Count>();
  }
  template <std::size_t Offset, std::size_t Count>
  span<T, Count> subspan() const {
    return std::span<T, Count>(subspan(Offset, Count).data(), Count);
  }

  void copy_from(span<const T, N> other) const {
    if (other.size() != this->size()) {
      std::abort();
    }
    std::ranges::copy(other, this->data());
  }
};

template <typename T, std::size_t N>
span(std::array<T, N>&) -> span<T, N>;
template <typename T>
span(std::vector<T>&) -> span<T>;
template <typename T>
span(const std::vector<T>&) -> span<const T>;

inline uint32_t U32FromLittleEndian(span<const uint8_t, 4> bytes) {
  return static_cast<uint32_t>(bytes[0]) | (static_cast<uint32_t>(bytes[1]) << 8) |
         (static_cast<uint32_t>(bytes[2]) << 16) | (static_cast<uint32_t>(bytes[3]) << 24);
}

template <typename T>
span<uint8_t> as_writable_byte_span(std::vector<T>& values) {
  return std::span<uint8_t>(reinterpret_cast<uint8_t*>(values.data()), values.size() * sizeof(T));
}

template <typename Dst, typename Src>
Dst checked_cast(Src value) {
  if (!std::in_range<Dst>(value)) {
    std::abort();
  }
  return static_cast<Dst>(value);
}

template <typename T>
class CheckedNumeric {
 public:
  CheckedNumeric(T value) : value_(value) {}
  CheckedNumeric& operator*=(T factor) {
    if (__builtin_mul_overflow(value_, factor, &value_)) {
      std::abort();
    }
    return *this;
  }
  T ValueOrDie() const { return value_; }

 private:
  T value_;
};

}

using SkHalf = uint16_t;

enum SkColorType {
  kRGBA_8888_SkColorType,
  kBGRA_8888_SkColorType,
  kRGBA_F16_SkColorType,
  kRGBA_F32_SkColorType,
};

using wtf_size_t = uint32_t;

template <typename T>
using Vector = std::vector<T>;

#define DCHECK(condition) \
  do {                    \
    if (!(condition)) {   \
      std::abort();       \
    }                     \
  } while (false)

#define CHECK_EQ(left, right) DCHECK((left) == (right))

struct Unreachable {
  template <typename T>
  const Unreachable& operator<<(const T&) const {
    std::abort();
  }
};

#define NOTREACHED() Unreachable()

template <typename Bytes>
std::array<float, 4> LoadHalfFloatPixel(Bytes) {
  std::abort();
}

template <typename Bytes>
void StoreHalfFloatPixel(Bytes, const std::array<float, 4>&) {
  std::abort();
}

template <typename Bytes>
std::array<float, 4> LoadFloatPixel(Bytes) {
  std::abort();
}

template <typename Bytes>
void StoreFloatPixel(Bytes, const std::array<float, 4>&) {
  std::abort();
}

class HeliumNoiseToken {
 public:
  explicit HeliumNoiseToken(uint64_t value) : value_(value) {}
  uint64_t Value() const { return value_; }

 private:
  uint64_t value_;
};

class HeliumNoiseHash {
 public:
  explicit HeliumNoiseHash(uint64_t seed) : state_(seed) {}
  explicit HeliumNoiseHash(HeliumNoiseToken token) : state_(token.Value()) {}

  void Update(uint64_t value) {
    state_ = (state_ ^ value) * 0x00000100000001b3;
    remaining_bits_ = 64;
  }

  int GetValueBelow(const int max_value) {
    if (max_value <= 0) {
      return 0;
    }
    ++draws_;
    const int bits = std::bit_width(static_cast<uint64_t>(max_value));
    DCHECK(remaining_bits_ >= bits);
    const int value = static_cast<int>((state_ >> (64 - remaining_bits_)) % static_cast<uint64_t>(max_value));
    remaining_bits_ -= bits;
    return value;
  }

  int draws() const { return draws_; }

  bool operator==(const HeliumNoiseHash&) const = default;

 private:
  uint64_t state_;
  int remaining_bits_ = 64;
  int draws_ = 0;
};

namespace gfx {

class Rect {
 public:
  Rect() = default;
  Rect(int x, int y, int width, int height) : x_(x), y_(y), width_(width), height_(height) {}
  int x() const { return x_; }
  int y() const { return y_; }
  int width() const { return width_; }
  int height() const { return height_; }
  int right() const { return x_ + width_; }
  int bottom() const { return y_ + height_; }
  bool Contains(int x, int y) const { return x >= x_ && x < right() && y >= y_ && y < bottom(); }

 private:
  int x_ = 0;
  int y_ = 0;
  int width_ = 0;
  int height_ = 0;
};

inline Rect IntersectRects(const Rect& a, const Rect& b) {
  const int left = std::max(a.x(), b.x());
  const int top = std::max(a.y(), b.y());
  const int width = std::min(a.right(), b.right()) - left;
  const int height = std::min(a.bottom(), b.bottom()) - top;
  return width > 0 && height > 0 ? Rect(left, top, width, height) : Rect();
}

}

#endif
