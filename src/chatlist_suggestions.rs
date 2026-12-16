//! The suggestions block above the chat list (pure, no UI).
//!
//! Telegram Desktop shows one suggestion at a time on top of the chat list
//! (`dialogs/dialogs_top_bar_suggestion.cpp`, `dialogs/suggestions/*`): a
//! contact's birthday, "Add your birthday", "Add your photo", "Is {phone}
//! still your number?", the password check, or a Premium offer, each with
//! a dismiss cross. TDLib reports the account-level ones as suggested
//! actions (`updateSuggestedActions`) and the birthdays as
//! `updateContactCloseBirthdays` (yesterday, today and tomorrow).
#![deny(clippy::indexing_slicing)]

use crate::ids::RequestId;
use crate::lang::{keys, tr, tr_with, trn};
use std::collections::BTreeSet;

pub const ACTION_BIRTHDATE: &str = "suggestedActionSetBirthdate";
pub const ACTION_PHOTO: &str = "suggestedActionSetProfilePhoto";
pub const ACTION_PHONE: &str = "suggestedActionCheckPhoneNumber";
pub const ACTION_PASSWORD: &str = "suggestedActionCheckPassword";
pub const ACTION_PREMIUM: &str = "suggestedActionUpgradePremium";
pub const ACTION_SET_LOGIN_EMAIL: &str = "suggestedActionSetLoginEmailAddress";

/// One entry of `updateContactCloseBirthdays`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloseBirthday {
    pub user_id: i64,
    pub day: u8,
    pub month: u8,
    pub year: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Suggestion {
    /// Contacts whose birthday is today (user ids).
    Birthdays(Vec<i64>),
    SetLoginEmail {
        can_be_hidden: bool,
    },
    SetBirthdate,
    SetProfilePhoto,
    CheckPhone,
    CheckPassword,
    UpgradePremium,
}

/// The "Is +X still your number?" suggestion (`suggestedActionCheckPhoneNumber`)
/// with where its prompt stands. The stage is the action itself: when TDLib
/// removes it the prompt is gone, and when it comes back it asks again.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PhoneSuggestion {
    /// TDLib does not offer it.
    #[default]
    Absent,
    /// Offered, the question shows.
    Offered,
    /// "No" was answered: the note about changing the number shows.
    NotMine,
}

/// The birthday suggestion's card. Hiding it is optimistic: it goes at
/// once and comes back only if the server refuses that very request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BirthdayCard {
    #[default]
    Shown,
    /// `hideContactCloseBirthdays` is out under this request.
    Hiding { request: RequestId },
    /// The server took it; a fresh list from TDLib shows the card again.
    Hidden,
}

/// What the account knows right now.
#[derive(Debug, Clone)]
pub struct SuggestionFacts {
    /// The offered actions, except the phone check (see `phone`).
    pub actions: BTreeSet<String>,
    /// Whether `suggestedActionSetLoginEmailAddress` may be dismissed.
    pub login_email_can_be_hidden: bool,
    pub phone: PhoneSuggestion,
    pub close_birthdays: Vec<CloseBirthday>,
    /// The user dismissed the birthday suggestion (`hideContactCloseBirthdays`).
    pub birthday_card: BirthdayCard,
}

impl Default for SuggestionFacts {
    fn default() -> Self {
        Self {
            actions: BTreeSet::new(),
            login_email_can_be_hidden: true,
            phone: PhoneSuggestion::default(),
            close_birthdays: Vec::new(),
            birthday_card: BirthdayCard::default(),
        }
    }
}

impl SuggestionFacts {
    /// TDLib offers `name`. A phone suggestion that comes back starts at
    /// the question, not at an old answer; one already offered keeps it.
    pub fn add_action(&mut self, name: &str) {
        if name == ACTION_PHONE {
            if self.phone == PhoneSuggestion::Absent {
                self.phone = PhoneSuggestion::Offered;
            }
        } else {
            self.actions.insert(name.to_string());
        }
    }

    /// `name` is gone (answered, hidden, or removed by TDLib).
    pub fn remove_action(&mut self, name: &str) {
        if name == ACTION_PHONE {
            self.phone = PhoneSuggestion::Absent;
        } else {
            self.actions.remove(name);
        }
    }

    /// Whether TDLib offers `name`.
    pub fn has_action(&self, name: &str) -> bool {
        if name == ACTION_PHONE {
            self.phone != PhoneSuggestion::Absent
        } else {
            self.actions.contains(name)
        }
    }

    /// "No" was pressed on the phone question.
    pub fn answer_phone_no(&mut self) {
        if self.phone == PhoneSuggestion::Offered {
            self.phone = PhoneSuggestion::NotMine;
        }
    }

    /// The birthday card was dismissed; `request` hides it on the server.
    pub fn hide_birthdays(&mut self, request: RequestId) {
        self.birthday_card = BirthdayCard::Hiding { request };
    }

    /// The server took `request`.
    pub fn birthdays_hidden_by(&mut self, request: RequestId) {
        if self.birthday_card == (BirthdayCard::Hiding { request }) {
            self.birthday_card = BirthdayCard::Hidden;
        }
    }

    /// `request` failed: the card returns, but only for the request that
    /// hid it.
    pub fn birthdays_hide_failed(&mut self, request: RequestId) -> bool {
        let matched = self.birthday_card == (BirthdayCard::Hiding { request });
        if matched {
            self.birthday_card = BirthdayCard::Shown;
        }
        matched
    }

    /// A fresh list from TDLib shows the card again once the server took
    /// the hide. A hide still on its way (`Hiding`) stays: the list cannot
    /// undo it, and the answer must still find its request.
    pub fn show_birthdays(&mut self) {
        if !matches!(self.birthday_card, BirthdayCard::Hiding { .. }) {
            self.birthday_card = BirthdayCard::Shown;
        }
    }

    /// The card is dismissed (or being dismissed).
    pub fn birthdays_hidden(&self) -> bool {
        self.birthday_card != BirthdayCard::Shown
    }
}

/// Contacts whose birthday falls on `month`/`day`.
pub fn today_birthdays(list: &[CloseBirthday], month: u8, day: u8) -> Vec<i64> {
    list.iter()
        .filter(|b| b.month == month && b.day == day)
        .map(|b| b.user_id)
        .collect()
}

/// The suggestion to show, if any. The account-safety ones come first,
/// then birthdays, the profile nudges and the Premium offer. Birthdays
/// suggest a gift, so they need `premium_can_buy` (tdesktop
/// `Session::premiumCanBuy`).
pub fn pick(
    facts: &SuggestionFacts,
    month: u8,
    day: u8,
    premium_can_buy: bool,
    birthdate_hidden: bool,
) -> Option<Suggestion> {
    let has = |name: &str| facts.has_action(name);
    if has(ACTION_SET_LOGIN_EMAIL) {
        return Some(Suggestion::SetLoginEmail {
            can_be_hidden: facts.login_email_can_be_hidden,
        });
    }
    if has(ACTION_PHONE) {
        return Some(Suggestion::CheckPhone);
    }
    if has(ACTION_PASSWORD) {
        return Some(Suggestion::CheckPassword);
    }
    if premium_can_buy && !facts.birthdays_hidden() {
        let today = today_birthdays(&facts.close_birthdays, month, day);
        if !today.is_empty() {
            return Some(Suggestion::Birthdays(today));
        }
    }
    if !birthdate_hidden && has(ACTION_BIRTHDATE) {
        return Some(Suggestion::SetBirthdate);
    }
    if has(ACTION_PHOTO) {
        return Some(Suggestion::SetProfilePhoto);
    }
    has(ACTION_PREMIUM).then_some(Suggestion::UpgradePremium)
}

/// Title and subtitle (tdesktop `lng_dialogs_suggestions_*` and
/// `lng_settings_suggestion_*`). `names` are the birthday contacts' names,
/// `phone` is the account's number.
pub fn copy(suggestion: &Suggestion, names: &[String], phone: &str) -> (String, String) {
    match suggestion {
        Suggestion::Birthdays(ids) if ids.len() == 1 => (
            tr_with(
                keys::Q_CHATLIST_BIRTHDAY_ONE,
                &[("name", names.first().map_or("a contact", String::as_str))],
            ),
            tr(keys::Q_CHATLIST_SEND_GIFT).into(),
        ),
        Suggestion::Birthdays(ids) => (
            trn(keys::Q_CHATLIST_BIRTHDAY_MANY, ids.len()),
            tr(keys::Q_CHATLIST_SEND_GIFT).into(),
        ),
        Suggestion::SetLoginEmail { .. } => (
            tr(keys::Q_CHATLIST_SUGGESTION_LOGIN_EMAIL_TITLE).into(),
            tr(keys::Q_CHATLIST_SUGGESTION_LOGIN_EMAIL_ABOUT).into(),
        ),
        Suggestion::SetBirthdate => (
            tr(keys::Q_CHATLIST_SUGGESTION_BIRTHDAY_TITLE).into(),
            tr(keys::Q_CHATLIST_SUGGESTION_BIRTHDAY_ABOUT).into(),
        ),
        Suggestion::SetProfilePhoto => (
            tr(keys::Q_CHATLIST_SUGGESTION_PHOTO_TITLE).into(),
            tr(keys::Q_CHATLIST_SUGGESTION_PHOTO_ABOUT).into(),
        ),
        Suggestion::CheckPhone => (
            tr_with(
                keys::Q_CHATLIST_SUGGESTION_PHONE_TITLE,
                &[("phone", phone.trim_start_matches('+'))],
            ),
            tr(keys::Q_CHATLIST_SUGGESTION_PHONE_ABOUT).into(),
        ),
        Suggestion::CheckPassword => (
            tr(keys::Q_CHATLIST_SUGGESTION_PASSWORD_TITLE).into(),
            tr(keys::Q_CHATLIST_SUGGESTION_PASSWORD_ABOUT).into(),
        ),
        Suggestion::UpgradePremium => (
            tr(keys::Q_CHATLIST_SUGGESTION_PREMIUM_TITLE).into(),
            tr(keys::Q_CHATLIST_SUGGESTION_PREMIUM_ABOUT).into(),
        ),
    }
}

/// The `SuggestedAction` constructor that dismisses the suggestion; `None`
/// for birthdays and mandatory login email prompts.
pub fn dismiss_action(suggestion: &Suggestion) -> Option<&'static str> {
    match suggestion {
        Suggestion::Birthdays(_) => None,
        Suggestion::SetLoginEmail {
            can_be_hidden: true,
        } => Some(ACTION_SET_LOGIN_EMAIL),
        Suggestion::SetLoginEmail {
            can_be_hidden: false,
        } => None,
        Suggestion::SetBirthdate => Some(ACTION_BIRTHDATE),
        Suggestion::SetProfilePhoto => Some(ACTION_PHOTO),
        Suggestion::CheckPhone => Some(ACTION_PHONE),
        Suggestion::CheckPassword => Some(ACTION_PASSWORD),
        Suggestion::UpgradePremium => Some(ACTION_PREMIUM),
    }
}

/// Label of a birthday in the contacts list: Yesterday / Today / Tomorrow
/// relative to `month`/`day`, else the date.
pub fn birthday_label(b: &CloseBirthday, month: u8, day: u8) -> String {
    const MONTHS: [crate::lang::Key; 12] = [
        keys::MONTH_DAY1,
        keys::MONTH_DAY2,
        keys::MONTH_DAY3,
        keys::MONTH_DAY4,
        keys::MONTH_DAY5,
        keys::MONTH_DAY6,
        keys::MONTH_DAY7,
        keys::MONTH_DAY8,
        keys::MONTH_DAY9,
        keys::MONTH_DAY10,
        keys::MONTH_DAY11,
        keys::MONTH_DAY12,
    ];
    if b.month == month && b.day == day {
        return tr(keys::Q_CHATLIST_TODAY).into();
    }
    // Month edges: the day after the 28th-31st is the 1st of the next
    // month, so compare by shape instead of arithmetic.
    let tomorrow = day_after(month, day);
    let yesterday = day_before(month, day);
    if (b.month, b.day) == tomorrow {
        tr(keys::Q_CHATLIST_TOMORROW).into()
    } else if (b.month, b.day) == yesterday {
        tr(keys::Q_CHATLIST_YESTERDAY).into()
    } else {
        let name = MONTHS
            .get(usize::from(b.month.clamp(1, 12)) - 1)
            .copied()
            .map(tr)
            .unwrap_or_default();
        let day = b.day.to_string();
        tr_with(keys::MONTH_DAY, &[("month", name), ("day", &day)])
    }
}

const DAYS_IN_MONTH: [u8; 12] = [31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];

/// Days in `month` (1 to 12, clamped), February counted as 29.
fn days_in(month: u8) -> u8 {
    DAYS_IN_MONTH
        .get(usize::from(month.clamp(1, 12)) - 1)
        .copied()
        .unwrap_or(31)
}

pub(crate) fn day_after(month: u8, day: u8) -> (u8, u8) {
    let last = days_in(month);
    if day < last {
        (month, day + 1)
    } else {
        (month % 12 + 1, 1)
    }
}

pub(crate) fn day_before(month: u8, day: u8) -> (u8, u8) {
    if day > 1 {
        (month, day - 1)
    } else {
        let prev = if month <= 1 { 12 } else { month - 1 };
        (prev, days_in(prev))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(actions: &[&str], birthdays: &[(i64, u8, u8)], hidden: bool) -> SuggestionFacts {
        let mut f = SuggestionFacts::default();
        for action in actions {
            f.add_action(action);
        }
        f.close_birthdays = birthdays
            .iter()
            .map(|&(user_id, month, day)| CloseBirthday {
                user_id,
                day,
                month,
                year: None,
            })
            .collect();
        f.birthday_card = if hidden {
            BirthdayCard::Hidden
        } else {
            BirthdayCard::Shown
        };
        f
    }

    #[test]
    fn the_phone_prompt_asks_again_when_its_suggestion_comes_back() {
        let mut f = SuggestionFacts::default();
        assert!(!f.has_action(ACTION_PHONE));
        f.answer_phone_no();
        assert_eq!(f.phone, PhoneSuggestion::Absent, "nothing to answer");
        f.add_action(ACTION_PHONE);
        assert_eq!(f.phone, PhoneSuggestion::Offered);
        f.answer_phone_no();
        assert_eq!(f.phone, PhoneSuggestion::NotMine);
        f.remove_action(ACTION_PHONE);
        assert!(!f.has_action(ACTION_PHONE));
        f.add_action(ACTION_PHONE);
        assert_eq!(f.phone, PhoneSuggestion::Offered);
        f.answer_phone_no();
        f.add_action(ACTION_PHONE);
        assert_eq!(f.phone, PhoneSuggestion::NotMine, "already offered");
        f.add_action(ACTION_PASSWORD);
        assert_eq!(f.phone, PhoneSuggestion::NotMine, "other actions leave it");
    }

    #[test]
    fn nothing_to_suggest() {
        assert_eq!(pick(&facts(&[], &[], false), 3, 14, true, false), None);
        // Another action TDLib knows but the block does not show.
        assert_eq!(
            pick(
                &facts(&["suggestedActionSetPassword"], &[], false),
                3,
                14,
                true,
                false,
            ),
            None
        );
    }

    #[test]
    fn safety_checks_outrank_everything() {
        let f = facts(
            &[ACTION_PHOTO, ACTION_PASSWORD, ACTION_PHONE],
            &[(5, 3, 14)],
            false,
        );
        assert_eq!(pick(&f, 3, 14, true, false), Some(Suggestion::CheckPhone));
        let f = facts(&[ACTION_PHOTO, ACTION_PASSWORD], &[(5, 3, 14)], false);
        assert_eq!(
            pick(&f, 3, 14, true, false),
            Some(Suggestion::CheckPassword)
        );
    }

    #[test]
    fn a_fresh_list_does_not_undo_a_hide_on_its_way() {
        let mut f = facts(&[], &[(1, 5, 5)], false);
        f.hide_birthdays(RequestId(4));
        f.show_birthdays();
        assert_eq!(
            f.birthday_card,
            BirthdayCard::Hiding {
                request: RequestId(4)
            }
        );
        assert!(f.birthdays_hidden());
        f.birthdays_hidden_by(RequestId(4));
        assert_eq!(f.birthday_card, BirthdayCard::Hidden);
        f.show_birthdays();
        assert_eq!(
            f.birthday_card,
            BirthdayCard::Shown,
            "a fresh list re-enables it"
        );
        f.hide_birthdays(RequestId(5));
        f.show_birthdays();
        assert!(
            f.birthdays_hide_failed(RequestId(5)),
            "the error still matches"
        );
    }

    #[test]
    fn only_todays_birthdays_count_and_can_be_hidden() {
        let f = facts(
            &[ACTION_PHOTO],
            &[(5, 3, 13), (6, 3, 14), (7, 3, 14)],
            false,
        );
        assert_eq!(
            pick(&f, 3, 14, true, false),
            Some(Suggestion::Birthdays(vec![6, 7]))
        );
        let hidden = facts(&[ACTION_PHOTO], &[(6, 3, 14)], true);
        assert_eq!(
            pick(&hidden, 3, 14, true, false),
            Some(Suggestion::SetProfilePhoto)
        );
        let tomorrow_only = facts(&[], &[(6, 3, 15)], false);
        assert_eq!(pick(&tomorrow_only, 3, 14, true, false), None);
        // No gift can be bought here: the birthday card would offer one.
        assert_eq!(
            pick(&f, 3, 14, false, false),
            Some(Suggestion::SetProfilePhoto)
        );
    }

    #[test]
    fn profile_nudges_then_premium() {
        let all = facts(
            &[ACTION_PREMIUM, ACTION_PHOTO, ACTION_BIRTHDATE],
            &[],
            false,
        );
        assert_eq!(
            pick(&all, 1, 1, true, false),
            Some(Suggestion::SetBirthdate)
        );
        // Locally suppressed birthdate falls through to the next suggestion.
        assert_eq!(
            pick(&all, 1, 1, true, true),
            Some(Suggestion::SetProfilePhoto)
        );
        let only_birthdate = facts(&[ACTION_BIRTHDATE], &[], false);
        assert_eq!(pick(&only_birthdate, 1, 1, true, true), None);
        let rest = facts(&[ACTION_PREMIUM, ACTION_PHOTO], &[], false);
        assert_eq!(
            pick(&rest, 1, 1, true, false),
            Some(Suggestion::SetProfilePhoto)
        );
        let premium = facts(&[ACTION_PREMIUM], &[], false);
        assert_eq!(
            pick(&premium, 1, 1, true, false),
            Some(Suggestion::UpgradePremium)
        );
    }

    #[test]
    fn copy_names_the_contact_or_counts_them() {
        let one = copy(&Suggestion::Birthdays(vec![1]), &["Ada".into()], "");
        assert_eq!(one.0, "It’s Ada's birthday today! 🎂");
        let many = copy(&Suggestion::Birthdays(vec![1, 2, 3]), &[], "");
        assert_eq!(many.0, "3 contacts have birthdays today! 🎂");
        let phone = copy(&Suggestion::CheckPhone, &[], "15550100");
        assert_eq!(phone.0, "Is +15550100 still your number?");
        let plus = copy(&Suggestion::CheckPhone, &[], "+15550100");
        assert_eq!(plus.0, "Is +15550100 still your number?");
    }

    #[test]
    fn dismissals_name_the_action() {
        assert_eq!(dismiss_action(&Suggestion::Birthdays(vec![1])), None);
        assert_eq!(
            dismiss_action(&Suggestion::SetProfilePhoto),
            Some(ACTION_PHOTO)
        );
        assert_eq!(dismiss_action(&Suggestion::CheckPhone), Some(ACTION_PHONE));
    }

    #[test]
    fn birthday_labels_wrap_month_edges() {
        let b = |month, day| CloseBirthday {
            user_id: 1,
            day,
            month,
            year: None,
        };
        assert_eq!(birthday_label(&b(3, 14), 3, 14), "Today");
        assert_eq!(birthday_label(&b(3, 15), 3, 14), "Tomorrow");
        assert_eq!(birthday_label(&b(3, 13), 3, 14), "Yesterday");
        assert_eq!(birthday_label(&b(1, 1), 12, 31), "Tomorrow");
        assert_eq!(birthday_label(&b(12, 31), 1, 1), "Yesterday");
        assert_eq!(birthday_label(&b(3, 1), 2, 29), "Tomorrow");
        assert_eq!(birthday_label(&b(7, 4), 3, 14), "July 4");
    }

    #[test]
    fn login_email_suggestion_respects_can_be_hidden_and_priority() {
        let mut f = facts(
            &[ACTION_SET_LOGIN_EMAIL, ACTION_PHONE, ACTION_PASSWORD],
            &[],
            false,
        );
        f.login_email_can_be_hidden = false;
        let picked = pick(&f, 3, 14, true, false);
        assert_eq!(
            picked,
            Some(Suggestion::SetLoginEmail {
                can_be_hidden: false
            })
        );
        assert_eq!(
            dismiss_action(&Suggestion::SetLoginEmail {
                can_be_hidden: false
            }),
            None
        );
        assert_eq!(
            dismiss_action(&Suggestion::SetLoginEmail {
                can_be_hidden: true
            }),
            Some(ACTION_SET_LOGIN_EMAIL)
        );
    }
}
