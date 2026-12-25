#pragma once
#include <string>
class ContentSettingsPattern {
 public:
  ContentSettingsPattern() = default;
  explicit ContentSettingsPattern(std::string spec) : spec_(std::move(spec)) {}
  std::string ToString() const { return spec_; }

 private:
  std::string spec_;
};
