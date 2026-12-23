use super::dropdown::Row;
use serde_json::{Value, json};

pub const MISSING_CALL: &str = "the engine has no";
pub const SECRET_DOTS: &str = "••••••••";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Login {
    pub username: String,
    pub realm: String,
    pub matched: String,
}

pub fn normalized(origin: &str) -> String {
    origin.strip_suffix('/').unwrap_or(origin).to_lowercase()
}

pub fn row_id(login: &Login) -> String {
    format!("{}\n{}", login.realm, login.username)
}

pub fn row_of(login: &Login) -> Row {
    let title = if login.username.is_empty() {
        "No username".to_owned()
    } else {
        login.username.clone()
    };
    let detail = if login.matched == "exact" {
        SECRET_DOTS.to_owned()
    } else {
        url::Url::parse(&login.realm)
            .ok()
            .and_then(|u| u.host_str().map(str::to_owned))
            .unwrap_or_else(|| login.realm.clone())
    };
    let mut row = Row::new(&row_id(login), &title, &detail, "key.fill");
    row.muted = login.username.is_empty();
    row
}

pub fn shown_logins(logins: &[Login], typed: &str) -> Vec<Login> {
    let typed = typed.to_lowercase();
    logins
        .iter()
        .filter(|login| typed.is_empty() || login.username.to_lowercase().starts_with(&typed))
        .cloned()
        .collect()
}

pub fn logins_from(reply: &Value) -> Vec<Login> {
    reply
        .get("logins")
        .and_then(Value::as_array)
        .map(|entries| {
            entries
                .iter()
                .filter_map(|entry| {
                    Some(Login {
                        username: entry.get("username")?.as_str()?.to_owned(),
                        realm: entry.get("realm")?.as_str()?.to_owned(),
                        matched: entry
                            .get("match")
                            .and_then(Value::as_str)
                            .unwrap_or("exact")
                            .to_owned(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn stored(all: &Value) -> impl Iterator<Item = (&str, &str, &str)> {
    all.get("logins")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let read = |key: &str| entry.get(key).and_then(Value::as_str);
            Some((read("realm")?, read("username")?, read("password")?))
        })
        .filter(|(_, _, password)| !password.is_empty())
}

fn realm_origin(realm: &str) -> Option<String> {
    let origin = realm.strip_suffix('/')?;
    let parsed = url::Url::parse(realm).ok()?;
    (matches!(parsed.scheme(), "http" | "https") && parsed.path() == "/")
        .then(|| normalized(origin))
}

pub fn stored_logins(all: &Value, origin: &str, site_of: impl Fn(&str) -> String) -> Vec<Login> {
    let host = |origin: &str| {
        url::Url::parse(origin)
            .ok()
            .and_then(|url| url.host_str().map(str::to_owned))
            .unwrap_or_default()
    };
    let page_site = site_of(&host(origin));
    let mut found: Vec<Login> = Vec::new();
    for (realm, username, _) in stored(all) {
        let Some(from) = realm_origin(realm) else {
            continue;
        };
        let related = origin.starts_with("https://")
            && from.starts_with("https://")
            && !page_site.is_empty()
            && site_of(&host(&from)) == page_site;
        let matched = if from == origin {
            "exact"
        } else if related {
            "psl"
        } else {
            continue;
        };
        let login = Login {
            username: username.to_owned(),
            realm: realm.to_owned(),
            matched: matched.to_owned(),
        };
        if !found.contains(&login) {
            found.push(login);
        }
    }
    let exact: Vec<String> = found
        .iter()
        .filter(|login| login.matched == "exact")
        .map(|login| login.username.clone())
        .collect();
    found.retain(|login| login.matched == "exact" || !exact.contains(&login.username));
    found.sort_by_key(|login| login.matched != "exact");
    found
}

pub fn stored_password<'a>(all: &'a Value, realm: &str, username: &str) -> Option<&'a str> {
    stored(all)
        .find(|(from, name, _)| *from == realm && *name == username)
        .map(|(_, _, password)| password)
}

pub fn submitted_state(all: &Value, origin: &str, username: &str, password: &str) -> Value {
    let here: Vec<(&str, &str)> = stored(all)
        .filter(|(realm, _, _)| realm_origin(realm).as_deref() == Some(origin))
        .map(|(_, username, password)| (username, password))
        .collect();
    let known = here.iter().find(|(name, _)| *name == username).or_else(|| {
        username
            .is_empty()
            .then(|| {
                here.iter()
                    .find(|(_, saved)| *saved == password)
                    .or(here.first())
            })
            .flatten()
    });
    match known {
        None => json!({ "state": "save", "username": username, "usernames": [username] }),
        Some((_, saved)) if *saved == password => json!({ "state": "none" }),
        Some((name, _)) => {
            let usernames: Vec<&str> = if username.is_empty() {
                here.iter().map(|(name, _)| *name).collect()
            } else {
                vec![name]
            };
            json!({ "state": "update", "username": name, "usernames": usernames })
        }
    }
}

pub fn submitted_field(raw: Option<&Value>) -> Value {
    let pick = |key: &str| -> String {
        raw.and_then(|r| r.get(key))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .chars()
            .take(200)
            .collect()
    };
    json!({ "name": pick("name"), "id": pick("id"), "autocomplete": pick("autocomplete") })
}

pub fn lacks_call(reply: &Value) -> bool {
    reply
        .get("error")
        .and_then(Value::as_str)
        .is_some_and(|e| e.starts_with(MISSING_CALL))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_match_the_old_dropdown() {
        let exact = Login {
            username: "ann".into(),
            realm: "https://a.com/".into(),
            matched: "exact".into(),
        };
        let row = row_of(&exact);
        assert_eq!(row.title, "ann");
        assert_eq!(row.detail, SECRET_DOTS);
        assert_eq!(row.symbol, "key.fill");
        let blank = Login {
            username: String::new(),
            realm: "https://login.b.com/".into(),
            matched: "psl".into(),
        };
        let row = row_of(&blank);
        assert_eq!(row.title, "No username");
        assert_eq!(row.detail, "login.b.com");
        assert!(row.muted);
        assert_eq!(shown_logins(&[exact.clone(), blank], "AN"), vec![exact]);
    }

    fn vault() -> Value {
        json!({ "logins": [
            { "realm": "https://login.shop.com/", "username": "ann", "password": "one" },
            { "realm": "https://www.shop.com/", "username": "ann", "password": "two" },
            { "realm": "https://www.shop.com/", "username": "bob", "password": "three" },
            { "realm": "http://login.shop.com/", "username": "old", "password": "four" },
            { "realm": "https://login.shop.com/Router", "username": "basic", "password": "five" },
            { "realm": "https://notshop.com/", "username": "eve", "password": "six" },
            { "realm": "https://login.shop.com/", "username": "key", "passwordless": true },
        ] })
    }

    fn site(host: &str) -> String {
        let parts: Vec<&str> = host.rsplit('.').take(2).collect();
        parts.into_iter().rev().collect::<Vec<_>>().join(".")
    }

    #[test]
    fn a_page_is_offered_its_own_logins_first_and_never_another_sites() {
        let names: Vec<(String, String)> = stored_logins(&vault(), "https://login.shop.com", site)
            .into_iter()
            .map(|login| (login.username, login.matched))
            .collect();
        assert_eq!(
            names,
            [
                ("ann".to_owned(), "exact".to_owned()),
                ("bob".to_owned(), "psl".to_owned())
            ]
        );
        let insecure = stored_logins(&vault(), "http://login.shop.com", site);
        assert_eq!(insecure.len(), 1, "an http page never sees https logins");
        assert_eq!(insecure[0].username, "old");
    }

    #[test]
    fn only_the_picked_login_gives_its_password() {
        let vault = vault();
        assert_eq!(
            stored_password(&vault, "https://www.shop.com/", "ann"),
            Some("two")
        );
        assert_eq!(
            stored_password(&vault, "https://www.shop.com/", "key"),
            None
        );
    }

    #[test]
    fn a_submitted_login_is_saved_updated_or_left_alone() {
        let state = |name: &str, password: &str| {
            submitted_state(&vault(), "https://login.shop.com", name, password)
        };
        assert_eq!(state("ann", "one")["state"], "none");
        assert_eq!(state("ann", "new")["state"], "update");
        assert_eq!(state("carl", "new")["state"], "save");
        assert_eq!(state("", "new")["usernames"], json!(["ann"]));
    }

    #[test]
    fn replies_and_fields_are_cleaned() {
        let reply = json!({ "logins": [{ "username": "u", "realm": "r" }, { "realm": "x" }] });
        let logins = logins_from(&reply);
        assert_eq!(logins.len(), 1);
        assert_eq!(logins[0].matched, "exact");
        assert_eq!(normalized("HTTPS://A.com/"), "https://a.com");
        let field = submitted_field(Some(&json!({ "name": "p", "id": 3 })));
        assert_eq!(field, json!({ "name": "p", "id": "", "autocomplete": "" }));
        assert!(lacks_call(&json!({ "error": "the engine has no ac_x" })));
    }
}
