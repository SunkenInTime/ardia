use ardia_omnibox::url::host_of;

use crate::url::is_syncable_url;

struct SharedHost {
    host: &'static str,
    app_at_the_root: &'static str,
    apps: &'static [&'static str],
}

const OTHER_PAGES: &str = "";

const SHARED_HOSTS: [SharedHost; 2] = [
    SharedHost {
        host: "docs.google.com",
        app_at_the_root: "document",
        apps: &[
            "document",
            "spreadsheets",
            "presentation",
            "forms",
            "drawings",
        ],
    },
    SharedHost {
        host: "google.com",
        app_at_the_root: OTHER_PAGES,
        apps: &["maps", "travel"],
    },
];

fn app_on_shared_host(url: &str) -> Option<&'static str> {
    let host = host_of(url);
    let shared = SHARED_HOSTS.iter().find(|shared| shared.host == host)?;
    let url = url::Url::parse(url).ok()?;
    let mut parts = url.path().split('/').filter(|part| !part.is_empty());
    let mut first = parts.next();
    while matches!(first, Some("a" | "u")) {
        parts.next();
        first = parts.next();
    }
    let Some(first) = first else {
        return Some(shared.app_at_the_root);
    };
    let app = shared.apps.iter().find(|app| **app == first);
    Some(app.copied().unwrap_or(OTHER_PAGES))
}

#[must_use]
pub fn same_app(one: &str, other: &str) -> bool {
    host_of(one) == host_of(other) && app_on_shared_host(one) == app_on_shared_host(other)
}

#[must_use]
pub fn app_icon(url: &str) -> Option<&'static str> {
    if !is_syncable_url(url) {
        return None;
    }
    match app_on_shared_host(url)? {
        "document" => {
            Some("https://ssl.gstatic.com/docs/documents/images/docs-favicon-2026-v2.ico")
        }
        "spreadsheets" => {
            Some("https://ssl.gstatic.com/docs/spreadsheets/spreadsheets-2026-v3.ico")
        }
        "presentation" => {
            Some("https://ssl.gstatic.com/docs/presentations/images/favicon-2026-v2.ico")
        }
        "forms" => Some(
            "https://ssl.gstatic.com/images/branding/productlogos/forms_2026q3/v1/web-96dp/logo_forms_2026q3_color_2x_web_96dp.png",
        ),
        "drawings" => Some("https://ssl.gstatic.com/docs/drawings/images/favicon5.ico"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOCS: &str = "https://docs.google.com";

    #[test]
    fn every_listed_host_is_written_the_way_addresses_are_matched() {
        for shared in &SHARED_HOSTS {
            let address = format!("https://{}/", shared.host);
            assert_eq!(host_of(&address), shared.host);
            assert_eq!(app_on_shared_host(&address), Some(shared.app_at_the_root));
        }
    }

    #[test]
    fn an_app_on_a_shared_host_is_found_in_every_address_shape() {
        for app in SHARED_HOSTS[0].apps {
            for path in [
                format!("/{app}/d/1/edit#gid=0"),
                format!("/{app}/u/0/"),
                format!("/{app}/u/1/d/1/edit"),
                format!("/u/0/{app}/d/1"),
                format!("/a/example.com/{app}/d/1/edit"),
                format!("/a/example.com/u/2/{app}/d/1?usp=sharing"),
            ] {
                assert_eq!(
                    app_on_shared_host(&format!("{DOCS}{path}")),
                    Some(*app),
                    "{path}"
                );
            }
        }
        for root in ["", "/", "/u/0/", "/a/example.com/"] {
            let root = format!("{DOCS}{root}");
            assert!(same_app(&root, &format!("{DOCS}/document/u/0/")), "{root}");
        }
    }

    #[test]
    fn only_a_listed_docs_app_has_its_own_icon() {
        let mut icons = std::collections::HashSet::new();
        for app in SHARED_HOSTS[0].apps {
            let icon = app_icon(&format!("{DOCS}/{app}/u/0/d/1/edit?usp=sharing"));
            assert!(icons.insert(icon.expect(app)), "{app}");
        }
        assert_eq!(app_icon(DOCS), app_icon(&format!("{DOCS}/document/d/1")));
        for other in [
            "https://docs.google.com/open?id=1",
            "https://www.google.com/maps",
            "https://www.google.com/forms/about/",
            "https://sheets.example/spreadsheets/d/1",
            "ftp://docs.google.com/document/d/1",
            "",
        ] {
            assert_eq!(app_icon(other), None, "{other}");
        }
    }

    #[test]
    fn only_shared_hosts_have_several_apps() {
        for (one, other, same) in [
            (
                "https://docs.google.com/spreadsheets/d/1",
                "https://docs.google.com/document/d/2",
                false,
            ),
            (
                "https://docs.google.com/spreadsheets/d/1",
                "https://docs.google.com/spreadsheets/d/2",
                true,
            ),
            (
                "https://docs.google.com/spreadsheets/d/1",
                "https://docs.google.com/open?id=1",
                false,
            ),
            (
                "https://www.google.com/maps/@1,2,3z",
                "https://www.google.com/maps/place/x",
                true,
            ),
            (
                "https://www.google.com/maps",
                "https://www.google.com/search?q=a",
                false,
            ),
            (
                "https://www.google.com/",
                "https://www.google.com/search?q=a",
                true,
            ),
            (
                "https://mail.google.com/mail/",
                "https://mail.google.com/mail/u/0/",
                true,
            ),
            (
                "https://chat.example/client/T1/C1",
                "https://chat.example/client/T1/C2",
                true,
            ),
            (
                "https://social.example/home",
                "https://social.example/notifications",
                true,
            ),
            ("https://chat.example/", "https://login.example/", false),
        ] {
            assert_eq!(same_app(one, other), same, "{one} and {other}");
            assert_eq!(same_app(other, one), same, "{other} and {one}");
        }
    }
}
