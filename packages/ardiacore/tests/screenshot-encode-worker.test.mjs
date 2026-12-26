import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

const patch = readFileSync(new URL("../../../engine/patches/chromium-devtools-screenshot-encoded-on-worker.patch", import.meta.url), "utf8");
const after = patch.slice(patch.indexOf("\n--- a/")).split("\n").filter((line) => /^[ +](?!\+\+ )/.test(line)).map((line) => line.slice(1)).join("\n");
const added = patch.split("\n").filter((line) => /^\+(?!\+\+ )/.test(line)).map((line) => line.slice(1)).join("\n");
const helpers = after.match(/std::optional<std::vector<uint8_t>> EncodeScreenshot\([^]+?\n\}\n\nvoid AnswerScreenshot\([^]+?\n\}/)[0];
const capture = after.match(/  gfx::Size cropped_size = [^]+?\n\}/)[0].slice(0, -2);

const program = (body) => `
  #include <cstdint>
  #include <cstdio>
  #include <deque>
  #include <functional>
  #include <memory>
  #include <optional>
  #include <string>
  #include <utility>
  #include <vector>
  using Bytes = std::vector<uint8_t>;
  bool on_worker = false;
  namespace gfx {
  struct Size {
    int w = 0, h = 0;
    int width() const { return w; }
    int height() const { return h; }
    bool IsEmpty() const { return !w || !h; }
    bool operator==(const Size&) const = default;
  };
  }
  struct SkBitmap { int w, h; uint8_t id; };
  struct SkBitmapOperations {
    static SkBitmap CreateTiledBitmap(const SkBitmap& from, int, int, int w, int h) {
      if (!on_worker) printf("cropped-on-ui ");
      return {w, h, from.id};
    }
  };
  struct Encoder {
    std::optional<Bytes> Run(const SkBitmap& bitmap) const {
      if (!on_worker) printf("encoded-on-ui ");
      if (!bitmap.id) return std::nullopt;
      return Bytes{bitmap.id, uint8_t(bitmap.w), uint8_t(bitmap.h)};
    }
  };
  using BitmapEncoder = Encoder;
  struct Binary { Bytes bytes; static Binary fromVector(Bytes b) { return {std::move(b)}; } };
  struct Response { static std::string ServerError(std::string text) { return text; } };
  struct Session { bool open = true; };
  namespace Page { struct Backend { struct CaptureScreenshotCallback {
    std::shared_ptr<Session> session;
    void sendSuccess(Binary b) { if (session->open && !on_worker) printf("%d:%dx%d ", b.bytes[0], b.bytes[1], b.bytes[2]); }
    void sendFailure(std::string) { if (session->open && !on_worker) printf("failed "); }
  }; }; }
  #define FROM_HERE 0
  namespace base {
  template <typename F, typename... Bound>
  auto BindOnce(F f, Bound&&... bound) {
    return [f, held = std::make_shared<std::tuple<std::decay_t<Bound>...>>(std::forward<Bound>(bound)...)](auto&&... rest) {
      return std::apply([&](auto&... first) { return f(std::move(first)..., std::forward<decltype(rest)>(rest)...); }, *held);
    };
  }
  }
  std::deque<std::pair<std::function<std::optional<Bytes>()>, std::function<void(std::optional<Bytes>)>>> jobs;
  struct Runner {
    void PostTaskAndReplyWithResult(int, std::function<std::optional<Bytes>()> work, std::function<void(std::optional<Bytes>)> reply) { jobs.emplace_back(work, reply); }
  };
  struct { Runner* Get() { static Runner runner; return &runner; } } g_screenshot_encoding;
  ${helpers}
  struct Image {
    SkBitmap bitmap;
    gfx::Size size;
    gfx::Size Size() const { return size; }
    const SkBitmap* ToSkBitmap() const { return &bitmap; }
  };
  struct Request {
    gfx::Size requested_image_size;
    Encoder encoder;
    std::unique_ptr<Page::Backend::CaptureScreenshotCallback> callback;
  };
  void Captured(std::unique_ptr<Request> request, const Image& image) {
    ${body}
  }
  int main() {
    auto stays = std::make_shared<Session>(), closes = std::make_shared<Session>();
    auto take = [](int id, std::shared_ptr<Session> session, gfx::Size pixels, gfx::Size points, gfx::Size wanted) {
      auto request = std::make_unique<Request>();
      request->requested_image_size = wanted;
      request->callback.reset(new Page::Backend::CaptureScreenshotCallback{session});
      Captured(std::move(request), Image{{pixels.w, pixels.h, uint8_t(id)}, points});
    };
    take(1, stays, {90, 80}, {90, 80}, {});
    take(2, closes, {10, 10}, {10, 10}, {});
    take(3, stays, {90, 80}, {90, 80}, {50, 40});
    take(4, stays, {90, 80}, {45, 40}, {45, 40});
    take(0, stays, {10, 10}, {10, 10}, {});
    printf("| ");
    closes->open = false;
    while (!jobs.empty()) {
      auto [work, reply] = std::move(jobs.front());
      jobs.pop_front();
      on_worker = true;
      auto bytes = work();
      on_worker = false;
      reply(std::move(bytes));
    }
  }
`;

function run(body) {
  const scratch = mkdtempSync(join(tmpdir(), "ardia-screenshots-"));
  try {
    const binary = join(scratch, "screenshots");
    execFileSync(process.env.CXX ?? "c++", ["-std=c++20", "-x", "c++", "-", "-o", binary], { input: program(body), timeout: 60_000 });
    return execFileSync(binary, { encoding: "utf8" }).trim();
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

test("screenshots are cropped and encoded on a worker, answered in order, and a closed session gets nothing", () => {
  assert.equal(run(capture), "| 1:90x80 3:50x40 4:90x80 failed");
  const inline = "AnswerScreenshot(std::move(request->callback), EncodeScreenshot(*image.ToSkBitmap(), {}, request->encoder));";
  assert.match(run(inline), /encoded-on-ui/, "the test sees an encode on the UI thread");
  const croppedFirst = `SkBitmap cropped = SkBitmapOperations::CreateTiledBitmap(*image.ToSkBitmap(), 0, 0, 1, 1);\n${capture}`;
  assert.match(run(croppedFirst), /cropped-on-ui/, "the test sees a crop on the UI thread");
});

test("one sequence encodes for the whole browser, so answers can't overtake each other", () => {
  assert.match(added, /base::LazyThreadPoolSequencedTaskRunner g_screenshot_encoding =/);
  assert.doesNotMatch(added, /ThreadPool::PostTask/);
  assert.match(patch, /^-\s+encoded_bitmap = request->encoder\.Run\(bitmap\);$/m, "Chromium's encode on the UI thread is gone");
});
