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
