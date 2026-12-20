//! The suggestions block on top of the chat list (tdesktop
//! `Dialogs::TopBarSuggestionContent`); what it shows and says is decided
//! in `quill::chatlist_suggestions`.
#![deny(clippy::indexing_slicing)]

use super::app::QuillApp;
use super::pressable::PressableDiv;
use crate::ui::status_note::StatusNote;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::chatlist_suggestions::{BirthdayCard, Suggestion, copy, pick};
use quill::lang::{keys, tr, tr_with};

impl QuillApp {
    fn current_suggestion(&self) -> Option<Suggestion> {
        let session = self.session()?;
        let today = quill::local_time::civil_local(quill::local_time::now_unix());
        pick(
            &session.chat_list.suggestions,
            today.month,
            today.day,
            session.premium_possible(),
            self.chat_prefs.birthday_suggestion_hidden,
        )
    }

    /// Dismiss: `hideSuggestedAction` / `hideContactCloseBirthdays`. The
    /// birthday card says where gifts can still be sent.
    pub(super) fn dismiss_suggestion(&mut self, suggestion: &Suggestion, cx: &mut Context<Self>) {
        match self.live.as_mut() {
            Some(live) => {
                if live.driver.hide_suggestion(suggestion).is_err() {
                    self.set_note(StatusNote::error(tr(
                        keys::Q_MISC_COULD_NOT_HIDE_THE_SUGGESTION,
                    )));
                    cx.notify();
                    return;
                }
            }
            None => {
                if let Some(demo) = self.demo_session.as_mut() {
                    match quill::chatlist_suggestions::dismiss_action(suggestion) {
                        Some(action) => {
                            demo.chat_list.suggestions.remove_action(action);
                        }
                        None => demo.chat_list.suggestions.birthday_card = BirthdayCard::Hidden,
                    }
                }
            }
        }
        if matches!(suggestion, Suggestion::SetBirthdate) {
            self.set_chat_prefs(cx, |prefs| prefs.birthday_suggestion_hidden = true);
        }
        if matches!(suggestion, Suggestion::Birthdays(_)) {
            self.set_note(StatusNote::info(tr(
                keys::DIALOGS_SUGGESTIONS_BIRTHDAY_CONTACT_DISMISS,
            )));
        }
        cx.notify();
    }

    /// The tap on the card itself.
    fn open_suggestion(
        &mut self,
        suggestion: &Suggestion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use super::navigation::NavigationAction as Nav;
        match suggestion {
            // tdesktop: one contact opens the gift picker for them, more
            // open the gift recipient list.
            Suggestion::Birthdays(ids) => match ids.as_slice() {
                [user_id] => self.open_send_gift_to_user(*user_id, window, cx),
                _ => self.open_gift_recipients(window, cx),
            },
            Suggestion::SetLoginEmail { .. } => {
                self.open_twofa_login_email(window, cx);
            }
            Suggestion::SetBirthdate | Suggestion::SetProfilePhoto => {
                self.navigate(Nav::Profile, window, cx)
            }
            Suggestion::CheckPassword => {
                self.navigate(Nav::Privacy, window, cx);
            }
            Suggestion::UpgradePremium => self.navigate(Nav::Premium, window, cx),
            Suggestion::CheckPhone => {}
        }
    }

    /// Settings > Contacts: contacts whose birthday is yesterday, today or
    /// tomorrow, from `updateContactCloseBirthdays`. A tap opens the chat.
    pub(super) fn birthday_contacts_block(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let session = self.session()?;
        let list = &session.chat_list.suggestions.close_birthdays;
        if list.is_empty() {
            return None;
        }
        let today = quill::local_time::civil_local(quill::local_time::now_unix());
        let muted = cx.theme().muted_foreground;
        let mut block = div()
            .id("birthday-contacts")
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(muted)
                    .child(tr(keys::GIFT_SUBTITLE_BIRTHDAYS).to_uppercase()),
            );
        for entry in list {
            let user_id = entry.user_id;
            let name = session
                .user(user_id)
                .map(|user| user.display_name())
                .unwrap_or_else(|| {
                    tr_with(keys::Q_MISC_USER, &[("user_id", &user_id.to_string())])
                });
            let when = quill::chatlist_suggestions::birthday_label(entry, today.month, today.day);
            block = block.child(
                div()
                    .id(("birthday-contact", user_id as u64))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .role(gpui_kit::Role::Button)
                    .aria_label(format!("{name}, {when}"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_user_chat(user_id, window, cx);
                    }))
                    .child(div().text_sm().truncate().child(name))
                    .child(div().text_xs().text_color(muted).child(when)),
            );
        }
        Some(
            block
                .child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(tr(keys::Q_MISC_CONTACTS_CELEBRATING_YESTERDAY_TODAY_OR)),
                )
                .into_any_element(),
        )
    }

    pub(super) fn suggestion_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        // Running gift auctions with a bid of the user take the slot
        // first (tdesktop ranks them above every suggestion but the
        // unreviewed-login one, `Priority::GiftAuctions`).
        if let Some(bar) = self.gift_auction_bar(cx) {
            return Some(bar);
        }
        let suggestion = self.current_suggestion()?;
        let session = self.session()?;
        let names: Vec<String> = match &suggestion {
            Suggestion::Birthdays(ids) => ids
                .iter()
                .filter_map(|id| session.user(*id).map(|user| user.display_name()))
                .collect(),
            _ => Vec::new(),
        };
        let phone = session
            .my_user_id
            .and_then(|me| session.user(me))
            .map(|user| super::group_panels::format_phone(&user.phone_number))
            .unwrap_or_default();
        let (title, about) = copy(&suggestion, &names, &phone);
        let theme = cx.theme();
        let (muted, border, fill) = (
            theme.muted_foreground,
            theme.border,
            theme.accent.opacity(0.1),
        );
        let phone_check = matches!(suggestion, Suggestion::CheckPhone);
        let can_dismiss = !matches!(
            suggestion,
            Suggestion::SetLoginEmail {
                can_be_hidden: false
            }
        );
        let tap = suggestion.clone();
        let dismiss = suggestion.clone();
        let keep = suggestion.clone();
        let title = SharedString::from(title);
        let about = SharedString::from(about);
        let has_about = !about.trim().is_empty() && about.trim() != title.trim();
        let title_el = if phone_check {
            div()
                .id("suggestion-title")
                .role(gpui_kit::Role::Label)
                .aria_value(title.clone())
                .text_sm()
                .font_semibold()
                .child(title.clone())
                .into_any_element()
        } else {
            div()
                .text_sm()
                .font_semibold()
                .child(title.clone())
                .into_any_element()
        };
        let about_el = if phone_check && has_about {
            div()
                .id("suggestion-about")
                .role(gpui_kit::Role::Label)
                .aria_value(about.clone())
                .text_xs()
                .text_color(muted)
                .child(about.clone())
                .into_any_element()
        } else {
            div()
                .text_xs()
                .text_color(muted)
                .child(about.clone())
                .into_any_element()
        };
        let body = div()
            .id("suggestion-body")
            .debug_selector(|| "suggestion-body".into())
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_0p5()
            .aria_label(title)
            .when(has_about, |this| this.aria_description(about))
            .when(!phone_check, |this| {
                this.cursor_pointer()
                    .tab_index(0)
                    .rounded_sm()
                    .focus_ring_visible(cx.theme())
                    .role(gpui_kit::Role::Button)
            })
            .when(phone_check, |this| this.role(gpui_kit::Role::Group))
            .child(title_el)
            .child(about_el)
            .when(!phone_check, |this| {
                this.on_click(cx.listener(move |this, _, window, cx| {
                    this.open_suggestion(&tap, window, cx);
                }))
            })
            .when(phone_check, |this| {
                this.child(
                    div()
                        .flex()
                        .gap_2()
                        .pt_1()
                        .child(
                            Button::new("suggestion-phone-yes")
                                .label(tr(keys::BOX_YES))
                                .small()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.dismiss_suggestion(&keep, cx);
                                })),
                        )
                        .child(
                            Button::new("suggestion-phone-no")
                                .label(tr(keys::BOX_NO))
                                .small()
                                .ghost()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.set_note(StatusNote::silent(
                                        quill::phone_suggestion::CHANGE_NOTE,
                                    ));
                                    cx.notify();
                                })),
                        ),
                )
            });
        Some(
            div()
                .id("suggestion-card")
                .flex()
                .items_start()
                .gap_2()
                .px_3()
                .py_2()
                .rounded_md()
                .border_1()
                .border_color(border)
                .bg(fill)
                .child(body)
                .when(can_dismiss, |card| {
                    card.child(
                        Button::new("suggestion-dismiss")
                            .icon(IconName::X)
                            .ghost()
                            .small()
                            .tooltip(tr(keys::Q_MISC_HIDE))
                            .accessibility_label(tr(keys::Q_MISC_HIDE_SUGGESTION))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.dismiss_suggestion(&dismiss, cx);
                            })),
                    )
                })
                .into_any_element(),
        )
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod tests {
    use crate::ui::app::QuillApp;
    use crate::ui::appearance::own_appearance_prefs;
    use crate::ui::keybindings::bind_keys;
    use crate::ui::screenshot_demo::ScreenshotDemo;
    use crate::ui::shell::QuillShell;
    use gpui_kit::component::Root;
    use gpui_kit::{AppContext, Entity, TestAppContext, VisualTestContext, px, size};
    use quill::chatlist_suggestions::{ACTION_BIRTHDATE, Suggestion};

    fn new_app(cx: &mut TestAppContext) -> (Entity<QuillApp>, VisualTestContext) {
        cx.update(gpui_kit::init);
        cx.update(bind_keys);
        let slot = std::rc::Rc::new(std::cell::RefCell::new(None));
        let slot_in = slot.clone();
        let demo = ScreenshotDemo::named("ready-chats");
        let handle = cx.open_window(size(px(1100.), px(700.)), move |window, cx| {
            let view = cx.new(|cx| QuillApp::new_with_demo(window, cx, None, Some(demo)));
            *slot_in.borrow_mut() = Some(view.clone());
            let shell = cx.new(|_| QuillShell::new(view));
            Root::new(shell, window, cx)
        });
        let app: Entity<QuillApp> = slot.borrow().clone().unwrap();
        let vcx = VisualTestContext::from_window(handle.into(), cx);
        (app, vcx)
    }

    #[gpui_kit::test]
    fn dismissing_birthday_suggestion_stays_hidden_when_reoffered(cx: &mut TestAppContext) {
        let _prefs = own_appearance_prefs("quill-birthday-suggestion-hidden");
        let (app, mut vcx) = new_app(cx);
        app.update(&mut vcx, |app, cx| {
            app.chat_prefs.birthday_suggestion_hidden = false;
            if let Some(session) = app.demo_session.as_mut() {
                session.chat_list.suggestions.add_action(ACTION_BIRTHDATE);
            }
            assert_eq!(app.current_suggestion(), Some(Suggestion::SetBirthdate));

            app.dismiss_suggestion(&Suggestion::SetBirthdate, cx);
            assert!(app.chat_prefs.birthday_suggestion_hidden);
            assert_eq!(app.current_suggestion(), None);

            // Telegram re-offering the suggested action keeps it suppressed locally.
            if let Some(session) = app.demo_session.as_mut() {
                session.chat_list.suggestions.add_action(ACTION_BIRTHDATE);
            }
            assert_eq!(app.current_suggestion(), None);
        });
    }

    #[gpui_kit::test]
    fn mandatory_login_email_suggestion_hides_dismiss_and_opens_login_email(
        cx: &mut TestAppContext,
    ) {
        use gpui_kit::test::TestWindowExt;
        use quill::chatlist_suggestions::ACTION_SET_LOGIN_EMAIL;
        let _prefs = own_appearance_prefs("quill-login-email-suggestion-ui");
        let (app, mut vcx) = new_app(cx);
        let vcx = &mut vcx;
        app.update(vcx, |app, cx| {
            if let Some(session) = app.demo_session.as_mut() {
                session.chat_list.suggestions.login_email_can_be_hidden = false;
                session
                    .chat_list
                    .suggestions
                    .add_action(ACTION_SET_LOGIN_EMAIL);
            }
            assert_eq!(
                app.current_suggestion(),
                Some(Suggestion::SetLoginEmail {
                    can_be_hidden: false
                })
            );
            app.notify_sidebar(cx);
            cx.notify();
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("suggestion-dismiss").is_none());
        });
        let bounds = vcx
            .debug_bounds("suggestion-body")
            .expect("suggestion card body");
        vcx.simulate_click(bounds.center(), gpui_kit::Modifiers::default());
        vcx.run_until_parked();
        vcx.update(|window, cx| window.render_frame(cx));
        app.read_with(vcx, |app, _| {
            assert!(app.twofa.is_open());
            assert_eq!(app.twofa.view(), crate::ui::TwofaView::LoginEmail);
        });
    }
}
