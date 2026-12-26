import assert from "node:assert/strict";
import { execFile } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

const read = (path) => readFileSync(new URL(`../../../${path}`, import.meta.url), "utf8");
const between = (text, start, end) => {
  const from = text.indexOf(start);
  assert.notEqual(from, -1, start);
  const to = text.indexOf(end, from);
  assert.notEqual(to, -1, end);
  return text.slice(from, to + end.length);
};
const menu = read("engine/ardiacore/src/ardia/core/ac_context_menu.mm");
const patch = read("engine/patches/chromium-mac-page-menu-without-spelling-wait.patch");
const after = patch.slice(patch.indexOf("\n--- a/")).split("\n").filter((line) => /^[ +](?!\+\+ )/.test(line)).map((line) => line.slice(1)).join("\n");

const ask = between(read("engine/ardiacore/src/ardia/core/ac_context_menu_learned_word.mm"), "void AskForLearnedWord(", "\n}\n");

const limit = between(menu, "constexpr base::TimeDelta kLearnedWordAnswerTimeout", ";\n");
const waiting = between(menu, "  void OnGetAllAvailableFormats(", "    base::OnceCallback<void(std::unique_ptr<RenderViewContextMenuBase>)> callback;\n  };\n");
const offered = between(after, "bool RenderViewContextMenuMac::MayOfferRemoveFromDictionary(", "\n}\n");
const answer = between(after, "  const auto answered = params.properties.find(", ";\n") + between(after, "  bool is_user_added_word =\n", "trimmed_text)) ||\n");

const program = (waiting) => `
#include <cstdint>
#include <cstdio>
#include <deque>
#include <functional>
#include <map>
#include <memory>
#include <optional>
#include <string>
#include <vector>
template <class T> struct Once {
  std::shared_ptr<std::function<T>> run;
  Once() = default;
  template <class F> Once(F f) : run(std::make_shared<std::function<T>>(std::move(f))) {}
  Once(Once&&) = default;
  Once& operator=(Once&&) = default;
  template <class... A> void Run(A&&... a) && { auto now = std::move(run); (*now)(std::forward<A>(a)...); }
};
struct Url { bool given = false; bool is_empty() const { return !given; } };
namespace blink::mojom { enum class FormControlType { kInputPassword, kInputText }; }
namespace content {
struct RenderFrameHost { static RenderFrameHost* FromID(int); bool IsActive() const; };
using GlobalRenderFrameHostId = int;
struct ContextMenuParams {
  std::u16string selection_text, misspelled_word;
  Url link_url;
  blink::mojom::FormControlType form_control_type = blink::mojom::FormControlType::kInputText;
  std::map<std::string, std::string> properties;
};
}
static bool frame_open = true, frame_kept = false;
content::RenderFrameHost* content::RenderFrameHost::FromID(int) { static RenderFrameHost one; return frame_open || frame_kept ? &one : nullptr; }
bool content::RenderFrameHost::IsActive() const { return frame_open; }
struct RenderViewContextMenuBase { int page; bool learned; };
struct RenderViewContextMenuMac {
  static constexpr char kUserAddedWordProperty[] = "ardia_user_added_word";
  static bool MayOfferRemoveFromDictionary(const content::ContextMenuParams& params);
};
${offered}
namespace ui {
struct ClipboardFormatType { static ClipboardFormatType PlainTextType() { return {}; } };
}
struct NSSpellChecker {};
static NSSpellChecker* SharedSpellChecker() { static NSSpellChecker one; return &one; }
static int asked, asked_on_main;
static bool HasLearnedWord(NSSpellChecker*, const std::u16string& word) { asked++; return word == u"added"; }
static std::deque<std::function<void()>> answers;
#define FROM_HERE 0
namespace base {
template <class T> struct flat_set { bool contains(T) const { return true; } };
template <class T> using OnceCallback = Once<T>;
constexpr int TRIM_ALL = 0;
std::u16string TrimWhitespace(std::u16string s, int) {
  while (!s.empty() && s.front() == u' ') s.erase(0, 1);
  while (!s.empty() && s.back() == u' ') s.pop_back();
  return s;
}
struct TimeDelta { int ms; };
constexpr TimeDelta Seconds(int s) { return {s * 1000}; }
struct MayBlock {};
enum class TaskPriority { USER_BLOCKING };
enum class TaskShutdownBehavior { CONTINUE_ON_SHUTDOWN };
struct Traits { MayBlock block; TaskPriority priority; TaskShutdownBehavior shutdown; };
template <class T> T* Unretained(T* one) { return one; }
template <class C> auto BindOnce(void (C::*act)(uint64_t, bool), C* one, uint64_t id, bool learned) { return std::function<void()>([=] { (one->*act)(id, learned); }); }
template <class C> auto BindOnce(void (C::*act)(uint64_t, bool), C* one, uint64_t id) { return std::function<void(bool)>([=](bool learned) { (one->*act)(id, learned); }); }
inline auto BindOnce(bool (*ask)(NSSpellChecker*, const std::u16string&), NSSpellChecker* checker, std::u16string word) { return std::function<bool()>([=] { return ask(checker, word); }); }
struct OneShotTimer {
  std::function<void()> act;
  void Start(int, TimeDelta, std::function<void()> then) { act = std::move(then); }
  void Stop() { act = nullptr; }
};
struct ThreadPool { static void PostTaskAndReplyWithResult(int, Traits, std::function<bool()> ask, OnceCallback<void(bool)> reply) { auto held = std::make_shared<OnceCallback<void(bool)>>(std::move(reply)); answers.push_back([=] { std::move(*held).Run(ask()); }); } };
template <class T> struct WeakPtrFactory { T* one; T* GetWeakPtr() { return one; } };
}
${ask}
${limit}
struct Shown { int page; bool built, learned; };
static std::vector<Shown> shown;
struct ACViewDelegate {
${waiting}
  std::unique_ptr<RenderViewContextMenuBase> BuildMenu(content::RenderFrameHost&, const content::ContextMenuParams& params) {
    struct Service { int platform_spell_checker() { return 0; } } service, *spellcheck_service = &service;
    struct spellcheck_platform { static bool IsUserAddedWord(int, const std::u16string&) { asked_on_main++; return false; } };
    const std::u16string trimmed_text = base::TrimWhitespace(params.selection_text, base::TRIM_ALL);
    bool offers = false;
    if (RenderViewContextMenuMac::MayOfferRemoveFromDictionary(params) && !trimmed_text.empty()) {
    ${answer} false;
      offers = is_user_added_word;
    }
    return std::make_unique<RenderViewContextMenuBase>(RenderViewContextMenuBase{0, offers});
  }
  bool paste_and_match_style_enabled_ = false;
  uint64_t last_menu_ = 0;
  std::optional<WaitingMenu> waiting_menu_;
  base::OneShotTimer learned_word_timer_;
  base::WeakPtrFactory<ACViewDelegate> weak_factory_{this};
};
static void Click(ACViewDelegate& view, int page, content::ContextMenuParams params) {
  view.OnGetAllAvailableFormats(1, params, Once<void(std::unique_ptr<RenderViewContextMenuBase>)>([page](std::unique_ptr<RenderViewContextMenuBase> menu) { shown.push_back({page, menu != nullptr, menu && menu->learned}); }), {});
}
int main() {
  const int kinds = 6, length = 6;
  long total = 1, runs = 0, missing = 0, twice = 0, wrong = 0, late = 0, silent = 0;
  for (int i = 0; i < length; i++) total *= kinds;
  for (bool kept : {false, true}) for (long code = 0; code < total; code++) {
    frame_kept = kept;
    ACViewDelegate view;
    answers.clear();
    shown.clear();
    frame_open = true;
    std::vector<bool> added;
    std::vector<int> times;
    bool limited = false;
    for (long i = 0, c = code; i < length; i++, c /= kinds) {
      const size_t before = shown.size();
      switch (c % kinds) {
        case 0: case 1: added.push_back(c % kinds == 0); Click(view, int(added.size()) - 1, {.selection_text = c % kinds ? u"other" : u" added "}); break;
        case 2: if (!answers.empty()) { auto next = answers.front(); answers.pop_front(); next(); } break;
        case 3: if (!answers.empty()) { auto next = answers.back(); answers.pop_back(); next(); } break;
        case 4: if (view.learned_word_timer_.act) { auto act = view.learned_word_timer_.act; limited = true; act(); } break;
        case 5: frame_open = !frame_open; break;
      }
      for (size_t n = before; n < shown.size(); n++) {
        late += shown[n].page != int(added.size()) - 1;
        wrong += shown[n].built != frame_open || (shown[n].learned && !added[shown[n].page]) || (shown[n].built && !limited && shown[n].learned != added[shown[n].page]);
      }
      if (c % kinds < 2) limited = false;
    }
    if (view.learned_word_timer_.act) { auto act = view.learned_word_timer_.act; act(); }
    long opened = 0;
    for (const Shown& one : shown) opened += one.page == int(added.size()) - 1;
    silent += !added.empty() && opened != 1;
    while (!answers.empty()) { auto next = answers.front(); answers.pop_front(); next(); }
    times.resize(added.size());
    for (const Shown& one : shown) times[one.page]++;
    for (int n : times) twice += n > 1;
    missing += !added.empty() && times.back() != 1;
    runs++;
  }
  frame_open = true;
  asked = 0;
  shown.clear();
  answers.clear();
  ACViewDelegate view;
  Click(view, 0, {.selection_text = u"added", .link_url = {true}});
  Click(view, 1, {.selection_text = u"added", .misspelled_word = u"added"});
  Click(view, 2, {.selection_text = u"added", .form_control_type = blink::mojom::FormControlType::kInputPassword});
  Click(view, 3, {.selection_text = u"   "});
  Click(view, 4, {});
  const int needless = asked + int(answers.size()), at_once = int(shown.size());
  printf("%ld %ld %ld %ld %ld %d %d %d %d %ld", runs, missing, twice, wrong, late, needless, at_once, asked_on_main, kLearnedWordAnswerTimeout.ms, silent);
}
`;

function run(waiting) {
  const scratch = mkdtempSync(join(tmpdir(), "ardia-page-menu-"));
  const binary = join(scratch, "menu");
  return new Promise((resolve, reject) => {
    const compile = execFile(process.env.CXX ?? "c++", ["-std=c++20", "-O1", "-x", "c++", "-", "-o", binary], { timeout: 60_000 }, (error) => {
      if (error) return reject(error);
      execFile(binary, { encoding: "utf8", timeout: 60_000 }, (failed, output) => (failed ? reject(failed) : resolve(output.split(" ").map(Number))));
    });
    compile.stdin.end(program(waiting));
  }).finally(() => rmSync(scratch, { recursive: true, force: true }));
}
const without = (from, to) => {
  assert.ok(waiting.includes(from), from);
  return waiting.replace(from, to);
};

test("a page's menu opens once for the last click, with the right answer or without one after the time limit", { skip: process.platform !== "darwin" && "macOS only" }, async () => {
  const [now, anyAnswer, noLimit, anyPage] = await Promise.all([
    run(waiting),
    run(without("menu != last_menu_ || !waiting_menu_", "!waiting_menu_")),
    run(without("    learned_word_timer_.Start(", "    if (false) learned_word_timer_.Start(")),
    run(without(" || !frame->IsActive()", "")),
  ]);
  const [runs, missing, twice, wrong, late, needless, atOnce, askedOnMain, ms, silent] = now;
  assert.equal(runs, 2 * 6 ** 6, "every order of six clicks, answers, time limits and pages that close or stay in the back-forward cache");
  assert.deepEqual({ missing, twice, wrong, late, askedOnMain }, { missing: 0, twice: 0, wrong: 0, late: 0, askedOnMain: 0 });
  assert.deepEqual({ needless, atOnce }, { needless: 0, atOnce: 5 }, "a link, a misspelled word, a password field, spaces and no selection ask nothing and open at once");
  assert.ok(ms >= 600 && ms <= 1000, "the first question of a session takes up to about 500 ms, and the item must not go missing then");
  assert.equal(silent, 0, "if the spelling service never answers, the time limit opens the menu");
  assert.ok(noLimit[9] > 0, "without the limit a silent service means no menu");
  assert.ok(anyAnswer[3] > 0, "an answer for an earlier click must not count for the next one");
  assert.ok(anyPage[3] > 0, "a page the person has left gets no menu");
  assert.equal(noLimit[1], 0, "without the limit the menu still opens once the answer comes");
});
