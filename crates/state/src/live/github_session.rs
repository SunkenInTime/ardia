use std::collections::{HashMap, HashSet};

use serde::Deserialize;
use serde_json::Value;

use super::github::parse_time;
use super::{
    GithubSessionStatus, LiveError, LiveErrorKind, LiveFilters, LiveItem, LiveSourceId, Mergeable,
    PullRequestInfo, PullRequestLabel, PullRequestSection, ReviewState,
};

pub const PULLS_PAGE_URL: &str = "https://github.com/pulls/authored";

pub const PULLS_PAGE_SCRIPT: &str = r#"post('result', JSON.stringify((() => {
  const getJson = (path) => {
    const xhr = new XMLHttpRequest();
    xhr.open('GET', path, false);
    xhr.setRequestHeader('Accept', 'application/json');
    try { xhr.send(); } catch (e) { return { ok: false, signedOut: false, error: 'network' }; }
    const redirectedToLogin = (xhr.responseURL || '').indexOf('/login') !== -1;
    if (xhr.status === 401 || xhr.status === 403 || redirectedToLogin) {
      return { ok: false, signedOut: true, error: 'signedOut' };
    }
    if (xhr.status !== 200) {
      return { ok: false, signedOut: false, error: 'HTTP ' + xhr.status };
    }
    try { return { ok: true, json: JSON.parse(xhr.responseText) }; }
    catch (e) { return { ok: false, signedOut: false, error: 'invalid JSON' }; }
  };
  const pick = (json, keys) => {
    let cur = json;
    for (const key of keys) { if (!cur || typeof cur !== 'object') return null; cur = cur[key]; }
    return cur;
  };
  const slimLabels = (r) => {
    if (!Array.isArray(r.labels)) return [];
    return r.labels
      .map((l) => (l && typeof l === 'object') ? { name: l.name, color: l.color } : null)
      .filter((l) => l && typeof l.name === 'string' && typeof l.color === 'string')
      .slice(0, 20);
  };
  const slim = (r) => ({
    id: r.id,
    number: r.number,
    title: r.title,
    url: r.permalink,
    repo: r.repoNameWithOwner,
    author: r.author && r.author.displayLogin,
    updatedAt: r.updatedAt,
    draft: !!r.isDraft,
    comments: r.commentCount == null ? null : r.commentCount,
    category: r.category || null,
    labels: slimLabels(r),
  });
  const validRow = (r) => r && typeof r.id === 'string' && r.id.length > 0 && typeof r.number === 'number' && r.number > 0 && typeof r.title === 'string' && r.title.length > 0 && typeof r.url === 'string' && r.url.indexOf('https://github.com/') === 0 && typeof r.repo === 'string' && r.repo.length > 0;
  const slimDeferred = (r) => ({ id: r.id, review: r.reviewDecisionState || null });
  const loginMeta = document.querySelector('meta[name="user-login"]');
  const onLogin = (typeof location !== 'undefined' && location && typeof location.pathname === 'string' && location.pathname.indexOf('/login') !== -1);
  if (onLogin || (loginMeta && !loginMeta.content)) return { signedOut: true };
  if (!loginMeta) return { signedOut: false, error: 'GitHub page unavailable', authored: [], reviewRequested: [], deferred: [], conflicts: [] };
  const login = loginMeta.content;
  let error = null;
  const MAX_PAGES = 4;
  const listAll = (first, path, keys) => {
    const out = [];
    const infoKeys = keys.slice(0, -1).concat(['pageInfo']);
    for (let page = 1; page <= MAX_PAGES; page++) {
      const res = page === 1 ? first : getJson(path + '?page=' + page);
      if (!res.ok) {
        if (res.signedOut) return null;
        error = error || res.error || 'failed to load pulls page ' + page;
        break;
      }
      const raw = pick(res.json, keys);
      if (!Array.isArray(raw)) {
        error = error || 'unexpected pulls payload shape';
        break;
      }
      let rows = [];
      try { rows = raw.filter(Boolean).map(slim); }
      catch (e) { error = error || String((e && e.message) || e); rows = []; }
      if (rows.length > 0 && rows.some((row) => !validRow(row))) {
        error = error || 'unexpected pulls row shape';
        break;
      }
      out.push(...rows);
      const info = pick(res.json, infoKeys) || {};
      if (!rows.length || Number(info.currentPage) !== page || !(Number(info.totalPages) > page)) break;
    }
    return out;
  };
  const DASHBOARD_KEYS = ['payload', 'pullsDashboardSurfaceContentRoute', 'results'];
  const authoredRes = getJson('/pulls/authored');
  if (!authoredRes.ok) {
    if (authoredRes.signedOut) return { signedOut: true };
    return { signedOut: false, login, error: authoredRes.error || 'failed to load authored pulls', authored: [], reviewRequested: [], deferred: [], conflicts: [] };
  }
  const authored = listAll(authoredRes, '/pulls/authored', DASHBOARD_KEYS);
  if (authored === null) return { signedOut: true };
  const reviewsRes = getJson('/pulls/reviews');
  if (!reviewsRes.ok && reviewsRes.signedOut) return { signedOut: true };
  const reviewRequested = reviewsRes.ok ? listAll(reviewsRes, '/pulls/reviews', DASHBOARD_KEYS) : [];
  if (reviewRequested === null) return { signedOut: true };
  if (!reviewsRes.ok) error = error || reviewsRes.error;
  const conflicts = [];
  for (const filter of ['waiting-for-review', 'ready-to-merge']) {
    const res = getJson('/pulls/inbox/queries?filter=' + filter + '&max_pr_age=1m');
    if (!res.ok) continue;
    try {
      const rows = pick(res.json, ['payload', 'pullsInboxSurfaceContentRoute', 'results']);
      if (!Array.isArray(rows)) continue;
      for (const r of rows) {
        if (r && r.id && r.category === 'MERGE_CONFLICTS' && conflicts.indexOf(r.id) === -1) conflicts.push(r.id);
      }
    } catch (e) { error = error || String((e && e.message) || e); }
  }
  const deferred = [];
  const ids = [].concat(authored, reviewRequested).map((r) => r.id).filter(Boolean);
  for (let i = 0; i < ids.length; i += 25) {
    const chunk = ids.slice(i, i + 25);
    const res = getJson('/pulls/inbox/deferred?page=1&' + chunk.map((id) => 'ids[]=' + encodeURIComponent(id)).join('&'));
    if (!res.ok) continue;
    try {
      const rows = pick(res.json, ['payload', 'pullsInboxSurfaceContentDeferredData', 'results']);
      if (!Array.isArray(rows)) continue;
      deferred.push(...rows.filter(Boolean).map(slimDeferred));
    } catch (e) { error = error || String((e && e.message) || e); }
  }
  return error
    ? { signedOut: false, login, error, authored: [], reviewRequested: [], deferred: [], conflicts: [] }
    : { signedOut: false, login, authored, reviewRequested, deferred, conflicts };
})()))"#;

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullsLabel {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub color: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullsDeferred {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub review: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullsPageItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub number: u64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub repo: String,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub draft: bool,
    #[serde(default)]
    pub comments: Option<u64>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub labels: Vec<PullsLabel>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PullsPage {
    #[serde(default)]
    pub signed_out: bool,
    #[serde(default)]
    pub login: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub authored: Vec<PullsPageItem>,
    #[serde(default)]
    pub review_requested: Vec<PullsPageItem>,
    #[serde(default)]
    pub deferred: Vec<PullsDeferred>,
    #[serde(default)]
    pub conflicts: Vec<String>,
}

pub fn parse_pulls_page(value: &Value) -> Result<PullsPage, LiveError> {
    let Some(map) = value.as_object() else {
        return Err(LiveError::new(
            LiveErrorKind::Other,
            "GitHub's session page couldn't be read",
        ));
    };
    let page: PullsPage = serde_json::from_value(value.clone()).map_err(|_| {
        LiveError::new(
            LiveErrorKind::Other,
            "GitHub's session page couldn't be read",
        )
    })?;
    if page.signed_out {
        return Err(LiveError::new(
            LiveErrorKind::SignedOut,
            "Sign in to github.com in this profile",
        ));
    }
    if let Some(err) = page.error.as_deref().filter(|s| !s.trim().is_empty()) {
        return Err(LiveError::new(LiveErrorKind::Other, err));
    }
    let has_lists = map.get("authored").is_some_and(Value::is_array)
        && map.get("reviewRequested").is_some_and(Value::is_array);
    if !has_lists {
        return Err(LiveError::new(
            LiveErrorKind::Other,
            "GitHub's session page had an unexpected shape",
        ));
    }
    let invalid_row = page
        .authored
        .iter()
        .chain(page.review_requested.iter())
        .any(|it| !valid_pulls_item(it));
    if invalid_row {
        return Err(LiveError::new(
            LiveErrorKind::Other,
            "GitHub's session page had an unexpected pull request row",
        ));
    }
    Ok(page)
}

pub fn session_status(raw: &Value) -> Option<GithubSessionStatus> {
    let Ok(page) = serde_json::from_value::<PullsPage>(raw.clone()) else {
        return None;
    };
    if page.signed_out {
        return Some(GithubSessionStatus::SignedOut);
    }
    page.login
        .as_deref()
        .map(|login| GithubSessionStatus::SignedIn {
            login: login.to_owned(),
        })
}

fn safe_github_url(url: &str) -> bool {
    url.starts_with("https://github.com/")
        && url.contains("/pull/")
        && !url.chars().any(char::is_whitespace)
}

fn valid_pulls_item(it: &PullsPageItem) -> bool {
    !it.id.is_empty()
        && !it.repo.is_empty()
        && !it.title.is_empty()
        && it.number > 0
        && safe_github_url(&it.url)
}

fn clean_labels(raw: &[PullsLabel]) -> Vec<PullRequestLabel> {
    raw.iter()
        .filter(|label| !label.name.trim().is_empty() && !label.color.trim().is_empty())
        .take(20)
        .map(|label| PullRequestLabel {
            name: label.name.trim().to_owned(),
            color: label.color.trim().trim_start_matches('#').to_owned(),
        })
        .filter(|label| {
            label.color.len() == 6 && label.color.bytes().all(|b| b.is_ascii_hexdigit())
        })
        .collect()
}

pub fn map_pulls_page(page: &PullsPage, filters: LiveFilters) -> Vec<LiveItem> {
    if page.signed_out || page.error.as_deref().is_some_and(|s| !s.trim().is_empty()) {
        return Vec::new();
    }
    let reviews: HashMap<&str, Option<&str>> = page
        .deferred
        .iter()
        .map(|d| (d.id.as_str(), d.review.as_deref()))
        .collect();
    let conflicts: HashSet<&str> = page.conflicts.iter().map(String::as_str).collect();
    let map_section = |rows: &[PullsPageItem], section: PullRequestSection| -> Vec<LiveItem> {
        rows.iter()
            .filter(|it| valid_pulls_item(it))
            .map(|it| {
                let author_login = it.author.as_deref().filter(|s| !s.trim().is_empty());
                let review = match reviews.get(it.id.as_str()).copied().flatten() {
                    Some("APPROVED") => Some(ReviewState::Approved),
                    Some("CHANGES_REQUESTED") => Some(ReviewState::ChangesRequested),
                    Some("REVIEW_REQUIRED") => Some(ReviewState::Required),
                    _ => None,
                };
                let mergeable = if it.category.as_deref() == Some("MERGE_CONFLICTS")
                    || conflicts.contains(it.id.as_str())
                {
                    Mergeable::Conflicting
                } else {
                    Mergeable::Unknown
                };
                LiveItem {
                    id: format!("github:{}", it.id),
                    source: LiveSourceId::Github,
                    url: it.url.clone(),
                    title: it.title.clone(),
                    subtitle: format!("{} #{}", it.repo, it.number),
                    icon: None,
                    updated_at: parse_time(&it.updated_at),
                    section: Some(section),
                    pr: Some(PullRequestInfo {
                        number: it.number,
                        repo: it.repo.clone(),
                        author: author_login.unwrap_or("ghost").to_owned(),
                        author_avatar: author_login
                            .map(|login| format!("https://github.com/{login}.png?size=64")),
                        draft: it.draft,
                        head_ref: String::new(),
                        base_ref: String::new(),
                        review,
                        mergeable,
                        checks: Vec::new(),
                        comments: it.comments.unwrap_or(0),
                        comments_unknown: it.comments.is_none(),
                        unresolved_threads: 0,
                        additions: 0,
                        deletions: 0,
                        changed_files: 0,
                        labels: clean_labels(&it.labels),
                        stack: None,
                    }),
                    doc: None,
                }
            })
            .collect()
    };

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    if filters.authored {
        for item in map_section(&page.authored, PullRequestSection::Authored) {
            if seen.insert(item.id.clone()) {
                out.push(item);
            }
        }
    }
    if filters.review_requests {
        for item in map_section(&page.review_requested, PullRequestSection::Review) {
            if seen.insert(item.id.clone()) {
                out.push(item);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn sample_page() -> Value {
        json!({
            "signedOut": false,
            "login": "octofixture",
            "authored": [
                {
                    "id": "PR_kwDOFIXTURE1",
                    "number": 101,
                    "title": "Fixture authored pull",
                    "url": "https://github.com/fixtures-org/fixtures-repo/pull/101",
                    "repo": "fixtures-org/fixtures-repo",
                    "author": "octofixture",
                    "updatedAt": "2026-11-14T10:00:00+00:00",
                    "draft": false,
                    "comments": 2,
                    "category": null,
                    "labels": [
                        { "name": "bug", "color": "ff0000" },
                        { "name": "ui", "color": "#00ff00" },
                        { "name": "bad-color", "color": "not-hex" },
                        { "name": "", "color": "ffffff" }
                    ]
                }
            ],
            "reviewRequested": [
                {
                    "id": "PR_kwDOFIXTURE2",
                    "number": 102,
                    "title": "Fixture review pull",
                    "url": "https://github.com/fixtures-org/fixtures-repo/pull/102",
                    "repo": "fixtures-org/fixtures-repo",
                    "author": "anotherfixture",
                    "updatedAt": "2026-11-14T11:00:00+00:00",
                    "draft": true,
                    "comments": null,
                    "category": "MERGE_CONFLICTS",
                    "labels": []
                }
            ],
            "deferred": [
                { "id": "PR_kwDOFIXTURE1", "review": "REVIEW_REQUIRED" },
                { "id": "PR_kwDOFIXTURE2", "review": "CHANGES_REQUESTED" }
            ],
            "conflicts": ["PR_kwDOFIXTURE1"]
        })
    }

    #[test]
    fn maps_signed_in_sections_labels_conflicts_and_unknown_comments() {
        let page = parse_pulls_page(&sample_page()).expect("valid page");
        let items = map_pulls_page(
            &page,
            LiveFilters {
                authored: true,
                review_requests: true,
            },
        );
        assert_eq!(items.len(), 2);

        let authored = &items[0];
        assert_eq!(authored.id, "github:PR_kwDOFIXTURE1");
        assert_eq!(authored.section, Some(PullRequestSection::Authored));
        assert_eq!(authored.subtitle, "fixtures-org/fixtures-repo #101");
        let pr = authored.pr.as_ref().expect("pr info");
        assert_eq!(pr.review, Some(ReviewState::Required));
        assert_eq!(pr.mergeable, Mergeable::Conflicting);
        assert_eq!(pr.comments, 2);
        assert!(!pr.comments_unknown);
        assert_eq!(
            pr.labels,
            vec![
                PullRequestLabel {
                    name: "bug".into(),
                    color: "ff0000".into()
                },
                PullRequestLabel {
                    name: "ui".into(),
                    color: "00ff00".into()
                },
            ]
        );

        let review = &items[1];
        assert_eq!(review.id, "github:PR_kwDOFIXTURE2");
        assert_eq!(review.section, Some(PullRequestSection::Review));
        let rpr = review.pr.as_ref().expect("review pr info");
        assert!(rpr.draft);
        assert_eq!(rpr.review, Some(ReviewState::ChangesRequested));
        assert_eq!(rpr.mergeable, Mergeable::Conflicting);
        assert_eq!(rpr.comments, 0);
        assert!(rpr.comments_unknown);
    }

    #[test]
    fn parse_pulls_page_distinguishes_signed_out_from_extractor_errors() {
        let signed_out = parse_pulls_page(&json!({ "signedOut": true })).unwrap_err();
        assert_eq!(signed_out.kind, LiveErrorKind::SignedOut);

        let failed = parse_pulls_page(&json!({
            "signedOut": false,
            "login": "octo",
            "error": "HTTP 503",
            "authored": [],
            "reviewRequested": []
        }))
        .unwrap_err();
        assert_eq!(failed.kind, LiveErrorKind::Other);
        assert_eq!(failed.message, "HTTP 503");

        let valid_empty = parse_pulls_page(&json!({
            "signedOut": false,
            "login": "octo",
            "authored": [],
            "reviewRequested": []
        }))
        .expect("empty signed-in list succeeds");
        assert!(map_pulls_page(&valid_empty, LiveFilters::default()).is_empty());

        let missing_lists = parse_pulls_page(&json!({})).unwrap_err();
        assert_eq!(missing_lists.kind, LiveErrorKind::Other);

        let bad_row = parse_pulls_page(&json!({
            "signedOut": false,
            "login": "octo",
            "authored": [{ "id": "PR_1", "number": 1, "title": "No url", "repo": "o/r", "url": "" }],
            "reviewRequested": []
        }))
        .unwrap_err();
        assert_eq!(bad_row.kind, LiveErrorKind::Other);

        let non_github_url = parse_pulls_page(&json!({
            "signedOut": false,
            "login": "octo",
            "authored": [{
                "id": "PR_1",
                "number": 1,
                "title": "Bad host",
                "repo": "o/r",
                "url": "https://evil.example/o/r/pull/1"
            }],
            "reviewRequested": []
        }))
        .unwrap_err();
        assert_eq!(non_github_url.kind, LiveErrorKind::Other);
    }

    #[test]
    fn deduplicates_item_present_in_both_sections_preferring_authored() {
        let mut page = parse_pulls_page(&sample_page()).expect("valid page");
        page.review_requested.push(page.authored[0].clone());
        let items = map_pulls_page(&page, LiveFilters::default());
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, "github:PR_kwDOFIXTURE1");
        assert_eq!(items[0].section, Some(PullRequestSection::Authored));
    }

    #[test]
    fn honours_folder_filters() {
        let page = parse_pulls_page(&sample_page()).expect("valid page");
        let only_review = map_pulls_page(
            &page,
            LiveFilters {
                authored: false,
                review_requests: true,
            },
        );
        assert_eq!(only_review.len(), 1);
        assert_eq!(only_review[0].section, Some(PullRequestSection::Review));

        let only_authored = map_pulls_page(
            &page,
            LiveFilters {
                authored: true,
                review_requests: false,
            },
        );
        assert_eq!(only_authored.len(), 1);
        assert_eq!(only_authored[0].section, Some(PullRequestSection::Authored));
    }

    #[test]
    fn script_posts_result_for_page_script_guard() {
        assert!(PULLS_PAGE_SCRIPT.starts_with("post('result', JSON.stringify("));
    }
}
