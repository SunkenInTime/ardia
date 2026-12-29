use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use super::chromium_secrets::{Key, decrypt_secret};
use super::sqlite::Snapshot;
use super::{ImportedAddress, ImportedCard, card_digit_count};

const NAME_FIRST: i64 = 3;
const NAME_LAST: i64 = 5;
const NAME_FULL: i64 = 7;
const EMAIL: i64 = 9;
const PHONE: i64 = 14;
const LINE_1: i64 = 30;
const LINE_2: i64 = 31;
const CITY: i64 = 33;
const STATE: i64 = 34;
const ZIP: i64 = 35;
const COUNTRY: i64 = 36;
const COMPANY: i64 = 60;
const STREET: i64 = 77;

const TOKEN_TABLES: [(&str, &str); 3] = [
    ("addresses", "address_type_tokens"),
    ("local_addresses", "local_addresses_type_tokens"),
    ("contact_info", "contact_info_type_tokens"),
];

pub const NO_AUTOFILL: &str = "No autofill data in this profile";
pub const CANCELLED: &str = "The import was cancelled";
pub const MAX_ADDRESSES: usize = 10_000;
pub const MAX_CARDS: usize = 10_000;
const MAX_TOKENS: usize = 40 * MAX_ADDRESSES;

fn stoppable(
    db: &Snapshot,
    sql: &str,
    stop: &dyn Fn() -> bool,
    mut each: impl FnMut(&super::sqlite::Row<'_>) -> bool,
) -> Result<(), String> {
    let mut cancelled = false;
    db.query(sql, |row| {
        if stop() {
            cancelled = true;
            return false;
        }
        each(row)
    })?;
    if cancelled {
        return Err(CANCELLED.into());
    }
    Ok(())
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub addresses: Vec<ImportedAddress>,
    pub cards: Vec<ImportedCard>,
    pub undecryptable: usize,
    pub locked_cards: usize,
}

fn non_empty(text: Option<String>) -> Option<String> {
    text.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty())
}

fn joined(parts: &[Option<&String>], separator: &str) -> Option<String> {
    let kept: Vec<&str> = parts
        .iter()
        .flatten()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .collect();
    (!kept.is_empty()).then(|| kept.join(separator))
}

fn token_addresses(
    db: &Snapshot,
    table: &str,
    tokens: &str,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<(String, ImportedAddress)>, String> {
    let mut order = Vec::new();
    let mut wanted = HashSet::new();
    stoppable(
        db,
        &format!("SELECT guid FROM {table} ORDER BY rowid"),
        stop,
        |row| {
            if let Some(guid) = row.text("guid")
                && wanted.insert(guid.clone())
            {
                order.push(guid);
            }
            order.len() < MAX_ADDRESSES
        },
    )?;
    let mut values: HashMap<String, HashMap<i64, String>> = HashMap::new();
    let mut seen = 0usize;
    stoppable(
        db,
        &format!("SELECT guid, type, value FROM {tokens}"),
        stop,
        |row| {
            seen += 1;
            if let (Some(guid), Some(kind), Some(value)) = (
                row.text("guid").filter(|g| wanted.contains(g)),
                row.int("type"),
                non_empty(row.text("value")),
            ) {
                values.entry(guid).or_default().insert(kind, value);
            }
            seen < MAX_TOKENS
        },
    )?;
    Ok(order
        .into_iter()
        .filter_map(|guid| {
            let f = values.get(&guid)?;
            let address = ImportedAddress {
                name: f
                    .get(&NAME_FULL)
                    .cloned()
                    .or_else(|| joined(&[f.get(&NAME_FIRST), f.get(&NAME_LAST)], " ")),
                organization: f.get(&COMPANY).cloned(),
                street: f
                    .get(&STREET)
                    .cloned()
                    .or_else(|| joined(&[f.get(&LINE_1), f.get(&LINE_2)], "\n")),
                city: f.get(&CITY).cloned(),
                state: f.get(&STATE).cloned(),
                postal_code: f.get(&ZIP).cloned(),
                country: f.get(&COUNTRY).map(|c| c.to_uppercase()),
                phone: f.get(&PHONE).cloned(),
                email: f.get(&EMAIL).cloned(),
            };
            Some((guid, address))
        })
        .collect())
}

fn first_values(
    db: &Snapshot,
    table: &str,
    wanted: &HashSet<String>,
    stop: &dyn Fn() -> bool,
    build: impl Fn(&super::sqlite::Row<'_>) -> Option<String>,
) -> Result<HashMap<String, String>, String> {
    let mut out = HashMap::new();
    if !db.table_exists(table) {
        return Ok(out);
    }
    let mut seen = 0usize;
    stoppable(
        db,
        &format!("SELECT * FROM {table} ORDER BY rowid"),
        stop,
        |row| {
            seen += 1;
            if let Some(guid) = row.text("guid")
                && wanted.contains(&guid)
                && !out.contains_key(&guid)
                && let Some(value) = build(row)
            {
                out.insert(guid, value);
            }
            seen < MAX_TOKENS
        },
    )?;
    Ok(out)
}

fn legacy_addresses(
    db: &Snapshot,
    stop: &dyn Fn() -> bool,
) -> Result<Vec<(String, ImportedAddress)>, String> {
    let mut wanted = HashSet::new();
    stoppable(
        db,
        "SELECT guid FROM autofill_profiles ORDER BY rowid",
        stop,
        |row| {
            if let Some(guid) = row.text("guid") {
                wanted.insert(guid);
            }
            wanted.len() < MAX_ADDRESSES
        },
    )?;
    let names = first_values(db, "autofill_profile_names", &wanted, stop, |row| {
        non_empty(row.text("full_name")).or_else(|| {
            let parts = [
                row.text("first_name"),
                row.text("middle_name"),
                row.text("last_name"),
            ];
            joined(&parts.iter().map(Option::as_ref).collect::<Vec<_>>(), " ")
        })
    })?;
    let emails = first_values(db, "autofill_profile_emails", &wanted, stop, |row| {
        non_empty(row.text("email"))
    })?;
    let phones = first_values(db, "autofill_profile_phones", &wanted, stop, |row| {
        non_empty(row.text("number"))
    })?;
    let mut out = Vec::new();
    stoppable(
        db,
        "SELECT * FROM autofill_profiles ORDER BY rowid",
        stop,
        |row| {
            let Some(guid) = row.text("guid").filter(|g| wanted.contains(g)) else {
                return out.len() < MAX_ADDRESSES;
            };
            let (line_1, line_2) = (row.text("address_line_1"), row.text("address_line_2"));
            out.push((
                guid.clone(),
                ImportedAddress {
                    name: names.get(&guid).cloned(),
                    organization: non_empty(row.text("company_name")),
                    street: non_empty(row.text("street_address"))
                        .or_else(|| joined(&[line_1.as_ref(), line_2.as_ref()], "\n")),
                    city: non_empty(row.text("city")),
                    state: non_empty(row.text("state")),
                    postal_code: non_empty(row.text("zipcode")),
                    country: non_empty(row.text("country_code")).map(|c| c.to_uppercase()),
                    phone: phones.get(&guid).cloned(),
                    email: emails.get(&guid).cloned(),
                },
            ));
            out.len() < MAX_ADDRESSES
        },
    )?;
    Ok(out)
}

pub fn load(profile: &Path, key: Option<&Key>, cancel: &AtomicBool) -> Result<Outcome, String> {
    let file = profile.join("Web Data");
    match std::fs::symlink_metadata(&file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(NO_AUTOFILL.into()),
        Err(e) => Err(format!("Couldn't read Web Data: {e}")),
        Ok(_) => load_database(&file, key, cancel),
    }
}

pub fn load_database(
    file: &Path,
    key: Option<&Key>,
    cancel: &AtomicBool,
) -> Result<Outcome, String> {
    let db = Snapshot::copying(file)?;
    let stopped = || cancel.load(Ordering::Acquire);
    let mut addresses = Vec::new();
    let mut guids = HashSet::new();
    for (table, tokens) in TOKEN_TABLES {
        if !(db.table_exists(table) && db.table_exists(tokens)) {
            continue;
        }
        if stopped() {
            return Err(CANCELLED.into());
        }
        for (guid, address) in token_addresses(&db, table, tokens, &stopped)? {
            if guids.insert(guid) {
                addresses.push(address);
            }
        }
    }
    if db.table_exists("autofill_profiles") {
        if stopped() {
            return Err(CANCELLED.into());
        }
        for (guid, address) in legacy_addresses(&db, &stopped)? {
            if guids.insert(guid) {
                addresses.push(address);
            }
        }
    }
    let mut seen = HashSet::new();
    let unique: Vec<ImportedAddress> = addresses
        .into_iter()
        .filter(|address| !address.is_empty() && seen.insert(address.clone()))
        .take(MAX_ADDRESSES)
        .collect();
    let mut out = Outcome {
        addresses: unique,
        ..Outcome::default()
    };
    if db.table_exists("credit_cards") {
        let mut cancelled = false;
        db.query("SELECT * FROM credit_cards", |row| {
            if stopped() {
                cancelled = true;
                return false;
            }
            if row
                .byte_len("card_number_encrypted")
                .is_some_and(|n| n > super::chromium_secrets::MAX_SECRET_FIELD_BYTES)
            {
                out.undecryptable += 1;
                return true;
            }
            let Some(blob) = row.blob("card_number_encrypted").filter(|b| !b.is_empty()) else {
                return true;
            };
            let Some(key) = key else {
                out.locked_cards += 1;
                return true;
            };
            let Some(number) =
                decrypt_secret(&blob, key, None).filter(|n| card_digit_count(n).is_some())
            else {
                out.undecryptable += 1;
                return true;
            };
            let month = row
                .int("expiration_month")
                .filter(|m| (1..=12).contains(m))
                .map(|m| m as u32);
            let year = row
                .int("expiration_year")
                .filter(|y| *y > 0 && *y < 100_000)
                .map(|y| (if y < 100 { 2000 + y } else { y }) as u32);
            out.cards.push(ImportedCard {
                name: non_empty(row.text("name_on_card")),
                number,
                exp_month: month,
                exp_year: year,
                nickname: non_empty(row.text("nickname")),
            });
            out.cards.len() < MAX_CARDS
        })?;
        if cancelled {
            return Err(CANCELLED.into());
        }
    }
    let known = ["credit_cards", "autofill_profiles"]
        .into_iter()
        .chain(TOKEN_TABLES.iter().map(|(table, _)| *table))
        .any(|table| db.table_exists(table));
    if !known {
        return Err("Web Data has no autofill tables".into());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixture;

    fn chrome() -> std::path::PathBuf {
        fixture("home/Library/Application Support/Google/Chrome/Default")
    }

    fn fixture_key() -> Key {
        let secrets: serde_json::Value =
            serde_json::from_slice(&std::fs::read(fixture("secrets.json")).unwrap()).unwrap();
        super::super::chromium_secrets::derive_key(
            secrets["chromiumSafeStorageSecret"]
                .as_str()
                .unwrap()
                .as_bytes(),
        )
    }

    fn text(s: &str) -> Option<String> {
        Some(s.to_owned())
    }

    #[test]
    fn web_data_brings_addresses_and_cards_like_the_old_reader() {
        let key = fixture_key();
        let outcome = load(&chrome(), Some(&key), &AtomicBool::new(false)).unwrap();
        assert_eq!(
            outcome.addresses,
            vec![
                ImportedAddress {
                    name: text("Alex Example"),
                    organization: text("Ardia Ltd"),
                    street: text("1 Example Way\nSuite 2"),
                    city: text("Cupertino"),
                    state: text("CA"),
                    postal_code: text("95014"),
                    country: text("US"),
                    phone: text("+14155550100"),
                    email: text("alex@example.com"),
                },
                ImportedAddress {
                    name: text("Sam Smith"),
                    street: text("10 High Street\nFlat 1"),
                    city: text("London"),
                    postal_code: text("SW1A 1AA"),
                    country: text("GB"),
                    ..ImportedAddress::default()
                },
                ImportedAddress {
                    name: text("Lee Legacy"),
                    street: text("5 Old Road"),
                    city: text("Berlin"),
                    postal_code: text("10115"),
                    country: text("DE"),
                    phone: text("+49301234567"),
                    email: text("lee@example.de"),
                    ..ImportedAddress::default()
                },
            ]
        );
        let cards: Vec<String> = outcome
            .cards
            .iter()
            .map(|c| {
                format!(
                    "{:?} {} {:?} {:?} {:?}",
                    c.name,
                    c.number.as_str(),
                    c.exp_month,
                    c.exp_year,
                    c.nickname
                )
            })
            .collect();
        assert_eq!(
            cards,
            vec![
                "Some(\"Alex Example\") 4111111111111111 Some(4) Some(2030) Some(\"Travel\")",
                "None 5555555555554444 Some(12) Some(2031) None",
            ]
        );
        assert_eq!((outcome.undecryptable, outcome.locked_cards), (1, 0));

        let locked = load(&chrome(), None, &AtomicBool::new(false)).unwrap();
        assert_eq!(locked.addresses.len(), 3);
        assert!(locked.cards.is_empty());
        assert_eq!(locked.locked_cards, 3);

        assert!(load(&chrome(), Some(&key), &AtomicBool::new(true)).is_err());
    }
    #[test]
    fn a_web_data_full_of_addresses_brings_at_most_the_cap() {
        let dir = tempfile::tempdir().unwrap();
        let count = MAX_ADDRESSES + 5_000;
        let sql = format!(
            "CREATE TABLE autofill_profiles(guid TEXT, city TEXT);\
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {count}) \
             INSERT INTO autofill_profiles SELECT 'g' || i, 'City ' || i FROM n;"
        );
        super::super::sqlite::write_database(&dir.path().join("Web Data"), &sql);
        let outcome = load(dir.path(), None, &AtomicBool::new(false)).unwrap();
        assert_eq!(outcome.addresses.len(), MAX_ADDRESSES);
        assert_eq!(outcome.addresses[0].city.as_deref(), Some("City 1"));
    }

    #[test]
    fn a_card_number_stored_without_the_cipher_prefix_is_not_imported() {
        let dir = tempfile::tempdir().unwrap();
        let plain: String = b"4111111111111111"
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let mut unsupported = b"v11".to_vec();
        unsupported.extend([7u8; 32]);
        let other: String = unsupported.iter().map(|b| format!("{b:02x}")).collect();
        let sql = format!(
            "CREATE TABLE credit_cards(card_number_encrypted BLOB, name_on_card TEXT, expiration_month INTEGER, expiration_year INTEGER, nickname TEXT);\
             INSERT INTO credit_cards VALUES (X'{plain}', 'Alex', 4, 2030, NULL);\
             INSERT INTO credit_cards VALUES (X'{other}', 'Alex', 4, 2030, NULL);"
        );
        super::super::sqlite::write_database(&dir.path().join("Web Data"), &sql);
        let outcome = load(dir.path(), Some(&fixture_key()), &AtomicBool::new(false)).unwrap();
        assert!(outcome.cards.is_empty());
        assert_eq!(outcome.undecryptable, 2);
    }
}
