use super::store::*;
use super::{NoteKind, Refused, Style};
use crate::layout_style::LayoutStyle;
use std::path::{Path, PathBuf};

/// A folder of this test's own, gone with it.
struct Dir(PathBuf);

impl Dir {
    fn new(test: &str) -> Self {
        let dir = crate::scratch::process_dir(&format!("quill-style-store-{test}"));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn styles(&self) -> PathBuf {
        folder(&self.0)
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, text).unwrap();
        path
    }

    /// What is in the folder of styles, temporary files included.
    fn all(&self) -> Vec<String> {
        let Ok(read) = std::fs::read_dir(self.styles()) else {
            return Vec::new();
        };
        let mut names: Vec<String> = read
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn import(&self, source: &Path) -> Result<StoredStyle, ImportError> {
        import(&self.styles(), source)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn refused(result: Result<StoredStyle, ImportError>) -> Refused {
    match result.map(|style| style.name) {
        Err(ImportError::Refused(why)) => why,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_good_file_is_copied_as_it_is() {
    let dir = Dir::new("good");
    let text = "format: 1;\r\n// kept\nname: \"Flat\";\nbase: floating;\nsearch.height: 30;";
    let style = dir.import(&dir.file("any.txt", text)).unwrap();
    assert_eq!(style.name, "Flat");
    let loaded = style.read.unwrap();
    assert!(loaded.notes.is_empty());
    assert_eq!(loaded.style.base(), LayoutStyle::Floating);
    let path = path(&dir.styles(), "Flat");
    assert_eq!(std::fs::read_to_string(path).unwrap(), text);
    assert_eq!(dir.all(), ["Flat.quill-style"]);
    let again = read(&dir.styles(), "Flat").unwrap();
    assert_eq!(again.style, loaded.style);
}

#[test]
fn a_file_without_a_name_takes_the_file_s() {
    let dir = Dir::new("unnamed");
    let style = dir.import(&dir.file("My look.quill-style", "format: 1;"));
    assert_eq!(style.unwrap().name, "My look");
}

#[test]
fn a_partly_wrong_file_is_taken_with_its_notes() {
    let dir = Dir::new("partly");
    let source = dir.file(
        "a.quill-style",
        "format: 1;\nnot.known: 3;\nsearch.height: 900;",
    );
    let loaded = dir.import(&source).unwrap().read.unwrap();
    let notes: Vec<_> = loaded.notes.iter().map(|note| note.line).collect();
    assert_eq!(notes, [Some(2), Some(3)]);
    assert_eq!(loaded.notes[0].kind, NoteKind::UnknownName);
}

#[test]
fn a_refused_file_leaves_nothing_behind() {
    let dir = Dir::new("refused");
    for (text, why) in [
        ("format: 2;", Refused::NewerFormat),
        ("name: \"x\";", Refused::NoFormat),
        ("a\0b", Refused::NotText),
    ] {
        assert_eq!(refused(dir.import(&dir.file("a.quill-style", text))), why);
    }
    let long = " ".repeat(super::FILE_LIMIT + 1);
    let long = dir.file("long.quill-style", &long);
    assert_eq!(refused(dir.import(&long)), Refused::TooLarge);
    assert_eq!(refused(dir.import(&dir.0)), Refused::NotAFile);
    assert_eq!(refused(dir.import(&dir.0.join("none"))), Refused::Gone);
    assert_eq!(dir.all(), Vec::<String>::new());
}

#[cfg(unix)]
#[test]
fn links_and_pipes_are_not_read() {
    let dir = Dir::new("links");
    let real = dir.file("real.quill-style", "format: 1;");
    let link = dir.0.join("link.quill-style");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    assert_eq!(refused(dir.import(&link)), Refused::Link);
    let pipe = dir.0.join("pipe.quill-style");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    if made.is_ok_and(|status| status.success()) {
        assert_eq!(refused(dir.import(&pipe)), Refused::NotAFile);
    }
    // Nor one that stands in the folder itself.
    std::fs::create_dir_all(dir.styles()).unwrap();
    std::os::unix::fs::symlink(&real, path(&dir.styles(), "Link")).unwrap();
    assert!(matches!(read(&dir.styles(), "Link"), Err(Refused::Link)));
}

#[test]
fn the_same_name_again_is_a_second_style() {
    let dir = Dir::new("twice");
    let source = dir.file("a.quill-style", "format: 1; name: \"Flat\";");
    let names: Vec<String> = (0..3).map(|_| dir.import(&source).unwrap().name).collect();
    assert_eq!(names, ["Flat", "Flat 2", "Flat 3"]);
    // Where a system does not tell letters apart by case, neither do we.
    let shouted = dir.file("b.quill-style", "format: 1; name: \"FLAT\";");
    assert_eq!(dir.import(&shouted).unwrap().name, "FLAT 4");
    let listed: Vec<String> = list(&dir.styles()).into_iter().map(|s| s.name).collect();
    assert_eq!(listed, ["Flat", "Flat 2", "Flat 3", "FLAT 4"]);
}

#[test]
fn a_longest_name_still_has_room_for_a_number() {
    let dir = Dir::new("long");
    let source = dir.file(
        "a.quill-style",
        &format!("format: 1; name: \"{}\";", "я".repeat(400)),
    );
    let first = dir.import(&source).unwrap().name;
    let second = dir.import(&source).unwrap().name;
    assert_eq!(second, format!("{first} 2"));
    assert_eq!(dir.all().len(), 2);
    assert!(first.len() <= 120 && first.chars().count() <= 56);
}

#[test]
fn a_name_from_a_stranger_stays_in_the_folder() {
    let dir = Dir::new("hostile");
    for (written, stored) in [
        ("../../outside", "outside"),
        ("/etc/passwd", "etcpasswd"),
        ("C:\\\\Windows\\\\x", "CWindowsx"),
        ("..", "Style"),
        (". . .", "Style 2"),
        (". . . a", "a"),
        (". .aux", "Style aux"),
        ("name. ", "name"),
        (".hidden", "hidden"),
        ("CON", "Style CON"),
        ("nul.txt", "Style nul.txt"),
        ("Lpt1", "Style Lpt1"),
        ("com¹", "Style com¹"),
        ("COM10", "COM10"),
        ("conference", "conference"),
        ("a:b", "ab"),
        ("\u{202e}elyts\u{2066}", "elyts"),
        ("עברית", "עברית"),
        ("", "Style 3"),
    ] {
        let text = format!("format: 1; name: \"{written}\";");
        let name = dir.import(&dir.file("in.quill-style", &text)).unwrap().name;
        assert_eq!(name, stored, "{written:?}");
        let tidy = tidy_name(written);
        assert_eq!(tidy_name(&tidy), tidy, "{written:?} tidied twice");
        assert!(is_name(&tidy), "{tidy:?}");
        assert!(is_name(&name), "{name:?}");
        assert!(read(&dir.styles(), &name).is_ok(), "{name:?}");
        assert_eq!(path(&dir.styles(), &name).parent(), Some(&*dir.styles()));
    }
    // Also where the name is cut after the word in front of it.
    let long = tidy_name(&format!("con.{}", "x".repeat(90)));
    assert_eq!(tidy_name(&long), long);
    assert!(is_name(&long));
    // A settings file somebody wrote by hand reaches nothing else either.
    let outside = dir.file("secret.quill-style", "format: 1;");
    for name in ["../secret", "..", "", "nul", "a/b", ".x", "x."] {
        assert!(!is_name(name), "{name:?}");
        assert!(matches!(read(&dir.styles(), name), Err(Refused::Gone)));
        remove(&dir.styles(), name).unwrap();
    }
    assert!(outside.exists());
}

#[test]
fn a_started_style_draws_like_its_layout() {
    let dir = Dir::new("begin");
    for base in [LayoutStyle::Classic, LayoutStyle::Floating] {
        let style = begin(&dir.styles(), base, "My style").unwrap();
        let loaded = style.read.unwrap();
        assert_eq!(loaded.style, *Style::built_in(base));
        assert!(loaded.notes.is_empty());
        assert_eq!(loaded.style.name(), Some(style.name.as_str()));
    }
    assert_eq!(
        dir.all(),
        ["My style 2.quill-style", "My style.quill-style"]
    );
}

#[test]
fn a_removed_style_is_gone_and_removing_it_twice_is_fine() {
    let dir = Dir::new("remove");
    let source = dir.file("a.quill-style", "format: 1; name: \"Flat\";");
    dir.import(&source).unwrap();
    remove(&dir.styles(), "Flat").unwrap();
    remove(&dir.styles(), "Flat").unwrap();
    assert_eq!(dir.all(), Vec::<String>::new());
    assert!(source.exists(), "the imported file is left alone");
}

#[test]
fn a_folder_that_takes_nothing_is_said_in_words() {
    let dir = Dir::new("blocked");
    let source = dir.file("a.quill-style", "format: 1; name: \"Flat\";");
    // A file where the folder should be.
    std::fs::write(dir.styles(), "").unwrap();
    assert!(matches!(dir.import(&source), Err(ImportError::NotSaved(_))));
    assert_eq!(std::fs::read(dir.styles()).unwrap(), b"");
    use std::io::ErrorKind;
    for (kind, why) in [
        (ErrorKind::StorageFull, NotWritten::Full),
        (ErrorKind::QuotaExceeded, NotWritten::Full),
        (ErrorKind::PermissionDenied, NotWritten::NotAllowed),
        (ErrorKind::ReadOnlyFilesystem, NotWritten::NotAllowed),
    ] {
        let error = NotWritten::from(std::io::Error::from(kind));
        assert_eq!(error, why);
        assert!(!error.sentence().is_empty());
    }
}

#[test]
fn a_file_put_into_the_folder_by_hand_is_listed_with_its_reason() {
    let dir = Dir::new("by-hand");
    std::fs::create_dir_all(dir.styles()).unwrap();
    std::fs::write(path(&dir.styles(), "Newer"), "format: 9;").unwrap();
    std::fs::write(dir.styles().join("notes.txt"), "format: 1;").unwrap();
    let styles = list(&dir.styles());
    assert_eq!(styles.len(), 1);
    assert_eq!(styles[0].name, "Newer");
    assert_eq!(styles[0].read.as_ref().unwrap_err(), &Refused::NewerFormat);
}
