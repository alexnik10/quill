//! B10: pure helpers for the profile and contact panels — birthday form
//! validation and the copyable profile link.
#![deny(clippy::indexing_slicing)]

use crate::lang::{keys, tr, tr_with};

/// Why a profile photo is reported (`reportChatPhoto`). tdesktop's report
/// box offers the same `ReportReason` constructors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PhotoReportReason {
    Spam,
    Violence,
    Pornography,
    ChildAbuse,
    IllegalDrugs,
    PersonalDetails,
    Fake,
    Other,
}

impl PhotoReportReason {
    pub const ALL: [PhotoReportReason; 8] = [
        PhotoReportReason::Spam,
        PhotoReportReason::Violence,
        PhotoReportReason::Pornography,
        PhotoReportReason::ChildAbuse,
        PhotoReportReason::IllegalDrugs,
        PhotoReportReason::PersonalDetails,
        PhotoReportReason::Fake,
        PhotoReportReason::Other,
    ];

    /// The `ReportReason` constructor.
    pub fn td_type(self) -> &'static str {
        match self {
            PhotoReportReason::Spam => "reportReasonSpam",
            PhotoReportReason::Violence => "reportReasonViolence",
            PhotoReportReason::Pornography => "reportReasonPornography",
            PhotoReportReason::ChildAbuse => "reportReasonChildAbuse",
            PhotoReportReason::IllegalDrugs => "reportReasonIllegalDrugs",
            PhotoReportReason::PersonalDetails => "reportReasonPersonalDetails",
            PhotoReportReason::Fake => "reportReasonFake",
            PhotoReportReason::Other => "reportReasonCustom",
        }
    }

    pub fn label(self) -> &'static str {
        tr(match self {
            PhotoReportReason::Spam => keys::REPORT_REASON_SPAM,
            PhotoReportReason::Violence => keys::REPORT_REASON_VIOLENCE,
            PhotoReportReason::Pornography => keys::REPORT_REASON_PORNOGRAPHY,
            PhotoReportReason::ChildAbuse => keys::REPORT_REASON_CHILD_ABUSE,
            PhotoReportReason::IllegalDrugs => keys::REPORT_REASON_ILLEGAL_DRUGS,
            PhotoReportReason::PersonalDetails => keys::REPORT_REASON_PERSONAL_DETAILS,
            PhotoReportReason::Fake => keys::REPORT_REASON_FAKE,
            PhotoReportReason::Other => keys::REPORT_REASON_OTHER,
        })
    }
}

/// What to do with a photo picked for a contact (tdesktop's userpic menu:
/// "Set Profile Photo", "Suggest Profile Photo", "Reset to Original").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersonalPhotoMode {
    /// `setUserPersonalProfilePhoto`: only you see it.
    Set,
    /// `suggestUserProfilePhoto`: the contact may adopt it.
    Suggest,
    /// `setUserPersonalProfilePhoto` with no photo.
    Reset,
}

impl PersonalPhotoMode {
    pub fn title(self) -> &'static str {
        tr(match self {
            PersonalPhotoMode::Set => keys::PROFILE_SET_PHOTO_FOR,
            PersonalPhotoMode::Suggest => keys::PROFILE_SUGGEST_PHOTO,
            PersonalPhotoMode::Reset => keys::PROFILE_PHOTO_RESET,
        })
    }

    /// Confirmation text (`lng_profile_set_personal_sure`,
    /// `lng_profile_suggest_sure`, `lng_profile_photo_reset_sure`).
    pub fn confirm_text(self, name: &str) -> String {
        let key = match self {
            PersonalPhotoMode::Set => keys::PROFILE_SET_PERSONAL_SURE,
            PersonalPhotoMode::Suggest => keys::PROFILE_SUGGEST_SURE,
            PersonalPhotoMode::Reset => keys::PROFILE_PHOTO_RESET_SURE,
        };
        tr_with(key, &[("user", name)])
    }

    pub fn button(self) -> &'static str {
        tr(match self {
            PersonalPhotoMode::Set => keys::Q_PEOPLE_SET_PHOTO_BUTTON,
            PersonalPhotoMode::Suggest => keys::PROFILE_SUGGEST_BUTTON,
            PersonalPhotoMode::Reset => keys::PROFILE_PHOTO_RESET_BUTTON,
        })
    }

    /// Whether a picked file is part of the flow.
    pub fn needs_file(self) -> bool {
        self != PersonalPhotoMode::Reset
    }

    pub fn done_note(self) -> &'static str {
        tr(match self {
            PersonalPhotoMode::Set => keys::PROFILE_CHANGED_PHOTO_TITLE,
            PersonalPhotoMode::Suggest => keys::Q_PEOPLE_PHOTO_SUGGESTED,
            PersonalPhotoMode::Reset => keys::Q_PEOPLE_PHOTO_RESET_DONE,
        })
    }
}

/// A file TDLib can take as a profile photo (`inputChatPhotoStatic`).
pub fn is_profile_photo_file(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            ["jpg", "jpeg", "png", "webp"]
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
}

/// The unofficial-client notice on a profile (`lng_profile_unofficial_warning`).
pub fn unofficial_warning_text(first_name: &str) -> String {
    tr_with(
        keys::PROFILE_UNOFFICIAL_WARNING,
        &[("icon", ""), ("name", first_name)],
    )
    .trim()
    .to_string()
}

/// First year Telegram accepts in a birthday (tdesktop `Ui::BirthdayYears`
/// starts the picker at 1900).
pub const FIRST_BIRTHDAY_YEAR: i32 = 1900;

/// A validated birthday: `(day, month, optional year)`.
pub type BirthdayParts = (u8, u8, Option<i32>);

/// Parse the birthday form's three fields. The year may stay empty (the
/// birthday is then shown without an age); day and month are required.
/// The day must exist in the month (29 February is accepted without a
/// year, or in a leap year). `current_year` bounds the year from above.
pub fn parse_birthday(
    day: &str,
    month: &str,
    year: &str,
    current_year: i32,
) -> Result<BirthdayParts, &'static str> {
    let day: u8 = day
        .trim()
        .parse()
        .map_err(|_| "Enter the day as a number.")?;
    let month: u8 = month
        .trim()
        .parse()
        .map_err(|_| "Enter the month as a number from 1 to 12.")?;
    if !(1..=12).contains(&month) {
        return Err("The month must be from 1 to 12.");
    }
    let year = match year.trim() {
        "" => None,
        text => {
            let year: i32 = text.parse().map_err(|_| "Enter the year as a number.")?;
            if !(FIRST_BIRTHDAY_YEAR..=current_year).contains(&year) {
                return Err("That year is out of range.");
            }
            Some(year)
        }
    };
    let longest = match month {
        2 => match year {
            Some(year) if !is_leap_year(year) => 28,
            _ => 29,
        },
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if day == 0 || day > longest {
        return Err("That day does not exist in the month.");
    }
    Ok((day, month, year))
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Whether the user can be suggested a birthday (`suggestUserBirthdate`):
/// another non-bot, non-deleted, non-support user with `userFullInfo` loaded,
/// no public birthday set, and no paid-message fee required from the viewer.
pub fn can_suggest_birthday(session: &crate::state::Session, user_id: i64) -> bool {
    if user_id <= 0 || session.my_user_id == Some(user_id) {
        return false;
    }
    let Some(user) = session.user(user_id) else {
        return false;
    };
    if user.is_bot || user.is_deleted || user.is_support {
        return false;
    }
    if matches!(
        session
            .payments
            .paid_messages
            .gate_answer(user_id, session.my_is_premium()),
        Some(crate::paid_messages::CanSend::HasPaidMessages { stars }) if stars > 0
    ) {
        return false;
    }
    session
        .user_full_info(user_id)
        .is_some_and(|info| info.extras.birthdate.is_none())
}

/// The `t.me` link copied from the profile's link row.
pub fn profile_link(username: &str) -> String {
    format!("https://t.me/{}", username.trim_start_matches('@'))
}

#[cfg(test)]
mod tests {
    use super::{
        PersonalPhotoMode, PhotoReportReason, is_profile_photo_file, unofficial_warning_text,
    };
    use std::path::Path;

    #[test]
    fn personal_photo_modes_say_what_will_happen() {
        assert!(
            PersonalPhotoMode::Set
                .confirm_text("Ada")
                .contains("Only you")
        );
        assert!(
            PersonalPhotoMode::Suggest
                .confirm_text("Ada")
                .contains("suggest Ada")
        );
        assert!(
            PersonalPhotoMode::Reset
                .confirm_text("Ada")
                .contains("Ada's photo")
        );
        assert!(PersonalPhotoMode::Set.needs_file());
        assert!(PersonalPhotoMode::Suggest.needs_file());
        assert!(!PersonalPhotoMode::Reset.needs_file());
    }

    #[test]
    fn only_still_images_are_profile_photos() {
        assert!(is_profile_photo_file(Path::new("/a/b.JPG")));
        assert!(is_profile_photo_file(Path::new("c.webp")));
        assert!(!is_profile_photo_file(Path::new("c.gif")));
        assert!(!is_profile_photo_file(Path::new("noext")));
    }

    #[test]
    fn unofficial_warning_names_the_user() {
        let text = unofficial_warning_text("Ada");
        assert!(text.starts_with("Ada uses an unofficial Telegram client"));
    }

    #[test]
    fn report_reasons_map_to_distinct_constructors() {
        let mut seen = std::collections::HashSet::new();
        for reason in PhotoReportReason::ALL {
            assert!(reason.td_type().starts_with("reportReason"));
            assert!(seen.insert(reason.td_type()));
            assert!(!reason.label().is_empty());
        }
    }

    use super::*;

    #[test]
    fn birthday_accepts_a_missing_year() {
        assert_eq!(parse_birthday("9", "10", "", 2026), Ok((9, 10, None)));
        assert_eq!(
            parse_birthday(" 9 ", "10", "1990", 2026),
            Ok((9, 10, Some(1990)))
        );
    }

    #[test]
    fn birthday_rejects_impossible_dates() {
        assert!(parse_birthday("31", "4", "", 2026).is_err());
        assert!(parse_birthday("0", "4", "", 2026).is_err());
        assert!(parse_birthday("1", "13", "", 2026).is_err());
        assert!(parse_birthday("x", "1", "", 2026).is_err());
        assert!(parse_birthday("1", "1", "1899", 2026).is_err());
        assert!(parse_birthday("1", "1", "2027", 2026).is_err());
    }

    #[test]
    fn leap_day_needs_a_leap_year_when_the_year_is_given() {
        assert!(parse_birthday("29", "2", "", 2026).is_ok());
        assert!(parse_birthday("29", "2", "2000", 2026).is_ok());
        assert!(parse_birthday("29", "2", "1900", 2026).is_err());
        assert!(parse_birthday("29", "2", "2023", 2026).is_err());
    }

    #[test]
    fn profile_link_strips_the_at_sign() {
        assert_eq!(profile_link("@ada"), "https://t.me/ada");
        assert_eq!(profile_link("ada"), "https://t.me/ada");
    }

    #[test]
    fn can_suggest_birthday_requires_eligible_regular_user_without_birthday() {
        use crate::diagnostics::{DiagnosticSink, MemorySink};
        use crate::ids::AccountKey;
        use crate::state::Session;
        use crate::telegram::client::copy_and_parse;
        use std::sync::Arc;
        use std::sync::atomic::AtomicU64;

        let sink: Arc<dyn DiagnosticSink> = Arc::new(MemorySink::new());
        let seq = AtomicU64::new(0);
        let mut session = Session::new(AccountKey::primary(), sink.clone());
        let apply = |s: &mut Session, json: &str| {
            s.apply(copy_and_parse(json, &seq, &sink).unwrap());
        };
        apply(
            &mut session,
            r#"{"@type":"updateAuthorizationState","authorization_state":{"@type":"authorizationStateReady"}}"#,
        );
        session.my_user_id = Some(1);
        apply(
            &mut session,
            r#"{"@type":"updateUser","user":{"id":1,"first_name":"Me","type":{"@type":"userTypeRegular"}}}"#,
        );
        apply(
            &mut session,
            r#"{"@type":"updateUser","user":{"id":10,"first_name":"Ada","type":{"@type":"userTypeRegular"}}}"#,
        );
        apply(
            &mut session,
            r#"{"@type":"updateUserFullInfo","user_id":10,"user_full_info":{"bio":null,"birthdate":null,"personal_chat_id":0,"group_in_common_count":0,"incoming_paid_message_star_count":0,"outgoing_paid_message_star_count":0}}"#,
        );
        assert!(can_suggest_birthday(&session, 10));
        assert!(!can_suggest_birthday(&session, 1));
        assert!(!can_suggest_birthday(&session, 0));
        assert!(!can_suggest_birthday(&session, 999));

        // Bot, deleted, support, existing birthday, and paid-message users are excluded.
        apply(
            &mut session,
            r#"{"@type":"updateUser","user":{"id":11,"first_name":"Helper","type":{"@type":"userTypeBot"}}}"#,
        );
        apply(
            &mut session,
            r#"{"@type":"updateUserFullInfo","user_id":11,"user_full_info":{"bio":null,"birthdate":null}}"#,
        );
        assert!(!can_suggest_birthday(&session, 11));

        apply(
            &mut session,
            r#"{"@type":"updateUser","user":{"id":12,"first_name":"Ghost","type":{"@type":"userTypeDeleted"}}}"#,
        );
        apply(
            &mut session,
            r#"{"@type":"updateUserFullInfo","user_id":12,"user_full_info":{"bio":null,"birthdate":null}}"#,
        );
        assert!(!can_suggest_birthday(&session, 12));

        apply(
            &mut session,
            r#"{"@type":"updateUser","user":{"id":13,"first_name":"Support","is_support":true,"type":{"@type":"userTypeRegular"}}}"#,
        );
        apply(
            &mut session,
            r#"{"@type":"updateUserFullInfo","user_id":13,"user_full_info":{"bio":null,"birthdate":null}}"#,
        );
        assert!(!can_suggest_birthday(&session, 13));

        apply(
            &mut session,
            r#"{"@type":"updateUserFullInfo","user_id":10,"user_full_info":{"bio":null,"birthdate":{"@type":"birthdate","day":9,"month":10,"year":1990}}}"#,
        );
        assert!(!can_suggest_birthday(&session, 10));
    }
}
