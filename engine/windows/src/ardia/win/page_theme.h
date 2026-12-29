#ifndef ARDIA_WIN_PAGE_THEME_H_
#define ARDIA_WIN_PAGE_THEME_H_

#include <cstdint>
#include <cstdio>
#include <optional>
#include <string>
#include <string_view>
#include <utility>

namespace ardia_win::page_theme {

struct Sample {
  std::string color;
  std::string source;

  bool operator==(const Sample&) const = default;
};

inline bool HexColor(std::string_view color) {
  if (color.size() != 7 || color[0] != '#') {
    return false;
  }
  for (char c : color.substr(1)) {
    const bool digit = c >= '0' && c <= '9';
    const bool lower = c >= 'a' && c <= 'f';
    const bool upper = c >= 'A' && c <= 'F';
    if (!digit && !lower && !upper) {
      return false;
    }
  }
  return true;
}

inline bool KnownSource(std::string_view source) {
  return source == "meta" || source == "header" || source == "background";
}

inline std::optional<Sample> Read(const std::string* color,
                                  const std::string* source) {
  if (!color || !source || !HexColor(*color) || !KnownSource(*source)) {
    return std::nullopt;
  }
  return Sample{*color, *source};
}

inline std::optional<std::optional<Sample>> ReadReport(
    const std::string* color,
    const std::string* source,
    bool cleared) {
  if (cleared) {
    return std::optional<Sample>();
  }
  if (std::optional<Sample> sample = Read(color, source)) {
    return sample;
  }
  return std::nullopt;
}

inline std::string MetaHex(uint32_t argb) {
  char text[8];
  std::snprintf(text, sizeof(text), "#%02x%02x%02x",
                static_cast<unsigned>((argb >> 16) & 0xff),
                static_cast<unsigned>((argb >> 8) & 0xff),
                static_cast<unsigned>(argb & 0xff));
  return text;
}

inline std::optional<Sample> Shown(std::optional<uint32_t> meta,
                                   const std::optional<Sample>& sampled) {
  if (sampled) {
    return sampled;
  }
  if (meta) {
    return Sample{MetaHex(*meta), "meta"};
  }
  return std::nullopt;
}

template <typename Document>
class Kept {
 public:
  template <typename Frame>
  bool Take(std::optional<Sample> sample, Document document, Frame* current) {
    if (!current || document.AsRenderFrameHostIfValid() != current ||
        sample == For(current)) {
      return false;
    }
    sample_ = std::move(sample);
    document_ = std::move(document);
    return true;
  }

  template <typename Frame>
  std::optional<Sample> For(Frame* current) const {
    if (!sample_ || !current ||
        document_.AsRenderFrameHostIfValid() != current) {
      return std::nullopt;
    }
    return sample_;
  }

 private:
  std::optional<Sample> sample_;
  Document document_;
};

}

#endif
