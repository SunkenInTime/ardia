#[derive(Debug, PartialEq, Eq)]
pub(super) enum Next {
    Ready,
    Clear,
    Load(Vec<String>, String),
    Wait,
}

pub(super) fn select(
    rulesets: Vec<String>,
    wanted: &str,
    installed: &str,
    loading: Option<&str>,
    failed: Option<&str>,
) -> Next {
    if wanted == installed {
        Next::Ready
    } else if wanted.is_empty() {
        Next::Clear
    } else if loading.is_some() {
        Next::Wait
    } else if failed == Some(wanted) {
        Next::Ready
    } else {
        Next::Load(rulesets, wanted.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_installed_disabled_or_terminally_failed_selections_release_pages() {
        let keys = ["", "a", "b"];
        let attempts = [None, Some("a"), Some("b")];
        for wanted in keys {
            for installed in keys {
                for loading in attempts {
                    for failed in attempts {
                        let next = select(Vec::new(), wanted, installed, loading, failed);
                        let settled = wanted.is_empty()
                            || installed == wanted
                            || (loading.is_none() && failed == Some(wanted));
                        assert_eq!(matches!(next, Next::Ready | Next::Clear), settled);
                        if !settled {
                            match next {
                                Next::Wait => assert!(loading.is_some()),
                                Next::Load(_, key) => {
                                    assert!(loading.is_none());
                                    assert_eq!(key, wanted);
                                }
                                _ => unreachable!(),
                            }
                        }
                    }
                }
            }
        }
    }
}
