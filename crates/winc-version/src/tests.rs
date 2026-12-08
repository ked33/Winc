use super::{VERSION, label};

#[test]
fn version_is_three_numbers_with_an_optional_suffix() {
    let core = VERSION.split(['-', '+']).next().unwrap();
    let parts: Vec<&str> = core.split('.').collect();
    assert_eq!(parts.len(), 3, "{VERSION}");
    for part in parts {
        assert!(
            !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()),
            "{VERSION}"
        );
    }
}

#[test]
fn build_labels_identify_the_commit_and_run_attempt() {
    assert_eq!(
        label(Some("0123456789abcdef"), Some("42"), Some("2")).as_deref(),
        Some("commit 0123456789ab, Actions #42.2")
    );
    assert_eq!(
        label(Some("abcdef0"), None, None).as_deref(),
        Some("commit abcdef0")
    );
    assert_eq!(label(None, Some("42"), None), None);
    assert_eq!(label(Some("invalid\ncommit"), None, None), None);
    assert_eq!(
        label(Some("abcdef0"), Some("invalid"), Some("2")).as_deref(),
        Some("commit abcdef0")
    );
}
