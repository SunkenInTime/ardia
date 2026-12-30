#include <cassert>
#include <deque>
#include <optional>
#include <string>
#include <utility>

struct ProfileState {};
struct Pixels {
  int rows = 32;
  int height() const { return rows; }
};
struct SkBitmap {
  Pixels* ref;
  int offset = 0;
  int format = 1;
  bool immutable = true;
  bool isImmutable() const { return immutable; }
  Pixels* pixelRef() const { return ref; }
  int getPixels() const { return offset; }
  int info() const { return format; }
  int stride = 128;
  int rowBytes() const { return stride; }
};
namespace gfx {
struct PNGCodec {
  static inline int calls = 0;
  static inline bool fail = false;
  static std::optional<std::string> EncodeBGRASkBitmap(const SkBitmap&, bool discard) {
    assert(!discard);
    ++calls;
    if (fail) return {};
    return std::to_string(calls);
  }
};
}
namespace base {
std::string Base64Encode(std::string png) { return png; }
}

#include "icons.h"

int main() {
  ActionIcons icons, other;
  Pixels pixels, replacement;
  SkBitmap bitmap{&pixels};
  for (int i = 0; i < 1000; ++i) {
    assert(icons.Encode(bitmap) == "data:image/png;base64,1");
  }
  assert(gfx::PNGCodec::calls == 1);
  assert(other.Encode(bitmap) == "data:image/png;base64,2");
  assert(icons.Encode({&replacement}) == "data:image/png;base64,3");
  assert(icons.Encode({&pixels, 1}) == "data:image/png;base64,4");
  assert(icons.Encode({&pixels, 0, 2}) == "data:image/png;base64,5");
  assert(icons.Encode(bitmap) == "data:image/png;base64,1");
  bitmap.immutable = false;
  assert(icons.Encode(bitmap) == "data:image/png;base64,6");
  assert(icons.Encode(bitmap) == "data:image/png;base64,7");
  gfx::PNGCodec::fail = true;
  assert(icons.Encode({&pixels, 2}).empty());
  gfx::PNGCodec::fail = false;
  assert(icons.Encode({&pixels, 2}) == "data:image/png;base64,9");
  Pixels large{129};
  for (SkBitmap oversized : {SkBitmap{&large}, SkBitmap{&pixels, 0, 1, true, 516}}) {
    auto url = icons.Encode(oversized);
    assert(url != icons.Encode(oversized));
  }
  for (int i = 3; i < 40; ++i) icons.Encode({&pixels, i});
  assert(icons.Encode({&pixels}) != "data:image/png;base64,1");
}
