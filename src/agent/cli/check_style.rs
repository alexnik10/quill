//! `quill agent check-style`: what Quill says about a style file, for whoever
//! writes one (`skills/quill-style/SKILL.md`). It reads the one file with the
//! app's own reader and touches nothing else: no window, no account, no
//! settings, no running Quill.

use super::{Exit, Failure, Global, Output};
use crate::style::{Loaded, Refused, Style, read_itself, shown_file_name, shown_words};
use serde_json::json;
use std::path::Path;

pub(super) fn run(global: &Global, args: &[String]) -> Result<Output, Failure> {
    let [file] = args else {
        return Err(Failure::usage(
            "Name one style file: quill agent check-style <file>.",
        ));
    };
    if file.starts_with('-') {
        return Err(Failure::usage(format!(
            "check-style has no option {file}. See quill agent help check-style."
        )));
    }
    let path = Path::new(file);
    // As "Import a style" reads it: the file itself, never what a link points to.
    let loaded = read_itself(path).and_then(|bytes| Style::parse(&bytes));
    answer(global, path, loaded)
}

fn answer(
    global: &Global,
    path: &Path,
    loaded: Result<Loaded, Refused>,
) -> Result<Output, Failure> {
    let name = shown_file_name(path);
    let loaded = loaded.map_err(|refused| {
        Failure::new(Exit::LocalFile, format!("{name} is not used: {refused}"))
    })?;
    // Only a running Quill knows the fonts of the computer; its own it has.
    let font = loaded.style.font();
    let font = Some(font)
        .filter(|font| {
            !font.is_empty() && !font.eq_ignore_ascii_case(crate::font_choice::OPEN_SANS)
        })
        .map(shown_words);
    if global.json {
        let notes: Vec<_> = loaded
            .notes
            .iter()
            .map(|note| json!({"line": note.line, "text": note.sentence_in_english()}))
            .collect();
        return Ok(Output::Json(json!({
            "file": name,
            "usable": true,
            "notes": notes,
            "font_to_check": font,
        })));
    }
    let mut text = match loaded.notes.len() {
        0 => format!("{name} can be used, without notes."),
        1 => format!("{name} can be used, with 1 note:"),
        many => format!("{name} can be used, with {many} notes:"),
    };
    for note in &loaded.notes {
        text.push_str(&format!("\n  {note}"));
    }
    if let Some(font) = font {
        text.push_str(&format!(
            "\nWhether the font \"{font}\" is on the computer shows in Settings."
        ));
    }
    Ok(Output::Text(text))
}

#[cfg(test)]
mod tests {
    use super::{Exit, Global, Output, Refused, run};
    use std::path::PathBuf;

    fn folder() -> PathBuf {
        let dir = crate::scratch::process_dir("quill-check-style");
        std::fs::create_dir_all(&dir).expect("a folder");
        dir
    }

    fn check(name: &str, body: Option<&str>, json: bool) -> Result<Output, super::Failure> {
        check_bytes(name, body.map(str::as_bytes), json)
    }

    fn check_bytes(name: &str, body: Option<&[u8]>, json: bool) -> Result<Output, super::Failure> {
        let path = folder().join(name);
        if let Some(body) = body {
            std::fs::write(&path, body).expect("written");
        }
        let global = Global {
            json,
            ..Global::default()
        };
        run(&global, &[path.display().to_string()])
    }

    fn text(answer: Result<Output, super::Failure>) -> String {
        match answer {
            Ok(Output::Text(text)) => text,
            Ok(Output::Json(json)) => json.to_string(),
            Err(failure) => panic!("{}", failure.message),
        }
    }

    #[test]
    fn a_good_file_is_said_to_be_good() {
        let good = "format: 1;\nbase: floating;\nicon.set: filled;\nfont.family: \"Open Sans\";";
        assert_eq!(
            text(check("good.quill-style", Some(good), false)),
            "good.quill-style can be used, without notes."
        );
        let other = "format: 1; font.family: \"Curly Letters\";";
        let said = text(check("font.quill-style", Some(other), false));
        assert!(
            said.contains("\"Curly Letters\" is on the computer"),
            "{said}"
        );
    }

    /// A font's name is a stranger's words: no mark turns the sentence around.
    #[test]
    fn the_name_of_a_font_is_cleaned() {
        let body = "format: 1; font.family: \"Curly\u{202e}srettel\u{200b}\";";
        for json in [false, true] {
            let said = text(check("marks.quill-style", Some(body), json));
            assert!(said.contains("Curlysrettel"), "{said}");
            assert!(!said.contains(['\u{202e}', '\u{200b}']), "{said}");
        }
    }

    /// The same sentences as in Settings, each with its line.
    #[test]
    fn notes_come_with_their_lines() {
        let body = "format: 1;\nchat_row.height: 900;\nno.such: 3;\n";
        let notes = crate::style::Style::parse(body.as_bytes())
            .expect("used")
            .notes;
        assert_eq!(notes.len(), 2);
        let said = text(check("notes.quill-style", Some(body), false));
        assert!(said.starts_with("notes.quill-style can be used, with 2 notes:"));
        for note in &notes {
            assert!(said.contains(&format!("\n  {note}")), "{said}");
        }
        let Ok(Output::Json(json)) = check("notes.quill-style", Some(body), true) else {
            panic!("json");
        };
        assert_eq!(json["usable"], true);
        assert_eq!(json["notes"][0]["line"], 2);
        assert_eq!(json["notes"][1]["line"], 3);
    }

    #[test]
    fn a_file_too_large_and_one_that_is_no_text_fail() {
        let large = vec![b' '; crate::style::FILE_LIMIT + 1];
        let picture = [b"format: 1;\n".as_slice(), &[0xff, 0xfe, 0x00, 0x89]].concat();
        for (name, body, why) in [
            ("large.quill-style", large, Refused::TooLarge),
            ("picture.quill-style", picture, Refused::NotText),
        ] {
            let failure = check_bytes(name, Some(&body), false).err().expect(name);
            assert_eq!(failure.exit, Exit::LocalFile, "{name}");
            assert_eq!(failure.message, format!("{name} is not used: {why}"));
        }
    }

    /// "Import a style" refuses a link, so the command does too.
    #[cfg(unix)]
    #[test]
    fn a_link_is_refused_as_import_refuses_it() {
        let (real, link) = (
            folder().join("real.quill-style"),
            folder().join("link.quill-style"),
        );
        std::fs::write(&real, "format: 1;").expect("written");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&real, &link).expect("a link");
        let failure = check("link.quill-style", None, false)
            .err()
            .expect("refused");
        assert_eq!(failure.exit, Exit::LocalFile);
        let why = Refused::Link;
        assert_eq!(
            failure.message,
            format!("link.quill-style is not used: {why}")
        );
        let imported = crate::style::store::import(&folder().join("styles"), &link);
        assert!(matches!(
            imported,
            Err(crate::style::store::ImportError::Refused(Refused::Link))
        ));
    }

    #[test]
    fn a_broken_and_a_missing_file_fail() {
        let broken = check("broken.quill-style", Some("format: 1;\nchat_row"), false);
        let failure = broken.err().expect("not used");
        assert_eq!(failure.exit, Exit::LocalFile);
        assert!(failure.message.contains("line 2"), "{}", failure.message);
        let gone = check("gone.quill-style", None, false).err().expect("gone");
        assert_eq!(gone.exit, Exit::LocalFile);
        assert_ne!(gone.exit.code(), 0);
        for wrong in [vec![], vec!["a", "b"], vec!["--fast"]] {
            let wrong: Vec<String> = wrong.into_iter().map(String::from).collect();
            let failure = run(&Global::default(), &wrong).err().expect("usage");
            assert_eq!(failure.exit, Exit::Usage);
        }
    }
}
