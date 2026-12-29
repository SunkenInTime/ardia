#include "ardia/win/page_theme.h"

#include <cassert>
#include <iostream>
#include <memory>
#include <string>

namespace {

using namespace ardia_win::page_theme;

void TestAPageWithoutAThemeColorTakesItsSampledHeader() {
  const std::optional<Sample> shown =
      Shown(std::nullopt, Sample{"#1A2B3C", "header"});
  assert(shown && *shown == (Sample{"#1A2B3C", "header"}));
}

void TestTheSampleOverridesALightMetaTheScriptRejected() {
  const std::optional<Sample> shown =
      Shown(0xffffffffu, Sample{"#121212", "background"});
  assert(shown && *shown == (Sample{"#121212", "background"}));
}

void TestAMetaColorStillShowsBeforeTheFirstSample() {
  const std::optional<Sample> shown = Shown(0xff12abefu, std::nullopt);
  assert(shown && *shown == (Sample{"#12abef", "meta"}));
}

void TestNothingToShowStaysClear() {
  assert(!Shown(std::nullopt, std::nullopt));
}

void TestOnlyHexColorsFromKnownSourcesAreRead() {
  const std::string hex = "#1a2B3c";
  const std::string header = "header";
  assert(Read(&hex, &header) == (Sample{"#1a2B3c", "header"}));
  for (const std::string bad :
       {"red", "#12345", "#1234567", "#12345g", "1a2b3c4", ""}) {
    assert(!Read(&bad, &header));
  }
  for (const std::string bad : {"page", "", "Meta"}) {
    assert(!Read(&hex, &bad));
  }
  assert(!Read(nullptr, &header));
  assert(!Read(&hex, nullptr));
}

void TestAMalformedReportIsIgnoredButAnExplicitClearClears() {
  const std::string hex = "#1A2B3C";
  const std::string header = "header";
  const std::string bad = "red";
  assert(ReadReport(&hex, &header, false) ==
         std::optional<Sample>(Sample{"#1A2B3C", "header"}));
  const std::optional<std::optional<Sample>> cleared =
      ReadReport(nullptr, nullptr, true);
  assert(cleared && !*cleared);
  assert(!ReadReport(&bad, &header, false));
  assert(!ReadReport(nullptr, &header, false));
  assert(!ReadReport(&hex, nullptr, false));
}

struct Frame {};

struct Document {
  std::shared_ptr<Frame*> frame = std::make_shared<Frame*>(nullptr);

  Frame* AsRenderFrameHostIfValid() const { return *frame; }
};

Document Live(Frame* frame) {
  Document document;
  *document.frame = frame;
  return document;
}

void TestEachDocumentShowsOnlyItsOwnSampleAcrossABackForwardReturn() {
  Frame first_frame;
  Frame second_frame;
  const Document first = Live(&first_frame);
  const Document second = Live(&second_frame);
  const Sample red{"#C80000", "header"};
  const Sample blue{"#0000C8", "header"};
  Kept<Document> kept;

  assert(kept.Take(red, first, &first_frame));
  assert(kept.For(&first_frame) == red);
  assert(!kept.Take(red, first, &first_frame));

  assert(!kept.For(&second_frame));
  assert(!kept.Take(red, first, &second_frame));
  assert(kept.Take(blue, second, &second_frame));
  assert(kept.For(&second_frame) == blue);

  assert(!kept.For(&first_frame));
  assert(kept.Take(red, first, &first_frame));
  assert(kept.For(&first_frame) == red);
  assert(!kept.For(&second_frame));
}

void TestASampleDiesWithItsDocument() {
  Frame frame;
  const Document document = Live(&frame);
  Kept<Document> kept;
  assert(kept.Take(Sample{"#102030", "background"}, document, &frame));
  *document.frame = nullptr;
  assert(!kept.For(&frame));
  assert(!kept.Take(Sample{"#102030", "background"}, document, &frame));
  assert(!kept.Take(Sample{"#102030", "background"}, Live(&frame),
                    static_cast<Frame*>(nullptr)));
}

void TestAnExplicitClearDropsTheSample() {
  Frame frame;
  const Document document = Live(&frame);
  Kept<Document> kept;
  assert(kept.Take(Sample{"#102030", "header"}, document, &frame));
  assert(kept.Take(std::nullopt, document, &frame));
  assert(!kept.For(&frame));
  assert(!kept.Take(std::nullopt, document, &frame));
}

void TestMetaHexDropsAlpha() {
  assert(MetaHex(0x80010203u) == "#010203");
  assert(MetaHex(0xff000000u) == "#000000");
}

}

int main() {
  TestAPageWithoutAThemeColorTakesItsSampledHeader();
  TestTheSampleOverridesALightMetaTheScriptRejected();
  TestAMetaColorStillShowsBeforeTheFirstSample();
  TestNothingToShowStaysClear();
  TestOnlyHexColorsFromKnownSourcesAreRead();
  TestAMalformedReportIsIgnoredButAnExplicitClearClears();
  TestEachDocumentShowsOnlyItsOwnSampleAcrossABackForwardReturn();
  TestASampleDiesWithItsDocument();
  TestAnExplicitClearDropsTheSample();
  TestMetaHexDropsAlpha();
  std::cout << "page_theme_test passed\n";
  return 0;
}
