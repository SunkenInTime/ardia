use zeroize::Zeroizing;

use super::Credential;

const URL_KEYS: [&str; 7] = [
    "url",
    "login_uri",
    "website",
    "web site",
    "origin",
    "hostname",
    "login url",
];
const USER_KEYS: [&str; 7] = [
    "username",
    "login_username",
    "login",
    "user",
    "user name",
    "login name",
    "email",
];
const PASS_KEYS: [&str; 3] = ["password", "login_password", "pass"];

pub fn rows(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text
        .strip_prefix('\u{FEFF}')
        .unwrap_or(text)
        .chars()
        .peekable();
    let end_row = |row: &mut Vec<String>, field: &mut String, rows: &mut Vec<Vec<String>>| {
        row.push(std::mem::take(field));
        let taken = std::mem::take(row);
        if !(taken.len() == 1 && taken[0].is_empty()) {
            rows.push(taken);
        }
    };
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => quoted = true,
            ',' => row.push(std::mem::take(&mut field)),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                end_row(&mut row, &mut field, &mut rows);
            }
            '\n' => end_row(&mut row, &mut field, &mut rows),
            _ => field.push(c),
        }
    }
    if !field.is_empty() || !row.is_empty() {
        end_row(&mut row, &mut field, &mut rows);
    }
    rows
}

pub fn passwords(text: &str) -> Result<(Vec<Credential>, usize), String> {
    let all = rows(text);
    let header: Vec<String> = all
        .first()
        .ok_or("The file is empty")?
        .iter()
        .map(|h| h.trim().to_lowercase())
        .collect();
    let column = |key: &str| header.iter().position(|h| h == key);
    let url = URL_KEYS.into_iter().find_map(column);
    let pass = PASS_KEYS.into_iter().find_map(column);
    let (Some(url), Some(pass)) = (url, pass) else {
        return Err("This CSV doesn't have url and password columns".into());
    };
    let users = USER_KEYS.map(column);
    let realm = column("httprealm");
    let field = |row: &Vec<String>, i: Option<usize>| {
        i.and_then(|i| row.get(i))
            .filter(|v| !v.is_empty())
            .cloned()
    };
    let filled = all
        .iter()
        .skip(1)
        .filter(|row| row.iter().any(|v| !v.is_empty()))
        .count();
    let credentials: Vec<Credential> = all
        .iter()
        .skip(1)
        .filter_map(|row| {
            let site = field(row, Some(url))?;
            let password = field(row, Some(pass))?;
            Some(Credential {
                url: site,
                username: users
                    .iter()
                    .find_map(|&i| field(row, i))
                    .unwrap_or_default(),
                password: Zeroizing::new(password),
                realm: field(row, realm),
            })
        })
        .collect();
    let left_out = filled - credentials.len();

    Ok((credentials, left_out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_fields_keep_commas_quotes_and_newlines() {
        let parsed = rows("\u{FEFF}a,b\r\n\"x,\"\"y\"\"\",\"line\nnext\"\n\n");
        assert_eq!(
            parsed,
            vec![
                vec!["a".to_owned(), "b".to_owned()],
                vec!["x,\"y\"".to_owned(), "line\nnext".to_owned()]
            ]
        );
    }

    #[test]
    fn safari_passwords_export_reads() {
        let text =
            std::fs::read_to_string(crate::fixture("safari/Safari Export/Passwords.csv")).unwrap();
        let (creds, left_out) = passwords(&text).unwrap();
        assert_eq!(creds[0].url, "https://apple.example/");
        assert_eq!(creds[0].username, "me@example.com");
        assert_eq!(creds[0].password.as_str(), "pa,ss\"word");
        assert_eq!(left_out, 1);
        assert!(passwords("name,note\nx,y").is_err());
        assert!(passwords("").is_err());
    }

    #[test]
    fn proton_pass_uses_email_only_for_rows_without_a_username() {
        let (creds, left_out) = passwords(
            "type,name,url,autofillUrls,email,username,password,note,totp,createTime,modifyTime,vault\n\
             login,Shop,https://shop.example/,,me@example.com,,made-up-1,,,1,1,Personal\n\
             login,Forum,https://forum.example/,,me@example.com,nick,made-up-2,,,1,1,Personal\n\
             login,Other,https://other.example/,,,,made-up-3,,,1,1,Personal\n",
        )
        .unwrap();
        assert_eq!(left_out, 0);
        assert_eq!(creds.len(), 3);
        assert_eq!(creds[0].username, "me@example.com");
        assert_eq!(creds[1].username, "nick");
        assert_eq!(creds[2].username, "");
    }

    #[test]
    fn keepass_reads_login_name() {
        let (creds, left_out) = passwords(
            r#""Account","Login Name","Password","Web Site","Comments"
"Mail","me","made-up-4","https://mail.example/","""#,
        )
        .unwrap();
        assert_eq!(left_out, 0);
        assert_eq!(creds[0].username, "me");
    }

    #[test]
    fn username_aliases_take_priority_over_email_even_when_email_comes_first() {
        for alias in [
            "username",
            "login_username",
            "login",
            "user",
            "User Name",
            "Login Name",
        ] {
            let text = format!(
                "url,password,email,{alias}\n\
                 https://a.example/,pw,a@example.com, nick \n\
                 https://b.example/,pw,b@example.com\n"
            );
            let (creds, _) = passwords(&text).unwrap();
            assert_eq!(creds[0].username, " nick ", "{alias}");
            assert_eq!(creds[1].username, "b@example.com", "{alias}");
        }
    }

    #[test]
    fn password_exports_keep_their_existing_username_columns() {
        for (file, expected) in [
            ("bitwarden.csv", "bw-user"),
            ("chrome-passwords.csv", "alex@example.com"),
            ("firefox-passwords.csv", "fox@example.com"),
        ] {
            let text = std::fs::read_to_string(crate::fixture(&format!("csv/{file}"))).unwrap();
            let (creds, left_out) = passwords(&text).unwrap();
            assert_eq!(left_out, 0, "{file}");
            assert_eq!(creds[0].username, expected, "{file}");
        }
    }

    #[test]
    fn rows_without_a_url_or_password_are_counted_but_blank_ones_are_not() {
        let (creds, left_out) = passwords(
            "url,username,password\nhttps://a.example/,me,pw\nhttps://b.example/,me,\n,me,pw\n,,\n",
        )
        .unwrap();
        assert_eq!(creds.len(), 1);
        assert_eq!(creds[0].url, "https://a.example/");
        assert_eq!(left_out, 2);
    }
}
