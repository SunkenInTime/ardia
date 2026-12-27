#include <cstdio>
#include <cstdlib>
#include <deque>
#include <map>
#include <memory>
#include <set>
#include <string>
#include <vector>

#include "ardia/desktop/ac_desktop_page_in_use.h"
#include "content/public/browser/navigation_handle.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/web_contents_observer.h"

namespace {

using ardia::desktop::PageAnswersForm;
using ardia::desktop::WatchPostedDocuments;

enum Step {
  kPost,
  kPostThatRedirects,
  kVisit,
  kPushState,
  kReplaceState,
  kFragment,
  kBack,
  kBackFromCache,
  kForward,
  kForwardFromCache,
  kReload,
  kDiscardAndWake,
  kRestore,
  kPostInFrame,
  kPostThatDownloads,
  kStartWatching,
  kSteps,
};

const char* const kNames[] = {
    "post",         "post that redirects", "visit",
    "pushState",    "replaceState",        "#",
    "back",         "back from cache",     "forward",
    "forward from cache", "reload",        "discard and wake",
    "restore",      "post in a frame",     "post that downloads",
    "start watching",
};

struct Document {
  content::RenderFrameHost frame;
  int sequence = 0;
  bool from_post = false;
  bool method_is_post = false;
};

struct Entry {
  int sequence = 0;
  bool post = false;
  std::shared_ptr<Document> cached;
};

class Tab {
 public:
  explicit Tab(bool watched) : watched_(watched) {
    contents_ = std::make_unique<content::WebContents>();
    entries_.push_back({++sequences_, false, nullptr});
    Load(false);
    if (watched_) {
      WatchPostedDocuments(contents_.get());
    }
  }

  bool Do(Step step) {
    switch (step) {
      case kPost:
        Open(true);
        return true;
      case kPostThatRedirects:
      case kVisit:
        Open(false);
        return true;
      case kPushState:
        document_->method_is_post = false;
        AddEntry(document_->sequence, false);
        Tell({.same_document = true});
        return true;
      case kReplaceState:
        document_->method_is_post = false;
        entries_[at_].post = false;
        Tell({.same_document = true});
        return true;
      case kFragment:
        AddEntry(document_->sequence, document_->method_is_post);
        Tell({.post = document_->method_is_post, .same_document = true});
        return true;
      case kBack:
        return at_ > 0 && Go(at_ - 1, false);
      case kBackFromCache:
        return at_ > 0 && Go(at_ - 1, true);
      case kForward:
        return at_ + 1 < entries_.size() && Go(at_ + 1, false);
      case kForwardFromCache:
        return at_ + 1 < entries_.size() && Go(at_ + 1, true);
      case kReload:
        Load(entries_[at_].post);
        return true;
      case kDiscardAndWake:
        ForgetCache();
        document_ = std::make_shared<Document>();
        contents_->main = &document_->frame;
        Load(entries_[at_].post);
        return true;
      case kRestore:
        ForgetCache();
        contents_ = std::make_unique<content::WebContents>();
        document_ = std::make_shared<Document>();
        contents_->main = &document_->frame;
        contents_->controller.entry = &shown_;
        if (watched_) {
          WatchPostedDocuments(contents_.get());
        }
        Load(entries_[at_].post);
        return true;
      case kPostInFrame:
        Tell({.post = true, .main_frame = false});
        return true;
      case kPostThatDownloads:
        Tell({.post = true, .committed = false});
        return true;
      case kStartWatching:
        if (watched_) {
          return false;
        }
        watched_ = true;
        WatchPostedDocuments(contents_.get());
        return true;
      case kSteps:
        break;
    }
    return false;
  }

  bool EntrySaysPosted() const { return entries_[at_].post; }
  bool FromPost() const { return document_->from_post; }
  bool Kept() const { return PageAnswersForm(contents_.get()); }
  bool watched() const { return watched_; }
  size_t length() const { return entries_.size(); }

  std::string Key() const {
    std::map<int, int> order;
    const auto name = [&order](int sequence) {
      return std::to_string(
          order.emplace(sequence, static_cast<int>(order.size()))
              .first->second);
    };
    const auto page = [](const Document& document) {
      return std::string(document.from_post ? "P" : "g") +
             (document.method_is_post ? "p" : "-") +
             (document.frame.document_data.empty() ? "-" : "m");
    };
    std::string key = watched_ ? "w" : "u";
    for (const Entry& entry : entries_) {
      key += name(entry.sequence) + (entry.post ? "p" : "-") +
             (entry.cached ? page(*entry.cached) : "") + ",";
    }
    return key + std::to_string(at_) + name(document_->sequence) +
           page(*document_);
  }

 private:
  void Tell(content::NavigationHandle handle) {
    handle.frame = &document_->frame;
    shown_.post = entries_[at_].post;
    contents_->controller.entry = &shown_;
    contents_->Finish(handle);
  }

  void ForgetCache() {
    for (Entry& entry : entries_) {
      entry.cached.reset();
    }
  }

  void AddEntry(int sequence, bool post) {
    entries_.resize(at_ + 1);
    entries_.push_back({sequence, post, nullptr});
    ++at_;
  }

  void Leave() {
    entries_[at_].cached = document_->method_is_post ? nullptr : document_;
  }

  void Load(bool post) {
    document_ = std::make_shared<Document>();
    document_->sequence = entries_[at_].sequence;
    document_->from_post = post;
    document_->method_is_post = post;
    contents_->main = &document_->frame;
    entries_[at_].post = post;
    Tell({.post = post});
  }

  void Open(bool post) {
    Leave();
    AddEntry(++sequences_, post);
    Load(post);
  }

  bool Go(size_t to, bool from_cache) {
    if (entries_[to].sequence == document_->sequence) {
      if (from_cache) {
        return false;
      }
      at_ = to;
      const bool asked_to_post = entries_[at_].post;
      entries_[at_].post = document_->method_is_post;
      Tell({.post = asked_to_post, .same_document = true});
      return true;
    }
    if (from_cache && !entries_[to].cached) {
      return false;
    }
    Leave();
    at_ = to;
    if (!from_cache) {
      Load(entries_[at_].post);
      return true;
    }
    document_ = std::move(entries_[at_].cached);
    entries_[at_].cached.reset();
    contents_->main = &document_->frame;
    Tell({.post = entries_[at_].post});
    return true;
  }

  std::unique_ptr<content::WebContents> contents_;
  std::shared_ptr<Document> document_;
  std::vector<Entry> entries_;
  content::NavigationEntry shown_;
  size_t at_ = 0;
  int sequences_ = 0;
  bool watched_;
};

std::string Told(bool watched, const std::vector<Step>& steps) {
  std::string told = watched ? "watched" : "not watched";
  for (Step step : steps) {
    told += std::string(", ") + kNames[step];
  }
  return told;
}

[[noreturn]] void Fail(const std::string& what, const std::string& told) {
  std::printf("%s: %s\n", what.c_str(), told.c_str());
  std::exit(1);
}

void EveryOrderKeepsWhatTheEntryKeptAndTheWholeAnswerToAForm() {
  constexpr size_t kLongest = 7;
  constexpr size_t kEntries = 4;
  std::set<std::string> seen;
  size_t orders = 0;
  size_t entry_kept = 0;
  size_t only_document_kept = 0;
  for (bool watched : {true, false}) {
    std::deque<std::vector<Step>> next = {{}};
    while (!next.empty()) {
      const std::vector<Step> before = next.front();
      next.pop_front();
      for (int step = 0; step < kSteps; ++step) {
        Tab tab(watched);
        for (Step done : before) {
          tab.Do(done);
        }
        if (!tab.Do(static_cast<Step>(step)) || tab.length() > kEntries) {
          continue;
        }
        std::vector<Step> steps = before;
        steps.push_back(static_cast<Step>(step));
        ++orders;
        const bool kept = tab.Kept();
        if (tab.EntrySaysPosted() && !kept) {
          Fail("lost a page the entry kept", Told(watched, steps));
        }
        if (kept && !tab.EntrySaysPosted() && !tab.FromPost()) {
          Fail("kept a page that answers no form", Told(watched, steps));
        }
        if (watched && tab.FromPost() && !kept) {
          Fail("lost the answer to a form", Told(watched, steps));
        }
        entry_kept += tab.EntrySaysPosted();
        only_document_kept += kept && !tab.EntrySaysPosted();
        if (seen.insert(tab.Key()).second && steps.size() < kLongest) {
          next.push_back(std::move(steps));
        }
      }
    }
  }
  if (!entry_kept || !only_document_kept) {
    Fail("the orders reach no posted page", "nothing was tested");
  }
  std::printf("%zu states, %zu orders, %zu kept by the entry, %zu only by the "
              "document\n",
              seen.size(), orders, entry_kept, only_document_kept);
}

void Expect(bool watched, const std::vector<Step>& steps, bool kept) {
  Tab tab(watched);
  for (Step step : steps) {
    if (!tab.Do(step)) {
      Fail("a step was not possible", Told(watched, steps));
    }
  }
  if (tab.Kept() != kept) {
    Fail(kept ? "not kept" : "kept", Told(watched, steps));
  }
}

void TheAnswerStaysOneWhenItChangesItsOwnAddress() {
  Expect(true, {kPost}, true);
  Expect(true, {kPost, kPushState}, true);
  Expect(true, {kPost, kReplaceState}, true);
  Expect(true, {kPost, kFragment}, true);
  Expect(true, {kPost, kPushState, kPushState, kReplaceState}, true);
  Expect(true, {kPost, kPushState, kBack}, true);
  Expect(true, {kPost, kPushState, kVisit, kBackFromCache}, true);
}

void AnotherDocumentStartsUnkept() {
  Expect(true, {kVisit, kPushState}, false);
  Expect(true, {kPost, kPushState, kVisit}, false);
  Expect(true, {kPost, kPushState, kReload}, false);
  Expect(true, {kPost, kPushState, kReload, kBack}, false);
  Expect(true, {kPost, kPushState, kDiscardAndWake}, false);
  Expect(true, {kPost, kPushState, kVisit, kBack}, false);
  Expect(true, {kPostThatRedirects, kPushState}, false);
  Expect(true, {kPostInFrame}, false);
  Expect(true, {kPostThatDownloads}, false);
}

void APageThatWasPostedBeforeAnyoneWatchedIsKeptFromThenOn() {
  Expect(false, {kPost}, true);
  Expect(false, {kPost, kStartWatching, kPushState}, true);
  Expect(false, {kPost, kStartWatching, kPushState, kVisit}, false);
  Expect(false, {kVisit, kPost, kStartWatching, kBackFromCache, kPushState},
         false);
}

}

int main() {
  TheAnswerStaysOneWhenItChangesItsOwnAddress();
  AnotherDocumentStartsUnkept();
  APageThatWasPostedBeforeAnyoneWatchedIsKeptFromThenOn();
  EveryOrderKeepsWhatTheEntryKeptAndTheWholeAnswerToAForm();
  std::puts("posted page scenarios passed");
}
