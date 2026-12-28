use super::{NOT_DRAWN, STAYS, TABLE, load, path_for};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn each_icon_has_one_place_in_order() {
    let names: Vec<_> = TABLE.iter().map(|filled| filled.icon).collect();
    let sorted: BTreeSet<_> = names.iter().copied().collect();
    assert_eq!(names, sorted.iter().copied().collect::<Vec<_>>());
    let others = STAYS.iter().map(|(icon, _)| icon).chain(NOT_DRAWN);
    for icon in others {
        assert!(!sorted.contains(icon), "{icon} is in the table too");
        assert_eq!(path_for(&format!("icons/{icon}.svg")), None);
    }
    assert!(STAYS.iter().all(|(_, why)| !why.is_empty()));
}

#[test]
fn a_path_is_found_and_only_a_path_of_an_icon() {
    assert_eq!(path_for("icons/bell.svg"), Some("icons/filled/bell.svg"));
    for other in [
        "",
        "bell",
        "icons/bell",
        "icons/filled/bell.svg",
        "icons/no-such.svg",
    ] {
        assert_eq!(path_for(other), None, "{other}");
    }
    assert!(load("icons/bell.svg").is_none(), "today's icon is not ours");
}

/// Two icons share a symbol only where they are one thing drawn twice.
#[test]
fn icons_are_told_apart() {
    let mut by_file: BTreeMap<&[u8], Vec<&str>> = BTreeMap::new();
    for filled in TABLE {
        by_file.entry(filled.file).or_default().push(filled.icon);
    }
    let shared: BTreeSet<_> = by_file
        .into_values()
        .filter(|icons| icons.len() > 1)
        .collect();
    let same = [
        vec!["a-large-small", "case-sensitive"],
        vec!["close", "x"],
        vec!["delete", "trash"],
        vec!["quote", "text-quote"],
        vec!["star", "star-fill"],
    ];
    assert_eq!(shared, same.into_iter().collect());
}
