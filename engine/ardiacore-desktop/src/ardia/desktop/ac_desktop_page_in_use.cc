#include "ardia/desktop/ac_desktop_page_in_use.h"

#include "components/download/public/common/download_item.h"
#include "content/public/browser/browser_context.h"
#include "content/public/browser/document_user_data.h"
#include "content/public/browser/download_item_utils.h"
#include "content/public/browser/download_manager.h"
#include "content/public/browser/navigation_controller.h"
#include "content/public/browser/navigation_entry.h"
#include "content/public/browser/navigation_handle.h"
#include "content/public/browser/render_frame_host.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/web_contents_observer.h"
#include "content/public/browser/web_contents_user_data.h"

namespace ardia::desktop {

namespace {

bool EntryAnswersForm(content::WebContents* contents) {
  const content::NavigationEntry* entry =
      contents->GetController().GetLastCommittedEntry();
  return entry && entry->GetHasPostData();
}

class PostedDocument : public content::DocumentUserData<PostedDocument> {
 private:
  explicit PostedDocument(content::RenderFrameHost* frame)
      : content::DocumentUserData<PostedDocument>(frame) {}
  friend class content::DocumentUserData<PostedDocument>;
  DOCUMENT_USER_DATA_KEY_DECL();
};

DOCUMENT_USER_DATA_KEY_IMPL(PostedDocument);

class PostedDocumentWatcher
    : public content::WebContentsObserver,
      public content::WebContentsUserData<PostedDocumentWatcher> {
 public:
  void DidFinishNavigation(content::NavigationHandle* handle) override {
    if (handle->IsInPrimaryMainFrame() && handle->HasCommitted() &&
        !handle->IsSameDocument() && handle->IsPost()) {
      PostedDocument::GetOrCreateForCurrentDocument(
          handle->GetRenderFrameHost());
    }
  }

 private:
  explicit PostedDocumentWatcher(content::WebContents* contents)
      : content::WebContentsObserver(contents),
        content::WebContentsUserData<PostedDocumentWatcher>(*contents) {
    if (EntryAnswersForm(contents)) {
      PostedDocument::GetOrCreateForCurrentDocument(
          contents->GetPrimaryMainFrame());
    }
  }
  friend class content::WebContentsUserData<PostedDocumentWatcher>;
  WEB_CONTENTS_USER_DATA_KEY_DECL();
};

WEB_CONTENTS_USER_DATA_KEY_IMPL(PostedDocumentWatcher);

}

void WatchPostedDocuments(content::WebContents* contents) {
  PostedDocumentWatcher::CreateForWebContents(contents);
}

bool PageAnswersForm(content::WebContents* contents) {
  return PostedDocument::GetForCurrentDocument(
             contents->GetPrimaryMainFrame()) ||
         EntryAnswersForm(contents);
}

bool PageRunsDownload(content::WebContents* contents) {
  content::DownloadManager* manager =
      contents->GetBrowserContext()->GetDownloadManager();
  if (!manager) {
    return false;
  }
  content::DownloadManager::DownloadVector items;
  manager->GetAllDownloads(&items);
  for (download::DownloadItem* item : items) {
    if (item->GetState() == download::DownloadItem::IN_PROGRESS &&
        content::DownloadItemUtils::GetOriginalWebContents(item) == contents) {
      return true;
    }
  }
  return false;
}

}
