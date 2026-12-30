use std::collections::BTreeSet;

use sha2::{Digest, Sha256};

use crate::complete_set;
use crate::packer::NetworkRule;
use crate::user_filters::{RejectedUserFilters, UserFilters};

fn left_out(filters: &UserFilters, rejected: Option<&RejectedUserFilters>) -> BTreeSet<String> {
    rejected
        .filter(|r| r.digest == filters.digest)
        .and_then(|r| r.rules.clone())
        .unwrap_or_default()
        .into_iter()
        .collect()
}

pub fn user_rules(
    filters: &UserFilters,
    rejected: Option<&RejectedUserFilters>,
) -> Vec<NetworkRule> {
    let mut rules = filters.network_rules(&left_out(filters, rejected));
    rules.sort_by_key(|rule| (rule.priority, rule.exception));
    rules
}

pub fn user_key(filters: &UserFilters, rejected: Option<&RejectedUserFilters>) -> Option<String> {
    let rules = user_rules(filters, rejected);
    if rules.is_empty() {
        return None;
    }
    let mut hash = Sha256::new();
    for rule in &rules {
        hash.update(rule.priority.to_le_bytes());
        hash.update([u8::from(rule.exception)]);
        hash.update((rule.json.len() as u64).to_le_bytes());
        hash.update(&rule.json);
    }
    Some(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

pub fn text_key<'a>(
    filters: &'a UserFilters,
    rejected: Option<&RejectedUserFilters>,
) -> Option<&'a str> {
    let whole = !filters.network.is_empty() && left_out(filters, rejected).is_empty();
    whole.then_some(filters.digest.as_str())
}

pub fn stored_set(names: &[String; 2], stored: &[String]) -> Option<Vec<String>> {
    names.iter().find_map(|name| complete_set(name, stored))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Ready,
    Clear,
    Load,
    Wait,
}

pub fn next(
    names: &[String; 2],
    key: &str,
    lists: &[String],
    loading: bool,
    failed: Option<&str>,
) -> Next {
    let wanted = names[0].as_str();
    let next_start_finds_them = lists.is_empty() || stored_set(names, lists).is_some();
    if wanted == key && next_start_finds_them {
        Next::Ready
    } else if wanted.is_empty() {
        Next::Clear
    } else if loading {
        Next::Wait
    } else if failed == Some(wanted) {
        Next::Ready
    } else {
        Next::Load
    }
}

#[cfg(test)]
mod tests;
