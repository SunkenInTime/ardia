use std::collections::HashMap;
use std::sync::Arc;

use content_rules::phone::{self, Built, ListProblem, ListText, PhoneList};
use content_rules::refused::Search;
use parking_lot::Mutex;

use crate::core::{Core, checked_dir};
use crate::error::CoreResult;

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum FilterListSource {
    Bundled,
    Filters { text: String },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FilterListInput {
    pub id: String,
    pub source: FilterListSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FilterListProblem {
    BadId,
    Duplicate,
    TooMany,
    Missing,
    TooLarge,
    NoRules,
}

impl From<ListProblem> for FilterListProblem {
    fn from(problem: ListProblem) -> Self {
        match problem {
            ListProblem::BadId => Self::BadId,
            ListProblem::Duplicate => Self::Duplicate,
            ListProblem::TooMany => Self::TooMany,
            ListProblem::Missing => Self::Missing,
            ListProblem::TooLarge => Self::TooLarge,
            ListProblem::NoRules => Self::NoRules,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SkippedFilterList {
    pub id: String,
    pub problem: FilterListProblem,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ContentRuleChunk {
    pub list_id: String,
    pub identifier: String,
    pub version: String,
    pub rule_count: u64,
    pub own_rule_count: u64,
}

#[derive(uniffi::Object)]
pub struct ContentRules {
    chunks: Vec<ContentRuleChunk>,
    json: HashMap<String, String>,
    skipped: Vec<SkippedFilterList>,
    left_out: HashMap<String, u64>,
    exceptions: HashMap<String, u64>,
}

#[derive(uniffi::Object)]
pub struct RuleSearch {
    search: Mutex<Search>,
}

#[uniffi::export]
impl RuleSearch {
    #[must_use]
    pub fn step(&self, compiled: Option<bool>) -> Option<String> {
        self.search.lock().step(compiled)
    }

    #[must_use]
    pub fn refused(&self) -> Vec<String> {
        self.search.lock().refused()
    }

    #[must_use]
    pub fn untested(&self) -> Vec<String> {
        self.search.lock().untested()
    }
}

#[uniffi::export]
impl ContentRules {
    #[must_use]
    pub fn chunks(&self) -> Vec<ContentRuleChunk> {
        self.chunks.clone()
    }

    #[must_use]
    pub fn json(&self, identifier: String) -> Option<String> {
        self.json.get(&identifier).cloned()
    }

    #[must_use]
    pub fn skipped(&self) -> Vec<SkippedFilterList> {
        self.skipped.clone()
    }

    #[must_use]
    pub fn left_out(&self) -> HashMap<String, u64> {
        self.left_out.clone()
    }

    #[must_use]
    pub fn exceptions(&self) -> HashMap<String, u64> {
        self.exceptions.clone()
    }

    #[must_use]
    pub fn search(&self, identifier: String) -> Option<Arc<RuleSearch>> {
        let json = self.json.get(&identifier)?;
        let search = Mutex::new(Search::new(json));
        Some(Arc::new(RuleSearch { search }))
    }
}

#[uniffi::export]
#[must_use]
pub fn content_rules_prefix() -> String {
    phone::PHONE_PREFIX.to_owned()
}

#[uniffi::export]
impl Core {
    pub async fn content_rules(
        &self,
        bundled_dir: Option<String>,
        lists: Vec<FilterListInput>,
        refused: Vec<String>,
        untested: HashMap<String, Vec<String>>,
    ) -> CoreResult<Arc<ContentRules>> {
        let bundled = bundled_dir
            .as_deref()
            .map(|dir| checked_dir(dir, "content rules dir"))
            .transpose()?;
        self.run(move || {
            let lists: Vec<PhoneList> = lists
                .into_iter()
                .map(|list| PhoneList {
                    id: list.id,
                    text: match list.source {
                        FilterListSource::Bundled => ListText::Bundled,
                        FilterListSource::Filters { text } => ListText::Filters(text),
                    },
                })
                .collect();
            let built = phone::build_without(bundled.as_deref(), &lists, &refused, &untested);
            Ok(Arc::new(collect(built)))
        })
        .await
    }
}

fn collect(built: Built) -> ContentRules {
    let Built {
        chunks,
        skipped,
        left_out,
        exceptions,
    } = built;
    let mut json = HashMap::with_capacity(chunks.len());
    let chunks = chunks
        .into_iter()
        .map(|chunk| {
            json.insert(chunk.identifier.clone(), chunk.json);
            ContentRuleChunk {
                list_id: chunk.list_id,
                identifier: chunk.identifier,
                version: chunk.version,
                rule_count: chunk.rule_count,
                own_rule_count: chunk.own_rule_count,
            }
        })
        .collect();
    ContentRules {
        chunks,
        json,
        left_out,
        exceptions,
        skipped: skipped
            .into_iter()
            .map(|(id, problem)| SkippedFilterList {
                id,
                problem: problem.into(),
            })
            .collect(),
    }
}
