//! The skill for agents that write style files (`skills/quill-style`): what it
//! shows works, and what it names exists.

use super::*;

fn skill() -> String {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/skills/quill-style/SKILL.md");
    let skill = std::fs::read_to_string(path).expect("the skill");
    // A checkout on Windows may have other line ends.
    skill.replace("\r\n", "\n")
}

#[test]
fn it_is_an_agent_skill_that_points_at_the_guide() {
    let skill = skill();
    assert!(skill.starts_with("---\nname: quill-style\ndescription: "));
    // The guide of the person's version, never the newest one.
    assert!(skill.contains("/quill/blob/v<version>/docs/style-files.md"));
    assert!(!skill.contains("/blob/main/"));
    assert!(skill.contains(&crate::settings_account::version_line("2026.")));
    assert!(skill.contains("is not a value this Quill knows"));
    assert!(!skill.contains("--version"));
    assert!(skill.contains("quill agent check-style"));
    assert!(skill.contains(start::CLASSIC_OPTION));
    let guide = concat!(env!("CARGO_MANIFEST_DIR"), "/docs/style-files.md");
    let guide = std::fs::read_to_string(guide).expect("the guide");
    assert!(guide.contains("](../skills/quill-style/SKILL.md)"));
    assert!(guide.contains("\n## Every value"));
}

#[test]
fn its_examples_load_without_a_note() {
    let skill = skill();
    let blocks = skill.split("```text\n").skip(1);
    let examples: Vec<&str> = blocks.filter_map(|rest| rest.split("```").next()).collect();
    assert_eq!(examples.len(), 3);
    for example in examples {
        let loaded = Style::parse(example.as_bytes()).expect("the example is used");
        assert_eq!(loaded.notes, [], "{example}");
        assert!(loaded.style != *Style::built_in(loaded.style.base()));
    }
}

/// A value has a dot in its name, and no file of Quill's is called like one.
#[test]
fn every_value_it_names_exists() {
    let skill = skill();
    let prose: String = skill.split("```").step_by(2).collect();
    let exists = |name: &str| Shape::TOKENS.iter().any(|token| token.name == name);
    let mut named = 0;
    for span in prose.split('`').skip(1).step_by(2) {
        // `name: value;`, where the value may be a name too.
        for word in span.split([':', ';', ' ']) {
            let name = word.strip_suffix("@compact").unwrap_or(word);
            let plain = name
                .chars()
                .all(|c| c.is_ascii_lowercase() || "._".contains(c));
            if !plain || !name.contains('.') || name.ends_with(".exe") {
                continue;
            }
            let found = match name.strip_suffix('.') {
                Some(_) => Shape::TOKENS
                    .iter()
                    .any(|token| token.name.starts_with(name)),
                None => exists(name),
            };
            assert!(found, "the skill names {name}");
            named += 1;
        }
    }
    assert!(named > 20, "{named} names");
}
