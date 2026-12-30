#include <cstdio>
#include <cstdlib>
#include <optional>
#include <set>
#include <string>
#include <string_view>

#include "chrome/browser/ardia/ac_container_partitions.h"

namespace {

int failures = 0;

void Expect(bool ok, const std::string& scenario, const std::string& what) {
  if (!ok) {
    ++failures;
    std::printf("FAIL %s: %s\n", scenario.c_str(), what.c_str());
  }
}

std::string PartitionOf(Profile& profile, content::WebContents* contents) {
  content::StoragePartition* partition =
      profile.GetStoragePartition(contents->GetSiteInstance(), false);
  return partition ? partition->GetConfig().partition_domain() : "(unloaded)";
}

void EveryFirstPageStartsInItsContainer() {
  const char* kFirstPages[] = {
      "about:blank",          "about:blank#top",  "about:blank?x=1",
      "https://example.com/", "chrome://newtab/", "",
  };
  for (const char* spec : kFirstPages) {
    const std::string scenario =
        std::string("a container tab opening '") + spec + "'";
    Profile profile;
    const GURL first(spec);
    std::unique_ptr<content::WebContents> contents =
        ardia::NewContainerContents(&profile, "work", first);
    Expect(contents != nullptr, scenario, "the container tab opens");
    if (!contents) {
      continue;
    }
    Expect(!contents->initially_hidden(), scenario,
           "container tabs start visible by default");
    const std::string expected = ardia::ContainerPartitionDomain("work");
    Expect(PartitionOf(profile, contents.get()) == expected, scenario,
           "its first page runs in the container's partition, not the "
           "profile's, got '" +
               PartitionOf(profile, contents.get()) + "'");
    Expect(ardia::ClaimPageForContainer(&profile, "work", contents.get()),
           scenario, "the engine sees it in the container it asked for");
    Expect(!ardia::ClaimPageForContainer(&profile, "", contents.get()),
           scenario, "the engine never takes it for a default-storage tab");
    Expect(!ardia::ClaimPageForContainer(&profile, "personal", contents.get()),
           scenario, "the engine never takes it for another container's tab");
    Expect(content::SiteInstance::ShouldAssignSiteForURL(
               contents->GetSiteInstance()->created_for()),
           scenario,
           "its site instance is made for a URL that gives it a site");
    if (first == GURL("about:blank")) {
      Expect(contents->GetController().loaded.empty(), scenario,
             "bare about:blank stays on its initial empty document, so it "
             "never commits in a site instance that reports the default "
             "partition");
    } else {
      Expect(contents->GetController().loaded.size() == 1 &&
                 contents->GetController().loaded[0] == first,
             scenario,
             "it still loads the page it was asked for, keeping any query or "
             "fragment on about:blank");
    }
  }
}

void ContainerVisibilityAtCreation() {
  for (bool hidden : {false, true}) {
    for (const char* spec : {"https://example.com/", "about:blank"}) {
      const std::string scenario =
          std::string(hidden ? "background" : "foreground") +
          " container opening " + spec;
      Profile profile;
      const GURL url(spec);
      auto contents = ardia::NewContainerContents(&profile, "work", url, hidden);
      Expect(contents != nullptr, scenario, "the container tab opens");
      if (!contents) {
        continue;
      }
      Expect(contents->initially_hidden() == hidden, scenario,
             "WebContents is created with the requested visibility");
      const auto& loaded = contents->GetController().loaded;
      Expect(url == GURL("about:blank")
                 ? loaded.empty()
                 : loaded.size() == 1 && loaded.front() == url,
             scenario, "only non-blank pages start a navigation");
    }
  }
}

void RestoredPagesKeepTheirContainer() {
  const std::string scenario = "a restored container page";
  Profile profile;
  for (const char* spec : {"about:blank", "https://example.com/a"}) {
    scoped_refptr<content::SiteInstance> site =
        ardia::ContainerSiteInstance(&profile, "work", GURL(spec));
    Expect(static_cast<bool>(site), scenario, "a site instance is made");
    Expect(site && site->GetStoragePartitionConfig().partition_domain() ==
                       ardia::ContainerPartitionDomain("work"),
           scenario,
           std::string("restoring '") + spec +
               "' keeps the container's partition");
  }
}

void ContainersNeverShareAPartition() {
  const std::string scenario = "two containers and the default storage";
  Profile profile;
  std::set<std::string> seen;
  for (const char* container : {"work", "personal", "banking"}) {
    std::unique_ptr<content::WebContents> contents =
        ardia::NewContainerContents(&profile, container, GURL("about:blank"));
    const std::string partition =
        contents ? PartitionOf(profile, contents.get()) : "";
    Expect(ardia::IsContainerPartitionDomain(partition), scenario,
           std::string(container) + " gets a container partition");
    Expect(seen.insert(partition).second, scenario,
           std::string(container) + " gets its own partition");
  }
  Expect(!seen.contains(std::string()), scenario,
         "no container uses the default storage");
}

void PrivateAndBadContainersOpenNothing() {
  const std::string scenario = "a private profile or a bad container id";
  Profile otr;
  otr.off_the_record = true;
  Expect(!ardia::NewContainerContents(&otr, "work", GURL("about:blank")),
         scenario, "a private profile never opens a container tab");
  Profile profile;
  Expect(!ardia::NewContainerContents(&profile, "", GURL("about:blank")),
         scenario, "an empty container id opens nothing");
  Expect(!ardia::NewContainerContents(
             &profile, std::string(ardia::kMaxContainerIdBytes + 1, 'x'),
             GURL("about:blank")),
         scenario, "an over-long container id opens nothing");
}

bool IsLoaded(Profile& profile, std::string_view container) {
  return profile.GetStoragePartition(
             *ardia::ContainerPartitionConfig(&profile, container), false) !=
         nullptr;
}

void ClearsSkipAContainerWhoseFolderIsBeingDeleted() {
  for (const bool site_clear : {false, true}) {
    const std::string scenario =
        std::string(site_clear ? "a site clear" : "a profile-wide clear") +
        " while a deleted container's folder is still being deleted";
    fake::ContainerFoldersOnDisk() = {ardia::ContainerPartitionDomain("work"),
                                      ardia::ContainerPartitionDomain("home")};
    Profile profile;
    std::optional<bool> deleted;
    ardia::DeleteContainerPartition(&profile, "work",
                                    [&deleted](bool ok) { deleted = ok; });
    bool cleared = false;
    ardia::ClearContainerPartitionsWithOutcome(
        &profile, content::BrowsingDataRemover::DATA_TYPE_COOKIES,
        base::Time(), site_clear ? "example.com" : "",
        [&cleared](bool) { cleared = true; });
    Expect(cleared, scenario, "the clear finishes");
    Expect(!IsLoaded(profile, "work"), scenario,
           "the clear never loads the container being deleted");
    Expect(IsLoaded(profile, "home"), scenario,
           "the clear still reaches every other container on disk");
    profile.RunQueuedFolderDeletes();
    Expect(deleted == true, scenario, "the deletion finishes");
    Expect(profile.folders_deleted_under_a_live_partition.empty(), scenario,
           "no folder is deleted under a loaded partition");
    Expect(!fake::ContainerFoldersOnDisk().contains(
               ardia::ContainerPartitionDomain("work")),
           scenario, "the deleted container's folder is gone");
  }
}

void ClearsReachAContainerAgainOnceItsDeletionFinished() {
  const std::string scenario = "a clear after a container deletion finished";
  fake::ContainerFoldersOnDisk() = {ardia::ContainerPartitionDomain("work")};
  Profile profile;
  ardia::DeleteContainerPartition(&profile, "work", [](bool) {});
  profile.RunQueuedFolderDeletes();
  fake::ContainerFoldersOnDisk().insert(ardia::ContainerPartitionDomain("work"));
  ardia::ClearContainerPartitionsWithOutcome(
      &profile, content::BrowsingDataRemover::DATA_TYPE_COOKIES, base::Time(),
      "", [](bool) {});
  Expect(IsLoaded(profile, "work"), scenario,
         "a folder that is not being deleted is cleared as before");
}

void ADroppedCacheReplyFailsTheDeletionButStillFinishesIt() {
  const std::string scenario =
      "deleting a loaded container while the network service drops replies";
  fake::ContainerFoldersOnDisk() = {ardia::ContainerPartitionDomain("work")};
  Profile profile;
  profile.GetStoragePartition(
      *ardia::ContainerPartitionConfig(&profile, "work"));
  fake::NetworkServiceDropsReplies() = true;
  std::optional<bool> deleted;
  ardia::DeleteContainerPartition(&profile, "work",
                                  [&deleted](bool ok) { deleted = ok; });
  Expect(!deleted.has_value(), scenario, "deletion waits for folder cleanup");
  profile.RunQueuedFolderDeletes();
  fake::NetworkServiceDropsReplies() = false;
  Expect(deleted == false, scenario,
         "the deletion finishes and reports that the cache was not cleared");
  Profile same_profile_path;
  fake::ContainerFoldersOnDisk() = {ardia::ContainerPartitionDomain("work")};
  ardia::ClearContainerPartitionsWithOutcome(
      &same_profile_path, content::BrowsingDataRemover::DATA_TYPE_COOKIES,
      base::Time(), "", [](bool) {});
  Expect(IsLoaded(same_profile_path, "work"), scenario,
         "a later clear reaches the container again");
}

void ADroppedCacheReplyFailsAContainerClear() {
  const std::string scenario =
      "clearing a container's cache while the network service drops replies";
  fake::ContainerFoldersOnDisk().clear();
  Profile profile;
  ardia::ContainerClearRequest request;
  request.mask = content::StoragePartition::REMOVE_DATA_MASK_COOKIES;
  request.cache = true;
  fake::NetworkServiceDropsReplies() = true;
  std::optional<bool> cleared;
  ardia::ClearContainer(&profile, "work", request,
                        [&cleared](bool ok) { cleared = ok; });
  fake::NetworkServiceDropsReplies() = false;
  Expect(cleared == false, scenario,
         "the clear finishes and reports that the cache was not cleared");
  ardia::ClearContainer(&profile, "work", request,
                        [&cleared](bool ok) { cleared = ok; });
  Expect(cleared == true, scenario,
         "a clear whose replies all arrive reports success");
}

void ADroppedCacheReplyFailsAProfileWideClear() {
  const std::string scenario =
      "a profile-wide cache clear while the network service drops replies";
  fake::ContainerFoldersOnDisk() = {ardia::ContainerPartitionDomain("work"),
                                    ardia::ContainerPartitionDomain("home")};
  Profile profile;
  const uint64_t cookies_and_cache =
      content::BrowsingDataRemover::DATA_TYPE_COOKIES |
      content::BrowsingDataRemover::DATA_TYPE_CACHE;
  fake::NetworkServiceDropsReplies() = true;
  std::optional<bool> cleared;
  ardia::ClearContainerPartitionsWithOutcome(
      &profile, cookies_and_cache, base::Time(), "",
      [&cleared](bool ok) { cleared = ok; });
  fake::NetworkServiceDropsReplies() = false;
  Expect(cleared == false, scenario,
         "the clear finishes and reports that the cache was not cleared");
  std::optional<bool> site_cleared;
  fake::NetworkServiceDropsReplies() = true;
  ardia::ClearContainerPartitionsWithOutcome(&profile, cookies_and_cache, base::Time(),
                                  "example.com",
                                  [&site_cleared](bool ok) { site_cleared = ok; });
  fake::NetworkServiceDropsReplies() = false;
  Expect(site_cleared == false, scenario,
         "a site clear finishes too and reports that the cache was not cleared");
  ardia::ClearContainerPartitionsWithOutcome(
      &profile, cookies_and_cache, base::Time(), "",
      [&cleared](bool ok) { cleared = ok; });
  Expect(cleared == true, scenario,
         "a clear whose replies all arrive reports success");
  fake::ContainerFoldersOnDisk().clear();
  Profile empty;
  cleared.reset();
  ardia::ClearContainerPartitionsWithOutcome(
      &empty, cookies_and_cache, base::Time(), "",
      [&cleared](bool ok) { cleared = ok; });
  Expect(cleared == true, scenario,
         "a clear with no containers to reach reports success");
}

fake::ContainerNote& NoteOf(std::string_view container) {
  return fake::ContainerNotes()[ardia::ContainerPartitionDomain(container)];
}

bool IsNoted(std::string_view container) {
  return fake::HasValidNote(ardia::ContainerPartitionDomain(container));
}

void StartWithoutNotes() {
  fake::ContainerNotes().clear();
  fake::ContainerFoldersOnDisk().clear();
  network::mojom::HstsFiles().clear();
}

std::optional<bool> Delete(Profile& profile, std::string_view container) {
  std::optional<bool> deleted;
  ardia::DeleteContainerPartition(&profile, container,
                                  [&deleted](bool ok) { deleted = ok; });
  profile.RunQueuedFolderDeletes();
  return deleted;
}

void OnlyAFullyClearedLoadedContainerIsNoted() {
  const std::string scenario = "noting a deleted container";
  StartWithoutNotes();
  Profile profile;
  const auto page = ardia::NewContainerContents(&profile, "work", GURL("https://a.test/"));
  bool noted_early = false;
  ardia::DeleteContainerPartition(
      &profile, "work", [&noted_early](bool) { noted_early = !IsNoted("work"); });
  Expect(!IsNoted("work"), scenario, "nothing is noted before all is cleared");
  profile.RunQueuedFolderDeletes();
  Expect(IsNoted("work") && !noted_early, scenario,
         "it is noted once all is cleared, before the answer");
  StartWithoutNotes();
  Profile unloaded;
  fake::ContainerFoldersOnDisk() = {ardia::ContainerPartitionDomain("work")};
  Expect(Delete(unloaded, "work") == true && !IsNoted("work"), scenario,
         "a container that wasn't loaded gets no note");
  StartWithoutNotes();
  Profile offline;
  const auto open = ardia::NewContainerContents(&offline, "work", GURL("https://a.test/"));
  fake::NetworkServiceDropsReplies() = true;
  Expect(Delete(offline, "work") == false && !IsNoted("work"), scenario,
         "a clearing that failed leaves no note");
  fake::NetworkServiceDropsReplies() = false;
  StartWithoutNotes();
  Profile closed;
  const auto last = ardia::NewContainerContents(&closed, "work", GURL("https://a.test/"));
  int answers = 0;
  ardia::DeleteContainerPartition(&closed, "work", [&answers](bool) { ++answers; });
  closed.Close();
  closed.RunQueuedFolderDeletes();
  Expect(answers == 1 && !IsNoted("work"), scenario,
         "a profile that closed first leaves no note and still answers");
}

void EveryEntryForALivingContainerIsAUse() {
  const GURL url("https://a.test/");
  ardia::ContainerClearRequest cookies;
  cookies.mask = content::StoragePartition::REMOVE_DATA_MASK_COOKIES;
  const std::pair<const char*, std::function<void(Profile&, content::WebContents*)>> kEntries[] = {
      {"opening a page", [&](Profile& profile, content::WebContents*) {
         ardia::NewContainerContents(&profile, "work", url);
       }},
      {"restoring a page", [&](Profile& profile, content::WebContents*) {
         ardia::ContainerSiteInstance(&profile, "work", url);
       }},
      {"claiming a page", [&](Profile& profile, content::WebContents* page) {
         Expect(ardia::ClaimPageForContainer(&profile, "work", page), "claiming a page", "the page is given");
       }},
      {"clearing it", [&](Profile& profile, content::WebContents*) {
         ardia::ClearContainer(&profile, "work", cookies, [](bool) {});
       }},
  };
  for (const auto& [name, enter] : kEntries) {
    StartWithoutNotes();
    Profile profile;
    const auto page = ardia::NewContainerContents(&profile, "work", url);
    Delete(profile, "work");
    Expect(IsNoted("work"), name, "the deleted container is noted");
    enter(profile, page.get());
    Expect(!IsNoted("work"), name, "the note is gone afterwards");
  }
  for (const auto& [name, enter] : kEntries) {
    StartWithoutNotes();
    Profile profile;
    const auto page = ardia::NewContainerContents(&profile, "work", url);
    ardia::DeleteContainerPartition(&profile, "work", [](bool) {});
    enter(profile, page.get());
    profile.RunQueuedFolderDeletes();
    Expect(!IsNoted("work"), name, "a use during the deletion prevents the note");
  }
}

void ClosingOrMovingPagesOutIsNoUse() {
  const std::string scenario = "closing pages and moving them out";
  const GURL url("https://a.test/");
  StartWithoutNotes();
  Profile profile;
  auto page = ardia::NewContainerContents(&profile, "work", url);
  auto slow = ardia::NewContainerContents(&profile, "work", url);
  const int uses = NoteOf("work").uses;
  const auto touch = [&](content::WebContents* contents) {
    Expect(!ardia::ClaimPageForContainer(&profile, "", contents), scenario,
           "a container's page is never given to the regular profile");
    Expect(!ardia::ClaimPageForContainer(&profile, "home", contents), scenario,
           "nor to another container");
    profile.GetStoragePartition(contents->GetSiteInstance());
  };
  ardia::DeleteContainerPartition(&profile, "work", [](bool) {});
  touch(page.get());
  page.reset();
  touch(slow.get());
  profile.RunQueuedFolderDeletes();
  Expect(IsNoted("work"), scenario, "the deleted container is noted");
  touch(slow.get());
  slow.reset();
  auto regular = content::WebContents::Create(
      content::WebContents::CreateParams(&profile, content::SiteInstance::CreateForFixedStoragePartition(
          &profile, url, content::StoragePartitionConfig::CreateDefault(&profile)).get()));
  Expect(ardia::ClaimPageForContainer(&profile, "", regular.get()), scenario,
         "the regular profile gets its own page");
  Expect(IsNoted("work") && NoteOf("work").uses == uses, scenario,
         "none of it counts as a use");
}

void AContainerWhoseNoteStaysValidIsRefused() {
  const std::string scenario = "a note and a mark that can't be changed";
  const GURL url("https://a.test/");
  StartWithoutNotes();
  {
    Profile before;
    const auto page = ardia::NewContainerContents(&before, "work", url);
    Delete(before, "work");
  }
  NoteOf("work").note_stays = true;
  NoteOf("work").mark_fails = true;
  Profile profile;
  const content::StoragePartition* regular = profile.GetStoragePartition(
      content::StoragePartitionConfig::CreateDefault(&profile));
  Expect(!ardia::NewContainerContents(&profile, "work", url), scenario, "no page opens");
  Expect(!ardia::ContainerSiteInstance(&profile, "work", url), scenario, "no page is restored");
  std::optional<bool> cleared;
  ardia::ContainerClearRequest everything;
  everything.mask = content::StoragePartition::REMOVE_DATA_MASK_COOKIES;
  ardia::ClearContainer(&profile, "work", everything, [&cleared](bool ok) { cleared = ok; });
  Expect(cleared == false, scenario, "clearing it reports a failure");
  Expect(!IsLoaded(profile, "work"), scenario, "its storage is never loaded");
  const content::StoragePartitionConfig config = *ardia::ContainerPartitionConfig(&profile, "work");
  const auto elsewhere = content::WebContents::Create(content::WebContents::CreateParams(
      &profile, content::SiteInstance::CreateForFixedStoragePartition(&profile, url, config).get()));
  Expect(profile.GetStoragePartition(config, false)->unsaved, scenario,
         "a page Chromium opens by itself stays out of the noted folder");
  Expect(!ardia::ClaimPageForContainer(&profile, "work", elsewhere.get()), scenario, "and is never handed over");
  Expect(!regular->cleared && !regular->unsaved, scenario, "the regular profile's storage is untouched");
}

void ClearDataSkipsNotedContainersThatArentLoaded() {
  const std::string scenario = "clearing a profile with a deleted container";
  StartWithoutNotes();
  {
    Profile before;
    const auto page = ardia::NewContainerContents(&before, "work", GURL("https://a.test/"));
    ardia::NewContainerContents(&before, "home", GURL("https://a.test/"));
    Delete(before, "work");
  }
  Profile profile;
  bool cleared = false;
  ardia::ClearContainerPartitionsWithOutcome(
      &profile, content::BrowsingDataRemover::DATA_TYPE_COOKIES, base::Time(), "",
      [&cleared](bool ok) { cleared = ok; });
  Expect(cleared, scenario, "the clear succeeds");
  Expect(!IsLoaded(profile, "work") && IsNoted("work"), scenario, "the deleted container stays unloaded and noted");
  Expect(IsLoaded(profile, "home"), scenario, "the living container is cleared");
}

struct DeletedAndStillLoaded {
  DeletedAndStillLoaded() {
    StartWithoutNotes();
    page = ardia::NewContainerContents(&profile, "work", GURL("https://a.test/"));
    Delete(profile, "work");
    storage = profile.GetStoragePartition(*ardia::ContainerPartitionConfig(&profile, "work"), false);
    storage->cleared = 0;
  }
  void ClearData(const std::string& site = "",
                 uint64_t kinds = content::BrowsingDataRemover::DATA_TYPE_COOKIES |
                                  content::BrowsingDataRemover::DATA_TYPE_CACHE) {
    ardia::ClearContainerPartitionsWithOutcome(&profile, kinds, base::Time(), site,
                                               [this](bool ok) { answers.push_back(ok); });
  }
  void Use() { ardia::ContainerSiteInstance(&profile, "work", GURL("https://a.test/")); }

  Profile profile;
  std::unique_ptr<content::WebContents> page;
  content::StoragePartition* storage = nullptr;
  std::vector<bool> answers;
};

void ClearDataKeepsTheNoteOfAContainerNobodyUsed() {
  const std::string scenario = "clearing a profile whose deleted container is still loaded";
  for (const std::string& site : {std::string(), std::string("https://a.test")}) {
    DeletedAndStillLoaded work;
    work.ClearData(site, content::BrowsingDataRemover::DATA_TYPE_COOKIES);
    Expect(work.storage->cleared == content::StoragePartition::REMOVE_DATA_MASK_COOKIES, scenario,
           "what a closing page wrote late is cleared too");
    Expect(IsNoted("work") && work.answers == std::vector{true}, scenario,
           "the note stays, also when only one site or kind is cleared");
  }
  DeletedAndStillLoaded twice;
  fake::ClearsWait() = true;
  twice.ClearData();
  twice.ClearData();
  fake::FinishWaitingClears();
  Expect(IsNoted("work") && twice.answers == std::vector{true, true}, scenario, "the note stays after two clears at once");
}

void AUseAroundClearDataStillRemovesTheNote() {
  const std::string scenario = "using a deleted container again around a clear";
  {
    DeletedAndStillLoaded before;
    before.Use();
    before.ClearData();
    Expect(!IsNoted("work"), scenario, "a use before the clear counts");
  }
  {
    DeletedAndStillLoaded listed;
    fake::AfterNextListing() = [&listed] { listed.Use(); };
    listed.ClearData();
    Expect(!IsNoted("work") && listed.answers == std::vector{true}, scenario, "a use right after the folders were listed counts");
  }
  for (const int clears : {1, 2}) {
    DeletedAndStillLoaded during;
    fake::ClearsWait() = true;
    during.ClearData();
    during.Use();
    if (clears == 2) {
      during.ClearData();
    }
    Expect(!IsNoted("work"), scenario, "a use during the clear counts at once");
    fake::FinishWaitingClears();
    Expect(!IsNoted("work") && during.answers.size() == static_cast<size_t>(clears), scenario, "and the finished clear doesn't undo it");
  }
  DeletedAndStillLoaded after;
  after.ClearData();
  after.Use();
  Expect(!IsNoted("work"), scenario, "a use right after the clear counts");
}

void AFailedClearDataDropsTheNote() {
  const std::string scenario = "a clear that fails for a deleted container";
  {
    DeletedAndStillLoaded work;
    fake::NetworkServiceDropsReplies() = true;
    work.ClearData();
    fake::NetworkServiceDropsReplies() = false;
    Expect(!IsNoted("work") && work.answers == std::vector{false}, scenario, "it is no longer noted");
  }
  for (const bool first_fails : {true, false}) {
    DeletedAndStillLoaded twice;
    fake::ClearsWait() = true;
    fake::NetworkServiceDropsReplies() = first_fails;
    twice.ClearData();
    fake::NetworkServiceDropsReplies() = !first_fails;
    twice.ClearData();
    fake::NetworkServiceDropsReplies() = false;
    fake::FinishWaitingClears();
    Expect(!IsNoted("work") && twice.answers == std::vector{!first_fails, first_fails}, scenario, "one failure of two clears at once is enough");
  }
}

void ClearDataNeverNotesALivingContainer() {
  const std::string scenario = "clearing a profile with a living container";
  for (const bool came_back : {false, true}) {
    DeletedAndStillLoaded work;
    if (came_back) {
      work.Use();
    } else {
      StartWithoutNotes();
      work.Use();
    }
    const int uses = NoteOf("work").uses;
    work.ClearData();
    Expect(!IsNoted("work") && work.storage->cleared, scenario, "it is cleared and gets no note");
    Expect(NoteOf("work").uses > uses, scenario, "the clear counts as a use of it");
  }
}

void AnOldNoteThatStaysLeavesOnlyTheDataToClear() {
  for (const bool loaded : {true, false}) {
    const std::string scenario = std::string("deleting again a ") + (loaded ? "loaded" : "unloaded") + " container whose old note stays";
    StartWithoutNotes();
    NoteOf("work") = {.noted = true, .note_stays = true};
    Profile profile;
    if (loaded) {
      ardia::NewContainerContents(&profile, "work", GURL("https://a.test/"));
    } else {
      fake::ContainerFoldersOnDisk() = {ardia::ContainerPartitionDomain("work")};
    }
    Expect(Delete(profile, "work") == true, scenario, "it answers");
    Expect(!IsNoted("work"), scenario, "the old note isn't trusted");
    Expect(fake::ContainerFoldersOnDisk().contains(ardia::ContainerPartitionDomain("work")), scenario, "the folder stays");
    const content::StoragePartition* storage =
        profile.GetStoragePartition(*ardia::ContainerPartitionConfig(&profile, "work"), false);
    Expect(storage && (storage->cleared | content::StoragePartition::REMOVE_DATA_MASK_SHADER_CACHE) == ~0u, scenario, "all of its data is cleared");
  }
}

void ADeletionThatCantTouchTheOldNoteLoadsNothing() {
  const GURL url("https://a.test/");
  for (const bool loaded : {false, true}) {
    const std::string scenario = std::string("deleting again a ") + (loaded ? "loaded" : "unloaded") +
                                 " container whose old note and mark can't be changed";
    DeletedAndStillLoaded earlier;
    Profile later;
    Profile& profile = loaded ? earlier.profile : later;
    ardia::NewContainerContents(&profile, "home", url);
    const content::StoragePartition* home =
        profile.GetStoragePartition(*ardia::ContainerPartitionConfig(&profile, "home"), false);
    const content::StoragePartition* regular =
        profile.GetStoragePartition(content::StoragePartitionConfig::CreateDefault(&profile));
    const std::set<std::string> folders = fake::ContainerFoldersOnDisk();
    NoteOf("work").note_stays = true;
    NoteOf("work").mark_fails = true;
    Expect(Delete(profile, "work") == false, scenario, "it reports a failure");
    const content::StoragePartitionConfig config = *ardia::ContainerPartitionConfig(&profile, "work");
    const content::StoragePartition* storage = profile.GetStoragePartition(config, false);
    if (loaded) {
      Expect(storage == earlier.storage && storage->cleared, scenario, "what is loaded is still cleared");
    } else {
      Expect(!storage, scenario, "no storage is loaded, not even beside the folder");
    }
    Expect(!home->cleared && !regular->cleared, scenario, "nothing else is cleared");
    Expect(fake::ContainerFoldersOnDisk() == folders && IsNoted("work"), scenario, "the folder and its note stay");
    Expect(!ardia::ContainerSiteInstance(&profile, "work", url), scenario, "it still can't be opened");
    NoteOf("work").note_stays = false;
    NoteOf("work").mark_fails = false;
    const auto page = ardia::NewContainerContents(&profile, "work", url);
    const content::StoragePartition* back = profile.GetStoragePartition(config, false);
    Expect(page && back && !back->unsaved && !IsNoted("work"), scenario,
           "once the disk works again it opens in its own folder, without a note");
  }
}

void ALinkInPlaceOfAFolderIsLeftAlone() {
  const std::string scenario = "deleting a container whose folder is a link";
  StartWithoutNotes();
  NoteOf("work").folder_is_link = true;
  fake::ContainerFoldersOnDisk() = {ardia::ContainerPartitionDomain("work")};
  Profile profile;
  Expect(Delete(profile, "work") == false, scenario, "it reports that it wasn't deleted");
  Expect(!IsLoaded(profile, "work") && !IsNoted("work"), scenario, "it is neither loaded nor noted");
  Expect(fake::ContainerFoldersOnDisk().contains(ardia::ContainerPartitionDomain("work")), scenario, "the link stays");
}

network::mojom::NetworkContext& NetworkOf(Profile& profile,
                                          std::string_view container) {
  return *profile
              .GetStoragePartition(
                  container.empty()
                      ? content::StoragePartitionConfig::CreateDefault(&profile)
                      : *ardia::ContainerPartitionConfig(&profile, container))
              ->GetNetworkContext();
}

void DeletingALoadedContainerClearsOnlyItsOwnNetworkData(
    std::optional<base::Time> sign_in) {
  const std::string scenario = sign_in ? "deleting a signed-in container"
                                       : "deleting a container without a sign-in";
  StartWithoutNotes();
  Profile profile;
  NetworkOf(profile, "home").FillWithData();
  NetworkOf(profile, "").FillWithData();
  NetworkOf(profile, "work").FillWithData(sign_in);
  const std::set<std::string> everything = NetworkOf(profile, "home").held;
  int answers = 0;
  bool deleted = false;
  ardia::DeleteContainerPartition(&profile, "work", [&](bool ok) {
    ++answers;
    deleted = ok;
  });
  Expect(answers == 0, scenario, "the answer waits for the folder clean-up");
  NetworkOf(profile, "work").FillWithData(sign_in);
  profile.RunQueuedFolderDeletes();
  Expect(answers == 1 && deleted, scenario, "the deletion succeeds once");
  for (const std::string& left : NetworkOf(profile, "work").held) {
    Expect(false, scenario, "this is cleared too: " + left);
  }
  Expect(!NetworkOf(profile, "work").has_open_connections, scenario,
         "no connection is left to write network data back");
  for (const std::string_view kept : {"home", ""}) {
    const std::string whose = kept.empty() ? "the profile" : "another container";
    Expect(NetworkOf(profile, kept).held == everything, scenario,
           whose + " keeps all of its network data");
    Expect(NetworkOf(profile, kept).has_open_connections, scenario,
           whose + " keeps its connections");
  }
}

void DeletingAnUnloadedContainerNeverLoadsIt() {
  const std::string scenario = "deleting a container that isn't loaded";
  StartWithoutNotes();
  fake::ContainerFoldersOnDisk() = {ardia::ContainerPartitionDomain("work")};
  Profile profile;
  NetworkOf(profile, "home").FillWithData();
  const std::set<std::string> everything = NetworkOf(profile, "home").held;
  std::optional<bool> deleted;
  ardia::DeleteContainerPartition(&profile, "work",
                                  [&deleted](bool ok) { deleted = ok; });
  profile.RunQueuedFolderDeletes();
  Expect(deleted == true, scenario, "the deletion succeeds");
  Expect(!IsLoaded(profile, "work"), scenario, "it stays unloaded");
  Expect(!fake::ContainerFoldersOnDisk().contains(
             ardia::ContainerPartitionDomain("work")),
         scenario, "its folder is gone");
  Expect(NetworkOf(profile, "home").held == everything, scenario,
         "another container keeps all of its network data");
}

void ADeletionAlwaysAnswersWhenTheNetworkServiceGoesAway() {
  constexpr int kNetworkCalls = 14;
  for (const bool comes_back : {false, true}) {
    for (int answered = 0; answered <= kNetworkCalls; ++answered) {
      const std::string scenario =
          "a network service that " +
          std::string(comes_back ? "restarts" : "goes away") + " after " +
          std::to_string(answered) + " answers";
      StartWithoutNotes();
      Profile profile;
      NetworkOf(profile, "work").FillWithData();
      fake::NextNetworkOutage() = fake::NetworkOutage{answered, comes_back};
      int answers = 0;
      bool deleted = false;
      ardia::DeleteContainerPartition(&profile, "work", [&](bool ok) {
        ++answers;
        deleted = ok;
      });
      profile.RunQueuedFolderDeletes();
      fake::NextNetworkOutage().reset();
      Expect(answers == 1, scenario, "the deletion answers exactly once");
      Expect(deleted == (answered == kNetworkCalls), scenario,
             "it reports success only when every call was answered");
      Expect(IsNoted("work") == deleted, scenario,
             "it is noted only when every call was answered");
    }
  }
}

void ADeletionAnswersWhenItsProfileClosesFirst() {
  const std::string scenario = "a profile that closes during a deletion";
  StartWithoutNotes();
  Profile profile;
  NetworkOf(profile, "work").FillWithData();
  int answers = 0;
  bool deleted = true;
  ardia::DeleteContainerPartition(&profile, "work", [&](bool ok) {
    ++answers;
    deleted = ok;
  });
  profile.Close();
  profile.RunQueuedFolderDeletes();
  Expect(answers == 1 && !deleted, scenario,
         "the deletion answers once and reports that it didn't finish");
}

constexpr uint32_t kCookies = content::StoragePartition::REMOVE_DATA_MASK_COOKIES;

void ClearWork(Profile& profile, bool whole_profile, const ardia::ContainerClearRequest& request,
               const std::function<void(bool)>& done) {
  if (!whole_profile) {
    return ardia::ClearContainer(&profile, "work", request, done);
  }
  using Remover = content::BrowsingDataRemover;
  const uint64_t kinds = (request.mask & kCookies ? Remover::DATA_TYPE_COOKIES : 0) |
                         (request.mask & ~kCookies ? Remover::DATA_TYPE_LOCAL_STORAGE : 0) |
                         (request.cache ? Remover::DATA_TYPE_CACHE : 0);
  ardia::ClearContainerPartitionsWithOutcome(&profile, kinds, request.begin, request.domain, done);
}

void AClearReachesTheNetworkDataThatBelongsToIt() {
  const std::set<std::string> kWithCookies = {"HTTP sign-ins", "reports",      "report clients",
                                              "error logging", "trust tokens", "shared dictionaries"};
  const std::set<std::string> kWithCache = {"preflight answers", "shared dictionaries"};
  const base::Time yesterday = base::Time::Now() - base::Minutes(24 * 60);
  for (const bool whole_profile : {false, true}) {
    for (const int kinds : {1, 2, 3, 4}) {
      for (const std::string& site : {std::string(), std::string("example.com")}) {
        for (const base::Time begin : {base::Time(), yesterday}) {
          const bool cookies = kinds & 1;
          const bool cache = kinds & 2;
          const std::string scenario = std::string("clearing ") + (whole_profile ? "a profile" : "a container") +
                                       (cookies ? ", site data" : "") + (cache ? ", cache" : "") +
                                       (kinds == 4 ? ", only local storage" : "") +
                                       (site.empty() ? "" : ", one site") + (begin == yesterday ? ", since yesterday" : "");
          StartWithoutNotes();
          Profile profile;
          NetworkOf(profile, "work").FillWithData();
          NetworkOf(profile, "").FillWithData();
          ardia::ContainerClearRequest request;
          request.mask = cookies ? kCookies : kinds == 4 ? content::StoragePartition::REMOVE_DATA_MASK_LOCAL_STORAGE : 0;
          request.cache = cache;
          request.begin = begin;
          request.domain = site;
          std::optional<bool> cleared;
          ClearWork(profile, whole_profile, request, [&cleared](bool ok) { cleared = ok; });
          Expect(cleared == true, scenario, "it succeeds");
          std::set<std::string> wanted;
          if (cookies) {
            wanted.insert(kWithCookies.begin(), kWithCookies.end());
          }
          if (cache) {
            wanted.insert(kWithCache.begin(), kWithCache.end());
          }
          if (cache && site.empty()) {
            wanted.insert("networking history");
          }
          std::set<std::string> reached;
          for (const auto& call : NetworkOf(profile, "work").clears) {
            const bool timed = call.kind == "HTTP sign-ins" || call.kind == "shared dictionaries";
            if (call.kind == "networking history" && !(call.begin == begin)) {
              continue;
            }
            reached.insert(call.kind);
            Expect(call.one_site == !site.empty(), scenario, call.kind + ": only the site that was asked for");
            Expect(!timed || (call.begin == begin && call.end == base::Time::Max()), scenario,
                   call.kind + ": only the time that was asked for");
          }
          Expect(reached == wanted, scenario, "it reaches exactly the network data that belongs to it");
          Expect(NetworkOf(profile, "work").held.contains("HTTP sign-ins") == !cookies, scenario,
                 "only clearing site data removes the saved sign-in");
          Expect(NetworkOf(profile, "work").has_open_connections == !cookies, scenario,
                 cookies ? "a removed sign-in closes the connections" : "open pages keep their connections");
          Expect(NetworkOf(profile, "").has_open_connections, scenario, "the regular profile keeps its connections");
          Expect(NetworkOf(profile, "").clears.empty(), scenario, "the regular profile's network data isn't touched here");
        }
      }
    }
  }
}

void OnlyRemovingASignInClosesConnections() {
  const base::Time now = base::Time::Now();
  const base::Time yesterday = now - base::Minutes(24 * 60);
  struct Case {
    const char* name;
    std::optional<base::Time> sign_in;
    base::Time end;
    bool removed;
  };
  const Case cases[] = {
      {"without a sign-in", std::nullopt, base::Time::Max(), false},
      {"before the range", yesterday - base::Minutes(1), base::Time::Max(), false},
      {"at the start", yesterday, base::Time::Max(), true},
      {"at the end", now, now, false},
      {"after the range", now, now - base::Minutes(1), false},
  };
  for (const bool whole_profile : {false, true}) {
    for (const auto& test : cases) {
      if (whole_profile && !(test.end == base::Time::Max())) {
        continue;
      }
      const std::string scenario = std::string(whole_profile ? "profile" : "container") +
                                   " site data clear, " + test.name;
      StartWithoutNotes();
      Profile profile;
      auto& work = NetworkOf(profile, "work");
      work.FillWithData(test.sign_in);
      ardia::ContainerClearRequest request;
      request.mask = kCookies;
      request.begin = yesterday;
      request.end = test.end;
      std::optional<bool> cleared;
      ClearWork(profile, whole_profile, request, [&cleared](bool ok) { cleared = ok; });
      Expect(cleared == true, scenario, "it succeeds");
      Expect(work.held.contains("HTTP sign-ins") == (test.sign_in && !test.removed),
             scenario, "only a sign-in in the range is removed");
      Expect(work.has_open_connections == !test.removed, scenario,
             "connections close only when a sign-in is removed");
      if (test.removed) {
        work.has_open_connections = true;
        cleared.reset();
        ClearWork(profile, whole_profile, request, [&cleared](bool ok) { cleared = ok; });
        Expect(cleared == true && work.has_open_connections, scenario,
               "repeating the clear leaves new connections open");
      }
    }
  }
}

void AClearedContainerDoesntReadItsOldHstsEntriesBack() {
  const base::Time old = base::Time::Now() - base::Minutes(48 * 60);
  const base::Time recent = base::Time::Now() - base::Minutes(5);
  const base::Time yesterday = base::Time::Now() - base::Minutes(24 * 60);
  const base::Time now = base::Time::Now();
  const network::mojom::HstsEntries all = {{"old.test", old}, {"recent.test", recent}, {"now.test", now}};
  struct Range {
    const char* name;
    base::Time begin;
    base::Time end;
    network::mojom::HstsEntries left;
  };
  const Range kRanges[] = {
      {"all time", base::Time(), base::Time::Max(), {}},
      {"since yesterday", yesterday, base::Time::Max(), {{"old.test", old}}},
      {"until yesterday", base::Time(), yesterday, {{"recent.test", recent}, {"now.test", now}}},
      {"the last minute", base::Time::Now() - base::Minutes(1), base::Time::Max(), {{"old.test", old}, {"recent.test", recent}}},
  };
  for (const bool whole_profile : {false, true}) {
    for (const std::string when : {"", ", while the old HSTS entries are still being read", ", while that reading ends in between"}) {
      const bool read_before = when.empty();
      for (const Range& range : kRanges) {
        if (whole_profile && !(range.end == base::Time::Max())) {
          continue;
        }
        const std::string scenario = std::string("clearing ") + (whole_profile ? "a profile" : "a container") + ", " + range.name +
                                     when;
        StartWithoutNotes();
        const std::string domain = ardia::ContainerPartitionDomain("work");
        fake::ContainerFoldersOnDisk() = {domain};
        network::mojom::HstsFiles()[domain] = all;
        Profile profile;
        if (read_before) {
          NetworkOf(profile, "work").FinishReadingHsts();
        }
        NetworkOf(profile, "work").hsts_read_ends_early = when.ends_with("in between");
        ardia::ContainerClearRequest request;
        request.cache = true;
        request.begin = range.begin;
        request.end = range.end;
        std::optional<bool> cleared;
        ClearWork(profile, whole_profile, request, [&cleared](bool ok) { cleared = ok; });
        Expect(cleared == true, scenario, "it succeeds");
        NetworkOf(profile, "work").FinishReadingHsts();
        Expect(NetworkOf(profile, "work").hsts == range.left, scenario, "the running container has only the other entries");
        Expect(network::mojom::HstsFiles()[domain] == range.left, scenario, "and so does its file");
      }
    }
  }
}

void AClearFailsWhenItCantTellWhenTheMarkerWasSeen() {
  StartWithoutNotes();
  Profile profile;
  NetworkOf(profile, "work").hsts_state_lacks_times = true;
  ardia::ContainerClearRequest request;
  request.cache = true;
  std::optional<bool> cleared;
  ardia::ClearContainer(&profile, "work", request, [&cleared](bool ok) { cleared = ok; });
  Expect(cleared == false, "an HSTS state without times", "the clear reports a failure instead of saving nothing");
}

void AClearAlwaysAnswersWhenTheNetworkServiceGoesAway() {
  constexpr int kNetworkCalls = 13;
  for (const bool whole_profile : {false, true}) {
    for (const bool comes_back : {false, true}) {
      for (int answered = 0; answered <= kNetworkCalls; ++answered) {
        const std::string scenario = std::string("clearing ") + (whole_profile ? "a profile" : "a container") +
                                     " while the network service " + (comes_back ? "restarts" : "goes away") + " after " +
                                     std::to_string(answered) + " answers";
        StartWithoutNotes();
        Profile profile;
        NetworkOf(profile, "work").FillWithData();
        fake::NextNetworkOutage() = fake::NetworkOutage{answered, comes_back};
        ardia::ContainerClearRequest request;
        request.mask = kCookies;
        request.cache = true;
        std::vector<bool> answers;
        ClearWork(profile, whole_profile, request, [&answers](bool ok) { answers.push_back(ok); });
        fake::NextNetworkOutage().reset();
        Expect(answers == std::vector{answered == kNetworkCalls}, scenario,
               "it answers once, and reports success only when every call was answered");
      }
    }
  }
}

void AClearAnswersWhenItsProfileClosesFirst() {
  for (const bool whole_profile : {false, true}) {
    const std::string scenario = std::string("a profile that closes while ") + (whole_profile ? "it" : "a container") + " is cleared";
    StartWithoutNotes();
    Profile profile;
    NetworkOf(profile, "work").FillWithData();
    ardia::ContainerClearRequest request;
    request.mask = kCookies;
    std::vector<bool> answers;
    fake::ClearsWait() = true;
    ClearWork(profile, whole_profile, request, [&answers](bool ok) { answers.push_back(ok); });
    profile.Close();
    fake::FinishWaitingClears();
    Expect(answers == std::vector{false}, scenario, "the clear answers once and reports that it didn't finish");
  }
}

}

int main() {
  EveryFirstPageStartsInItsContainer();
  ContainerVisibilityAtCreation();
  RestoredPagesKeepTheirContainer();
  ContainersNeverShareAPartition();
  PrivateAndBadContainersOpenNothing();
  ClearsSkipAContainerWhoseFolderIsBeingDeleted();
  ClearsReachAContainerAgainOnceItsDeletionFinished();
  ADroppedCacheReplyFailsTheDeletionButStillFinishesIt();
  ADroppedCacheReplyFailsAContainerClear();
  ADroppedCacheReplyFailsAProfileWideClear();
  OnlyAFullyClearedLoadedContainerIsNoted();
  EveryEntryForALivingContainerIsAUse();
  ClosingOrMovingPagesOutIsNoUse();
  AContainerWhoseNoteStaysValidIsRefused();
  ClearDataSkipsNotedContainersThatArentLoaded();
  ClearDataKeepsTheNoteOfAContainerNobodyUsed();
  AUseAroundClearDataStillRemovesTheNote();
  AFailedClearDataDropsTheNote();
  ClearDataNeverNotesALivingContainer();
  AnOldNoteThatStaysLeavesOnlyTheDataToClear();
  ADeletionThatCantTouchTheOldNoteLoadsNothing();
  ALinkInPlaceOfAFolderIsLeftAlone();
  DeletingALoadedContainerClearsOnlyItsOwnNetworkData(base::Time::Now());
  DeletingALoadedContainerClearsOnlyItsOwnNetworkData(std::nullopt);
  DeletingAnUnloadedContainerNeverLoadsIt();
  ADeletionAlwaysAnswersWhenTheNetworkServiceGoesAway();
  ADeletionAnswersWhenItsProfileClosesFirst();
  AClearReachesTheNetworkDataThatBelongsToIt();
  OnlyRemovingASignInClosesConnections();
  AClearedContainerDoesntReadItsOldHstsEntriesBack();
  AClearFailsWhenItCantTellWhenTheMarkerWasSeen();
  AClearAlwaysAnswersWhenTheNetworkServiceGoesAway();
  AClearAnswersWhenItsProfileClosesFirst();
  if (failures) {
    std::printf("%d container partition scenario(s) failed\n", failures);
    return EXIT_FAILURE;
  }
  std::printf("container partition scenarios passed\n");
  return EXIT_SUCCESS;
}
