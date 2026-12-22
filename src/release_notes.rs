//! Quill's releases with their notes, newest first, for the What's New
//! window. Drafts and tags that are not versions (asset-only releases such
//! as the emoji packs) never show.
#![deny(clippy::indexing_slicing)]

use crate::local_time::CivilTime;
#[cfg(feature = "ui")]
use crate::updater::fetch_release_json;
use crate::updater::{
    Fetch, GithubRelease, MAX_RESPONSE_BYTES, RELEASES_API_URL, RELEASES_URL, release_version,
};
use semver::Version;

/// Releases asked for in one request. A release is about 65 KB, nearly all
/// asset entries, so a page is about half of `MAX_RESPONSE_BYTES`, however
/// many releases there are.
const PER_PAGE: usize = 8;
/// Requests for one load, at most: the window shows the newest 30 releases
/// or so, and GitHub allows 60 requests an hour without an account.
const PAGES: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseNote {
    pub version: String,
    /// Markdown, as written on the release.
    pub notes: String,
    pub url: String,
    pub prerelease: bool,
    /// When it was published, Unix seconds.
    pub published: Option<i64>,
}

/// How a release relates to the running Quill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Installed,
    Newer,
    Older,
}

impl ReleaseNote {
    pub fn standing(&self, current: &str) -> Standing {
        let (Ok(this), Ok(current)) = (Version::parse(&self.version), Version::parse(current))
        else {
            return Standing::Older;
        };
        match this.cmp_precedence(&current) {
            std::cmp::Ordering::Equal => Standing::Installed,
            std::cmp::Ordering::Greater => Standing::Newer,
            std::cmp::Ordering::Less => Standing::Older,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotesError {
    Unreachable,
    Unavailable,
    Invalid,
}

/// What a load got: every page, or the pages before one that failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fetched {
    All(Vec<ReleaseNote>),
    Partial(Vec<ReleaseNote>),
}

impl Fetched {
    /// The notes to show when `shown` were on screen: a partial load keeps
    /// the older ones it did not get back to.
    pub fn over(self, shown: &[ReleaseNote]) -> Vec<ReleaseNote> {
        match self {
            Self::All(notes) => notes,
            Self::Partial(mut notes) => {
                let version = |note: &ReleaseNote| Version::parse(&note.version).ok();
                if let Some(oldest) = notes.last().and_then(version) {
                    notes.extend(
                        shown
                            .iter()
                            .filter(|note| {
                                version(note).is_some_and(|v| v.cmp_precedence(&oldest).is_lt())
                            })
                            .cloned(),
                    );
                }
                notes
            }
        }
    }
}

/// What a request for a page of the list got: status and body.
pub type Answer = Result<(u16, Vec<u8>), Fetch>;

#[cfg(feature = "ui")]
/// One page of the releases list (`RELEASES_API_URL`, or the update
/// fixture's `releases.json`). Blocking and bounded; run it off the UI thread.
pub fn request(url: &str) -> Answer {
    fetch_release_json(url)
}

/// One load of the list, a page at a time: ask for `url`, hand the answer
/// to `take`, and go on while it says there is more.
#[derive(Debug, Default)]
pub struct Pages {
    /// Full pages taken so far.
    taken: usize,
    notes: Vec<ReleaseNote>,
}

/// Where a load stands after an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// The notes so far; another page is to be asked for.
    More(Vec<ReleaseNote>),
    Done(Result<Fetched, NotesError>),
}

impl Pages {
    /// The page to ask for next.
    pub fn url(&self) -> String {
        format!(
            "{RELEASES_API_URL}?per_page={PER_PAGE}&page={}",
            self.taken.saturating_add(1)
        )
    }

    /// Takes the answer for `url`.
    pub fn take(&mut self, answer: Answer) -> Step {
        let releases = answer
            .map_err(|error| match error {
                Fetch::Unreachable => NotesError::Unreachable,
                Fetch::Unreadable => NotesError::Invalid,
            })
            .and_then(|(status, body)| parse_page(status, &body));
        let releases = match releases {
            Ok(releases) => releases,
            Err(error) if self.notes.is_empty() => return Step::Done(Err(error)),
            Err(_) => return Step::Done(Ok(Fetched::Partial(std::mem::take(&mut self.notes)))),
        };
        let last = releases.len() < PER_PAGE;
        self.taken = self.taken.saturating_add(1);
        self.notes.extend(notes_of(releases));
        newest_first(&mut self.notes);
        if last || self.taken >= PAGES {
            Step::Done(Ok(Fetched::All(std::mem::take(&mut self.notes))))
        } else {
            Step::More(self.notes.clone())
        }
    }
}

/// Newest version first, each once: a release published between two
/// requests shifts the pages by one.
fn newest_first(notes: &mut Vec<ReleaseNote>) {
    let version = |note: &ReleaseNote| Version::parse(&note.version).ok();
    notes.sort_by(|a, b| match (version(a), version(b)) {
        (Some(a), Some(b)) => b.cmp_precedence(&a),
        (a, b) => b.cmp(&a),
    });
    notes.dedup_by(|a, b| a.version == b.version);
}

/// One answer of the list, refused when it is over `MAX_RESPONSE_BYTES`.
fn parse_page(status: u16, body: &[u8]) -> Result<Vec<GithubRelease>, NotesError> {
    if status != 200 {
        return Err(NotesError::Unavailable);
    }
    if body.len() as u64 > MAX_RESPONSE_BYTES {
        return Err(NotesError::Invalid);
    }
    serde_json::from_slice(body).map_err(|_| NotesError::Invalid)
}

/// The releases that are Quill versions, newest first.
fn notes_of(releases: Vec<GithubRelease>) -> Vec<ReleaseNote> {
    let mut notes: Vec<ReleaseNote> = releases
        .into_iter()
        .filter(|release| !release.draft)
        .filter(|release| {
            release
                .html_url
                .starts_with(&format!("{RELEASES_URL}/tag/"))
        })
        .filter_map(|release| {
            let version = release_version(&release.tag_name)?;
            Some(ReleaseNote {
                version: version.to_string(),
                notes: release.body.unwrap_or_default().trim().to_string(),
                url: release.html_url,
                prerelease: release.prerelease,
                published: release.published_at.as_deref().and_then(parse_timestamp),
            })
        })
        .collect();
    newest_first(&mut notes);
    notes
}

/// GitHub's `2026-10-21T00:42:52Z` as Unix seconds.
fn parse_timestamp(text: &str) -> Option<i64> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let mut date = date.split('-').map(str::parse::<i64>);
    let mut time = time.split(':').map(str::parse::<i64>);
    let (year, month, day) = (date.next()?.ok()?, date.next()?.ok()?, date.next()?.ok()?);
    let (hour, minute, second) = (time.next()?.ok()?, time.next()?.ok()?, time.next()?.ok()?);
    let civil = CivilTime {
        year,
        month: u8::try_from(month).ok().filter(|m| (1..=12).contains(m))?,
        day: u8::try_from(day).ok().filter(|d| (1..=31).contains(d))?,
        hour: 0,
        minute: 0,
        weekday: 0,
    };
    Some(civil.day_number() * 86_400 + hour * 3_600 + minute * 60 + second)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release(tag: &str, draft: bool, prerelease: bool) -> serde_json::Value {
        json!({
            "tag_name": tag,
            "html_url": format!("{RELEASES_URL}/tag/{tag}"),
            "body": format!("## {tag}\n- a change\n"),
            "draft": draft,
            "prerelease": prerelease,
            "published_at": "2026-10-21T00:42:52Z",
        })
    }

    /// A whole load, answered by `get`.
    fn collect(mut get: impl FnMut(&str) -> Answer) -> Result<Fetched, NotesError> {
        let mut pages = Pages::default();
        loop {
            if let Step::Done(result) = pages.take(get(&pages.url())) {
                return result;
            }
        }
    }

    fn parse(status: u16, body: &[u8]) -> Result<Vec<ReleaseNote>, NotesError> {
        parse_page(status, body).map(notes_of)
    }

    #[test]
    fn releases_are_listed_newest_first_without_drafts_or_asset_tags() {
        let body = serde_json::to_vec(&json!([
            release("v2026.1017.2948", false, false),
            release("emoji-sets-v1", false, false),
            release("v2026.1021.3203", false, false),
            release("v2026.1022.3300", true, false),
            release("v2026.1018.3075", false, true),
        ]))
        .unwrap();
        let notes = parse(200, &body).unwrap();
        let versions: Vec<&str> = notes.iter().map(|n| n.version.as_str()).collect();
        assert_eq!(
            versions,
            ["2026.1021.3203", "2026.1018.3075", "2026.1017.2948"]
        );
        assert!(notes.get(1).is_some_and(|n| n.prerelease));
        assert_eq!(
            notes.first().map(|n| n.notes.as_str()),
            Some("## v2026.1021.3203\n- a change")
        );
    }

    #[test]
    fn a_release_off_the_quill_repository_is_dropped() {
        let mut bad = release("v9.0.0", false, false);
        bad["html_url"] = json!("https://example.com/v9.0.0");
        let body = serde_json::to_vec(&json!([bad])).unwrap();
        assert_eq!(parse(200, &body), Ok(Vec::new()));
    }

    #[test]
    fn errors_are_named() {
        assert_eq!(parse(500, b""), Err(NotesError::Unavailable));
        assert_eq!(parse(200, b"{"), Err(NotesError::Invalid));
    }

    #[test]
    fn the_publish_time_is_read_as_utc() {
        assert_eq!(parse_timestamp("1970-01-02T00:00:01Z"), Some(86_401));
        assert_eq!(parse_timestamp("2026-13-01T00:00:00Z"), None);
        assert_eq!(parse_timestamp("garbage"), None);
    }

    #[test]
    fn standing_compares_with_the_running_version() {
        let note = |v: &str| ReleaseNote {
            version: v.into(),
            notes: String::new(),
            url: String::new(),
            prerelease: false,
            published: None,
        };
        assert_eq!(note("1.2.0").standing("1.2.0"), Standing::Installed);
        assert_eq!(note("1.3.0").standing("1.2.0"), Standing::Newer);
        assert_eq!(note("1.1.0").standing("1.2.0"), Standing::Older);
    }

    /// A release the size GitHub answers with today: about 65 KB, nearly all
    /// of it the asset entries.
    fn full_release(number: usize) -> serde_json::Value {
        let tag = format!("v2026.1.{number}");
        let mut value = release(&tag, false, false);
        let assets: Vec<serde_json::Value> = (0..30)
            .map(|asset| {
                json!({
                    "name": format!("asset-{asset}"),
                    "browser_download_url": format!("{RELEASES_URL}/download/{tag}/asset-{asset}"),
                    "size": 1,
                    "digest": null,
                    "uploader": "x".repeat(2_000),
                })
            })
            .collect();
        value["assets"] = json!(assets);
        value
    }

    /// GitHub's list of `total` releases, newest first: `per_page` (30 when
    /// not given) and `page` (1) are read from the URL.
    fn github(total: usize, url: &str) -> (u16, Vec<u8>) {
        let query = |name: &str, default: usize| {
            url.split(['?', '&'])
                .find_map(|part| part.strip_prefix(name)?.strip_prefix('='))
                .and_then(|value| value.parse().ok())
                .unwrap_or(default)
        };
        let (per_page, page) = (query("per_page", 30), query("page", 1));
        let list: Vec<serde_json::Value> = (1..=total)
            .rev()
            .skip((page - 1) * per_page)
            .take(per_page)
            .map(full_release)
            .collect();
        (200, serde_json::to_vec(&list).unwrap())
    }

    fn versions(notes: &[ReleaseNote]) -> Vec<String> {
        notes.iter().map(|note| note.version.clone()).collect()
    }

    fn newest(total: usize, count: usize) -> Vec<String> {
        (1..=total)
            .rev()
            .take(count)
            .map(|number| format!("2026.1.{number}"))
            .collect()
    }

    #[test]
    fn a_long_list_of_full_releases_loads() {
        let mut asked = 0;
        let fetched = collect(|url| {
            asked += 1;
            Ok(github(40, url))
        });
        let Ok(Fetched::All(notes)) = fetched else {
            panic!("the list loads: {fetched:?}");
        };
        assert_eq!(versions(&notes), newest(40, 32));
        assert_eq!(asked, 4);
    }

    #[test]
    fn a_short_list_stops_at_its_last_page() {
        let mut asked = 0;
        let fetched = collect(|url| {
            asked += 1;
            Ok(github(11, url))
        });
        assert!(matches!(fetched, Ok(Fetched::All(n)) if versions(&n) == newest(11, 11)));
        assert_eq!(asked, 2);
    }

    #[test]
    fn a_later_page_that_fails_leaves_what_loaded() {
        let oversized = vec![b' '; MAX_RESPONSE_BYTES as usize + 1];
        for failure in [
            Err(Fetch::Unreachable),
            Ok((403, Vec::new())),
            Ok((200, oversized)),
        ] {
            let mut asked = 0;
            let fetched = collect(|url| {
                asked += 1;
                if asked == 3 {
                    failure.clone()
                } else {
                    Ok(github(40, url))
                }
            });
            assert!(matches!(fetched, Ok(Fetched::Partial(n)) if versions(&n) == newest(40, 16)));
            assert_eq!(asked, 3, "nothing is asked after a failure");
        }
    }

    #[test]
    fn a_first_page_that_fails_says_why() {
        assert_eq!(
            collect(|_| Err(Fetch::Unreachable)),
            Err(NotesError::Unreachable)
        );
        assert_eq!(
            collect(|_| Ok((403, Vec::new()))),
            Err(NotesError::Unavailable)
        );
    }

    #[test]
    fn an_answer_over_the_limit_is_refused() {
        let body = vec![b' '; MAX_RESPONSE_BYTES as usize + 1];
        assert_eq!(
            collect(|_| Ok((200, body.clone()))),
            Err(NotesError::Invalid)
        );
    }

    #[test]
    fn a_partial_load_keeps_the_older_notes_already_shown() {
        let notes = |total, count| {
            let releases = (total - count + 1..=total)
                .map(|number| release(&format!("v2026.1.{number}"), false, false))
                .collect::<Vec<_>>();
            parse(200, &serde_json::to_vec(&releases).unwrap()).unwrap()
        };
        let shown = notes(20, 20);
        let over = Fetched::Partial(notes(21, 8)).over(&shown);
        assert_eq!(versions(&over), newest(21, 21));
        let whole = Fetched::All(notes(21, 8)).over(&shown);
        assert_eq!(versions(&whole), newest(21, 8));
    }
}
