use content_rules::rule_key::{Next, next};

#[test]
fn only_installed_disabled_or_terminally_failed_selections_release_pages() {
    let keys = ["", "a", "b"];
    let attempts = [None, Some("a"), Some("b")];
    for wanted in keys {
        for installed in keys {
            for loading in attempts {
                for failed in attempts {
                    let names = [wanted.to_owned(), wanted.to_owned()];
                    let next = next(&names, installed, &[], loading.is_some(), failed);
                    let settled = wanted.is_empty()
                        || installed == wanted
                        || (loading.is_none() && failed == Some(wanted));
                    assert_eq!(matches!(next, Next::Ready | Next::Clear), settled);
                    if !settled {
                        match next {
                            Next::Wait => assert!(loading.is_some()),
                            Next::Load => {
                                assert!(loading.is_none());
                                assert_ne!(failed, Some(wanted));
                            }
                            _ => unreachable!(),
                        }
                    }
                }
            }
        }
    }
}
