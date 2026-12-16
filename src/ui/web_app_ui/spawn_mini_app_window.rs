//! Methods moved out of `web_app_ui.rs` to keep files under 1000 lines.

use super::helper_pipe::{HelperWriter, Line, read_bounded_line};
use super::*;
use crate::ui::status_note::StatusNote;
use quill::lang::{keys, tr, tr_with};

impl QuillApp {
    pub(super) fn spawn_mini_app_window(
        &mut self,
        launch: WebAppLaunch,
        window: Option<quill::ids::ChatId>,
        cx: &mut Context<Self>,
    ) {
        // An app whose URL lands while Quill is locked (asked for just
        // before the lock) is refused: the helper window would show it,
        // usable, over the lock. TDLib closes the launch.
        if self.refused_while_locked() {
            self.close_refused_launch(launch.launch_id);
            return;
        }
        let Some(path) = helper_path() else {
            self.set_status_note(
                StatusNote::silent(tr(keys::Q_MEDIA_THE_MINI_APP_WINDOW_QUILL_2)),
                cx,
            );
            self.close_refused_launch(launch.launch_id);
            return;
        };
        let account = self.web_app_account();
        let mut command = Command::new(path);
        command
            .arg("--title")
            .arg(&launch.bot_name)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            // The helper is quiet unless `QUILL_WEBVIEW_DEBUG` is set, in
            // which case its trace goes to Quill's stderr.
            .stderr(if std::env::var_os("QUILL_WEBVIEW_DEBUG").is_some() {
                Stdio::inherit()
            } else {
                Stdio::null()
            });
        if let Some(dir) = data_dir(&account, launch.bot_user_id) {
            let _ = std::fs::create_dir_all(&dir);
            command.arg("--data-dir").arg(dir);
        }
        command
            .arg("--data-id")
            .arg(data_store_id(&account, launch.bot_user_id));
        // No console window flashes up next to the mini app on Windows.
        quill::media_tools::NoConsole::no_console(&mut command);
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(_) => {
                self.set_status_note(
                    StatusNote::error(tr(keys::Q_MEDIA_THE_MINI_APP_WINDOW_COULDNT)),
                    cx,
                );
                self.close_refused_launch(launch.launch_id);
                return;
            }
        };
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            self.close_refused_launch(launch.launch_id);
            return;
        };
        let (sender, events) = mpsc::channel();
        quill::thread_guard::spawn_guarded("quill-webview-reader", move || {
            let mut reader = std::io::BufReader::new(stdout);
            // A message at the IPC limit can grow when JSON-escaped.
            let cap = quill_webview_protocol::MAX_IPC_MESSAGE_BYTES * 4;
            let mut logged_too_long = false;
            loop {
                let line = match read_bounded_line(&mut reader, cap) {
                    Ok(Line::Text(line)) => line,
                    Ok(Line::TooLong) => {
                        if !std::mem::replace(&mut logged_too_long, true) {
                            eprintln!(
                                "mini app helper sent a line over {cap} bytes; dropping such lines"
                            );
                        }
                        continue;
                    }
                    Ok(Line::End) | Err(_) => break,
                };
                let Ok(line) = String::from_utf8(line) else {
                    continue;
                };
                if let Ok(event) = decode::<HelperEvent>(&line) {
                    if sender.send(event).is_err() {
                        break;
                    }
                    quill::wake::MINI_APPS.poke();
                }
            }
            let _ = sender.send(HelperEvent::Closed);
            quill::wake::MINI_APPS.poke();
        })
        .ok();
        let in_attachment_menu = self.session().is_some_and(|session| {
            session
                .bots
                .web_apps
                .attachment_menu_bots
                .iter()
                .any(|bot| bot.bot_user_id == launch.bot_user_id && bot.is_added)
        });
        let privacy_policy_url = self
            .session()
            .and_then(|session| session.bots.bot_info.get(&launch.bot_user_id))
            .and_then(|info| info.as_ref())
            .map(|info| info.privacy_policy_url.clone())
            .filter(|url| quill::text::openable_http_url(url));
        // A launch that lands while another app is open replaces it: the
        // old helper quits and TDLib hears `closeWebApp` for its launch,
        // as the window's own close does.
        self.close_mini_app_window(cx);
        self.mini_apps.window = Some(MiniAppWindow {
            child: Some(child),
            writer: HelperWriter::spawn(stdin),
            helper: launch_flow::HelperState::starting(quill::clock::Instant::now()),
            events,
            launch,
            theme: theme_params(cx),
            closing_confirmation: false,
            settings_button: false,
            popups: HashMap::new(),
            popup_seq: 0,
            launch_window: window,
            write_access: launch_flow::WriteAccess::Idle,
            privacy_policy_url,
            in_attachment_menu,
            emoji: Default::default(),
            phone: Default::default(),
            invoice: None,
        });
        self.ensure_mini_app_poll(cx);
    }

    /// A launch that never got a window (locked, no helper, the helper did
    /// not start): TDLib hears `closeWebApp`, so the bot keeps no live
    /// session on the server.
    fn close_refused_launch(&mut self, launch_id: i64) {
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.close_web_app(launch_id);
        }
    }

    /// Close the window (and tell TDLib) without waiting for the helper.
    pub(in crate::ui) fn close_mini_app_window(&mut self, cx: &mut Context<Self>) {
        let Some(window) = self.mini_apps.window.take() else {
            return;
        };
        let launch_id = window.launch.launch_id;
        let phone = window.phone.waiting_on();
        drop(window);
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.close_web_app(launch_id);
            // The phone flow went with the window: nobody takes its answer.
            if let Some(request) = phone {
                live.driver.session.acks.forget(request);
            }
            live.driver
                .session
                .bots
                .web_apps
                .forget_custom_requests_of(launch_id);
        }
        cx.notify();
    }

    /// `account` logged out: its mini app closes first, and the returned
    /// receiver hears once the helper is gone, so its web view data is
    /// removed after (`account_data::forget_after_helper`).
    pub(in crate::ui) fn close_mini_app_for_forget(
        &mut self,
        account: &quill::ids::AccountKey,
    ) -> Option<std::sync::mpsc::Receiver<()>> {
        if self.current_account().as_ref() != Some(account) {
            return None;
        }
        let window = self.mini_apps.window.take()?;
        let launch_id = window.launch.launch_id;
        let phone = window.phone.waiting_on();
        let gone = window.close_with_notice();
        if let Some(live) = self.live.as_mut() {
            let _ = live.driver.close_web_app(launch_id);
            if let Some(request) = phone {
                live.driver.session.acks.forget(request);
            }
            live.driver
                .session
                .bots
                .web_apps
                .forget_custom_requests_of(launch_id);
        }
        gone
    }

    /// The session's one-shot answers.
    pub(super) fn poll_mini_app_session(&mut self, cx: &mut Context<Self>) {
        self.poll_emoji_status(cx);
        self.poll_phone(cx);
        self.poll_invoice(cx);
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let apps = &mut live.driver.session.bots.web_apps;
        let open_result = apps.take_open_result();
        let write_access = std::mem::take(&mut apps.write_access);
        let custom_replies = std::mem::take(&mut apps.custom_replies);
        let attach_bots = std::mem::take(&mut apps.attachment_menu_bot);
        let toggled = std::mem::take(&mut apps.attachment_menu_toggled);
        let found = std::mem::take(&mut apps.found);
        let data_sent = std::mem::take(&mut apps.data_sent);

        if let Some(result) = open_result {
            match result {
                WebAppOpenResult::Opened {
                    bot_user_id,
                    chat_id,
                    source,
                    window,
                    launch_id,
                    url,
                } => {
                    let bot_name = self
                        .session()
                        .and_then(|session| session.users.get(&bot_user_id))
                        .map(|user| user.display_name())
                        .unwrap_or_else(|| tr(keys::Q_MEDIA_MINI_APP).into());
                    self.connection.clear_note();
                    self.spawn_mini_app_window(
                        WebAppLaunch {
                            bot_user_id,
                            bot_name,
                            chat_id,
                            source,
                            launch_id,
                            url,
                        },
                        window,
                        cx,
                    );
                }
                WebAppOpenResult::Failed { message, .. } => {
                    self.set_status_note(StatusNote::error(&message), cx)
                }
            }
        }
        for answer in write_access {
            self.finish_write_access(answer, cx);
        }
        for reply in custom_replies {
            // An answer for another launch than the window open (the app
            // was closed and another opened) is nobody's.
            if let Some(window) = self
                .mini_apps
                .window
                .as_mut()
                .filter(|window| window.launch.launch_id == reply.launch_id)
            {
                let reply = match reply.result {
                    Ok(json) => BridgeReply::custom_method_result(
                        &reply.req_id,
                        serde_json::from_str(&json).unwrap_or(serde_json::Value::Null),
                    ),
                    Err(error) => BridgeReply::custom_method_error(&reply.req_id, &error),
                };
                window.emit(reply);
            }
        }
        // An answer to another request than the flow waits on (a link
        // clicked before the first one answered) is dropped: it never
        // drives this launch, and the flow keeps waiting for its own.
        for (asked, result) in attach_bots {
            let Some(Awaited { then, window, .. }) = self.mini_apps.flow.take_attach_bot_for(asked)
            else {
                continue;
            };
            self.as_asked_by(window, |this| match result {
                Ok(bot) if bot.is_added => this.start_web_app(then, cx),
                Ok(bot) => {
                    // box-host: opened by an answer; the attach-bot deep link request named the window
                    this.mini_apps.flow.ask(WebAppConfirm::AddToMenu {
                        bot,
                        allow_write: true,
                        then,
                    });
                    cx.notify();
                }
                Err(message) => this.set_status_note(StatusNote::error(&message), cx),
            });
        }
        // Each answer is for its own request: the flow waiting for another
        // toggle goes on waiting (its launch is not started by an answer
        // that is not its own).
        for toggle in toggled {
            match toggle.result {
                Ok(added) => {
                    self.set_status_note(
                        if added {
                            StatusNote::silent(tr(keys::BOT_ADD_TO_MENU_DONE))
                        } else {
                            StatusNote::silent(tr(keys::BOT_REMOVE_FROM_MENU_DONE))
                        },
                        cx,
                    );
                    // Only the answer of the add the flow sent goes on to its
                    // launch: another menu change is not it.
                    if let Some(Awaited { then, window, .. }) =
                        self.mini_apps.flow.take_add_for(toggle.request)
                    {
                        self.as_asked_by(window, |this| this.request_web_app(then, false, cx));
                    }
                }
                Err(message) => {
                    self.mini_apps.flow.take_add_for(toggle.request);
                    self.set_status_note(StatusNote::error(&message), cx);
                }
            }
        }
        for (asked, result) in found {
            if let Some(Awaited { then, window, .. }) = self.mini_apps.flow.take_search_for(asked) {
                self.as_asked_by(window, |this| this.found_web_app_answer(then, result, cx));
            }
        }
        // A wait whose request left flight with no answer was dropped: the
        // launch cannot happen, and the poll would wait for it for good.
        let out = self.mini_apps.flow.awaited_request().map(|request| {
            self.session()
                .is_some_and(|session| session.requests.get(request).is_some())
        });
        if out == Some(false)
            && let Some(Awaited { window, .. }) = self.mini_apps.flow.take_lost()
        {
            self.as_asked_by(window, |this| {
                this.set_status_note(
                    StatusNote::error(tr(keys::Q_MEDIA_THE_MINI_APP_WINDOW_COULDNT)),
                    cx,
                )
            });
        }
        for sent in data_sent {
            let sends = &mut self.mini_apps.data_sends;
            let Some(at) = sends.iter().position(|request| *request == sent.request) else {
                continue;
            };
            sends.remove(at);
            match sent.result {
                Ok(()) => {
                    self.set_status_note(StatusNote::silent(tr(keys::Q_MEDIA_SENT_TO_THE_BOT)), cx)
                }
                Err(message) => self.set_status_note(StatusNote::error(&message), cx),
            }
        }
    }

    /// The `sendWebAppData` requests that left flight with no answer
    /// (dropped by the stale sweep or a reconnect) never report: they end
    /// here with an error, as the lost launch waits do. Runs every poll
    /// pass, with or without a live account.
    pub(super) fn end_lost_data_sends(&mut self, cx: &mut Context<Self>) {
        let lost = {
            let session = self.session();
            let out = |request: &quill::ids::RequestId| {
                session.is_some_and(|session| session.requests.get(*request).is_some())
            };
            let (_, lost): (Vec<_>, Vec<_>) = self
                .mini_apps
                .data_sends
                .iter()
                .copied()
                .partition(|request| out(request));
            lost
        };
        if !lost.is_empty() {
            self.mini_apps
                .data_sends
                .retain(|request| !lost.contains(request));
            self.set_status_note(
                StatusNote::error(tr(keys::Q_MEDIA_COULDNT_SEND_THE_APPS_DATA)),
                cx,
            );
        }
    }

    /// The `searchWebApp` answer of a named app link: the launch goes on, or
    /// the terms box asks first.
    fn found_web_app_answer(
        &mut self,
        then: PendingOpen,
        result: Result<quill::telegram::envelope::FoundWebApp, String>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(app) => {
                let bot_id = then.bot_id();
                let verified = self
                    .session()
                    .and_then(|session| session.users.get(&bot_id))
                    .is_some_and(|user| user.verification.is_verified);
                if app.skip_confirmation
                    || (!app.request_write_access
                        && !trust::needs_confirmation(
                            &self.web_app_account(),
                            bot_id,
                            verified,
                            false,
                        ))
                {
                    self.request_web_app(then, false, cx);
                } else {
                    // box-host: opened by an answer; the web app search request named the window
                    self.mini_apps.flow.ask(WebAppConfirm::OpenTerms {
                        then,
                        request_write: app.request_write_access,
                        allow_write: true,
                    });
                    cx.notify();
                }
            }
            Err(message) => self.set_status_note(StatusNote::error(&message), cx),
        }
    }

    pub(super) fn finish_write_access(&mut self, answer: WriteAnswer, cx: &mut Context<Self>) {
        let Some(window) = self.mini_apps.window.as_mut() else {
            return;
        };
        // Only the answer to the request this window is waiting on counts.
        let waiting = match window.write_access {
            launch_flow::WriteAccess::Checking(id) | launch_flow::WriteAccess::Allowing(id) => id,
            launch_flow::WriteAccess::Idle | launch_flow::WriteAccess::Asking { .. } => return,
        };
        if window.launch.bot_user_id != answer.bot_user_id || waiting != answer.request {
            return;
        }
        let checking = matches!(window.write_access, launch_flow::WriteAccess::Checking(_));
        match answer.result {
            WriteAccessResult::Allowed | WriteAccessResult::Granted => {
                window.write_access = launch_flow::WriteAccess::Idle;
                window.emit(BridgeReply::write_access_requested(true));
            }
            WriteAccessResult::Denied => {
                window.write_access = launch_flow::WriteAccess::Idle;
                window.emit(BridgeReply::write_access_requested(false));
            }
            // Only a check can ask the person; a refused grant is a no.
            WriteAccessResult::NeedsConsent if !checking => {
                window.write_access = launch_flow::WriteAccess::Idle;
                window.emit(BridgeReply::write_access_requested(false));
            }
            WriteAccessResult::NeedsConsent => {
                let name = window.launch.bot_name.clone();
                // The consent popup replaces the check that asked for it.
                window.write_access = launch_flow::WriteAccess::Idle;
                let consent = popup(
                    tr(keys::Q_MEDIA_ALLOW_MESSAGING),
                    tr_with(
                        keys::Q_MEDIA_ALLOW_TO_SEND_YOU_MESSAGES,
                        &[("name", &name.to_string())],
                    ),
                    vec![
                        ("cancel", tr(keys::CANCEL), "cancel"),
                        ("allow", tr(keys::Q_MEDIA_ALLOW), "default"),
                    ],
                );
                if let Some(popup) = self.show_mini_app_popup(None, consent, cx) {
                    self.with_window(|window| {
                        window.write_access = launch_flow::WriteAccess::Asking { popup }
                    });
                }
            }
        }
        cx.notify();
    }

    pub(super) fn handle_helper_event(&mut self, event: HelperEvent, cx: &mut Context<Self>) {
        match event {
            HelperEvent::Ready => {
                let Some(window) = self.mini_apps.window.as_mut() else {
                    return;
                };
                window.helper = launch_flow::HelperState::Ready;
                let menu = window.menu();
                let command = HostCommand::Load {
                    url: window.launch.url.clone(),
                    title: window.launch.bot_name.clone(),
                    theme: window.theme.bridge_colors(),
                    menu,
                };
                window.send(&command);
            }
            HelperEvent::WebApp { event, data } => {
                // Unknown or malformed events are dropped, as tdesktop does.
                match parse_event(&event, &data) {
                    Ok(parsed) => self.handle_web_app_event(parsed, cx),
                    // A refused request still gets its answer: the page
                    // waits for it by the id it sent.
                    Err(_) => {
                        if let Some(reply) = refused_request_reply(&event, &data) {
                            self.with_window(|window| window.emit(reply));
                        }
                    }
                }
            }
            HelperEvent::Shell { event } => self.handle_shell_event(event, cx),
            HelperEvent::OpenExternal { url } => self.open_from_mini_app(&url, cx),
            HelperEvent::Closed => self.close_mini_app_window(cx),
            HelperEvent::Error { message } => {
                let note = if message.contains("web view") {
                    if cfg!(target_os = "windows") {
                        StatusNote::info(tr(keys::Q_MEDIA_MINI_APPS_NEED_THE_MICROSOFT))
                    } else if cfg!(target_os = "linux") {
                        StatusNote::info(tr(keys::Q_MEDIA_MINI_APPS_NEED_WEBKITGTK_LIBWEBKIT2GTK))
                    } else {
                        StatusNote::error(tr(keys::Q_MEDIA_THE_MINI_APP_WINDOW_COULDNT_2))
                    }
                } else {
                    StatusNote::error(tr_with(
                        keys::Q_MEDIA_THE_MINI_APP_WINDOW_FAILED,
                        &[("message", &message.to_string())],
                    ))
                };
                self.close_mini_app_window(cx);
                self.set_status_note(note, cx);
            }
        }
    }

    /// Shows `popup` to the helper (a plain one remembered by `purpose`, or
    /// a stage's own, which the stage then holds the id of). The helper shows
    /// one popup at a time, so the ones it replaced never get `popup_closed`:
    /// each is answered as dismissed here, or its request would wait
    /// unanswered and later ones get "busy". `None` with no window.
    pub(super) fn show_mini_app_popup(
        &mut self,
        purpose: Option<PopupPurpose>,
        popup: Popup,
        cx: &mut Context<Self>,
    ) -> Option<PopupId> {
        let window = self.mini_apps.window.as_mut()?;
        let shown = match purpose {
            Some(purpose) => window.show_purpose_popup(purpose, popup),
            None => window.show_popup(popup),
        };
        for replaced in shown.replaced {
            let event = ShellEvent::PopupClosed {
                id: replaced.wire(),
                button: String::new(),
            };
            self.handle_shell_event(event, cx);
        }
        Some(shown.id)
    }

    /// A URL the page tried to leave the frame for.
    pub(super) fn open_from_mini_app(&mut self, url: &str, cx: &mut Context<Self>) {
        if is_telegram_link(url) {
            // Mini apps open over the main window, and so do their links:
            // the main window comes forward to run the resolved step.
            self.as_asked_by(None, |this| this.queue_deep_link(url.to_string()));
            self.raise_main_window_later(cx);
            cx.notify();
            return;
        }
        if !quill::text::openable_http_url(url) {
            return;
        }
        let link = LinkTarget::Url {
            url: url.to_string(),
            label: None,
        };
        match open_decision(&link) {
            OpenDecision::Open => self.open_link(url, cx),
            OpenDecision::Confirm {
                url,
                shown,
                suspicious,
            } => {
                self.message_ui.open_link_confirm =
                    Some(super::super::entity_links::OpenLinkConfirm {
                        url,
                        shown,
                        suspicious,
                        from_poll_option: false,
                    });
                // The box is the main window's (the poll runs as it).
                self.raise_main_window_later(cx);
                cx.notify();
            }
        }
    }

    pub(super) fn with_window(&mut self, f: impl FnOnce(&mut MiniAppWindow)) {
        if let Some(window) = self.mini_apps.window.as_mut() {
            f(window);
        }
    }

    pub(super) fn handle_web_app_event(&mut self, event: WebAppEvent, cx: &mut Context<Self>) {
        let Some((bot_id, bot_name, source, waiting_write_access)) =
            self.mini_apps.window.as_ref().map(|window| {
                (
                    window.launch.bot_user_id,
                    window.launch.bot_name.clone(),
                    window.launch.source.clone(),
                    window.write_access != launch_flow::WriteAccess::Idle,
                )
            })
        else {
            return;
        };
        match event {
            WebAppEvent::Ready | WebAppEvent::RequestTheme | WebAppEvent::RequestViewport => {}
            WebAppEvent::Haptic => {}
            WebAppEvent::Close => self.close_mini_app_window(cx),
            WebAppEvent::DataSend { data } => {
                // The window closes below, so an app sends once.
                if !source.allows_data_send() {
                    return;
                }
                let button_text = match &source {
                    LaunchSource::KeyboardButton { button_text } => button_text.clone(),
                    _ => String::new(),
                };
                let sent = self
                    .live
                    .as_mut()
                    .map(|live| live.driver.send_web_app_data(bot_id, &button_text, &data));
                if let Some(Ok(request)) = sent {
                    self.mini_apps.data_sends.push(request);
                } else {
                    self.set_status_note(
                        StatusNote::error(tr(keys::Q_MEDIA_COULDNT_SEND_THE_APPS_DATA)),
                        cx,
                    );
                }
                // tdesktop closes the panel once the data is on its way.
                self.close_mini_app_window(cx);
            }
            WebAppEvent::SwitchInlineQuery { query, chat_types } => {
                if chat_types.is_empty() {
                    let username = self
                        .session()
                        .and_then(|session| session.users.get(&bot_id))
                        .map(|user| user.username.clone())
                        .unwrap_or_default();
                    let chat = self
                        .mini_apps
                        .window
                        .as_ref()
                        .and_then(|window| window.launch.chat_id)
                        .map(ChatId);
                    if !username.is_empty() {
                        self.mini_apps
                            .render_actions
                            .push(RenderAction::SwitchInline {
                                query: format!("@{username} {query}"),
                                chat,
                            });
                        self.close_mini_app_window(cx);
                        self.raise_main_window_later(cx);
                        cx.notify();
                    }
                }
            }
            WebAppEvent::SetupMainButton(setup) => self.with_window(|window| {
                window.send(&HostCommand::MainButton {
                    button: bottom_button(setup),
                });
            }),
            WebAppEvent::SetupSecondaryButton(setup) => self.with_window(|window| {
                window.send(&HostCommand::SecondaryButton {
                    button: bottom_button(setup),
                });
            }),
            WebAppEvent::SetupBackButton { visible } => self.with_window(|window| {
                window.send(&HostCommand::BackButton { visible });
            }),
            WebAppEvent::SetupSettingsButton { visible } => self.with_window(|window| {
                window.settings_button = visible;
                let menu = window.menu();
                window.send(&HostCommand::SetMenu { menu });
            }),
            WebAppEvent::OpenLink { url, .. } => self.open_from_mini_app(&url, cx),
            WebAppEvent::OpenTgLink { url } => {
                self.as_asked_by(None, |this| this.queue_deep_link(url));
                cx.activate(true);
                cx.notify();
            }
            WebAppEvent::OpenInvoice { slug } => self.request_mini_app_invoice(slug, cx),
            WebAppEvent::OpenPopup(spec) => {
                let app_popup = Popup {
                    id: String::new(),
                    title: spec.title,
                    message: spec.message,
                    buttons: spec
                        .buttons
                        .into_iter()
                        .map(|button| PopupButton {
                            id: button.id,
                            text: button.text,
                            kind: button.kind,
                        })
                        .collect(),
                };
                self.show_mini_app_popup(Some(PopupPurpose::App), app_popup, cx);
            }
            WebAppEvent::RequestWriteAccess => {
                if waiting_write_access {
                    self.with_window(|window| {
                        window.emit(BridgeReply::write_access_requested(false));
                    });
                    return;
                }
                let sent = self
                    .live
                    .as_mut()
                    .map(|live| live.driver.can_bot_send_messages(bot_id));
                self.with_window(|window| match sent {
                    Some(Ok(request)) => {
                        window.write_access = launch_flow::WriteAccess::Checking(request)
                    }
                    _ => window.emit(BridgeReply::write_access_requested(false)),
                });
            }
            WebAppEvent::RequestPhone => self.request_mini_app_phone(cx),
            WebAppEvent::RequestEmojiStatusAccess => self.request_emoji_status_access(cx),
            WebAppEvent::SetEmojiStatus {
                custom_emoji_id,
                duration_secs,
            } => self.request_set_emoji_status(custom_emoji_id, duration_secs, cx),
            WebAppEvent::ReadTextFromClipboard { req_id } => {
                let paste = popup(
                    tr(keys::Q_MEDIA_PASTE_FROM_THE_CLIPBOARD),
                    tr_with(
                        keys::Q_MEDIA_ASKS_TO_READ_WHAT_YOU,
                        &[("bot_name", &bot_name.to_string())],
                    ),
                    vec![
                        ("cancel", tr(keys::CANCEL), "cancel"),
                        ("allow", tr(keys::Q_MEDIA_PASTE), "default"),
                    ],
                );
                self.show_mini_app_popup(Some(PopupPurpose::Clipboard { req_id }), paste, cx);
            }
            WebAppEvent::SetupClosingBehavior { need_confirmation } => {
                self.with_window(|window| window.closing_confirmation = need_confirmation);
            }
            WebAppEvent::SetHeaderColor(spec) => self.with_window(|window| {
                let color = window.resolve_color(&spec);
                window.send(&HostCommand::HeaderColor { color });
            }),
            WebAppEvent::SetBackgroundColor(spec) => self.with_window(|window| {
                let color = window.resolve_color(&spec);
                window.send(&HostCommand::BackgroundColor { color });
            }),
            WebAppEvent::SetBottomBarColor(spec) => self.with_window(|window| {
                let color = window.resolve_color(&spec);
                window.send(&HostCommand::BottomBarColor { color });
            }),
            WebAppEvent::InvokeCustomMethod {
                req_id,
                method,
                params,
            } => {
                let launch_id = self
                    .mini_apps
                    .window
                    .as_ref()
                    .map_or(0, |window| window.launch.launch_id);
                let sent = self.live.as_mut().map(|live| {
                    live.driver.send_web_app_custom_request(
                        bot_id,
                        launch_id,
                        &req_id,
                        &method,
                        &params.to_string(),
                    )
                });
                if !matches!(sent, Some(Ok(_))) {
                    self.with_window(|window| {
                        window.emit(BridgeReply::custom_method_error(&req_id, "UNKNOWN_ERROR"));
                    });
                }
            }
            WebAppEvent::Unsupported { reply, .. } => {
                if let Some(reply) = reply {
                    self.with_window(|window| window.emit(reply));
                }
            }
        }
    }

    pub(super) fn handle_shell_event(&mut self, event: ShellEvent, cx: &mut Context<Self>) {
        let Some((bot_id, closing_confirmation, privacy_policy_url)) =
            self.mini_apps.window.as_ref().map(|window| {
                (
                    window.launch.bot_user_id,
                    window.closing_confirmation,
                    window.privacy_policy_url.clone(),
                )
            })
        else {
            return;
        };
        match event {
            ShellEvent::Close { force } => {
                if closing_confirmation && !force {
                    let confirm = popup(
                        tr(keys::Q_MEDIA_CLOSE_THE_MINI_APP),
                        tr(keys::Q_MEDIA_CHANGES_YOU_MADE_MAY_NOT).into(),
                        vec![
                            ("cancel", tr(keys::CANCEL), "cancel"),
                            ("close", tr(keys::Q_MEDIA_CLOSE_ANYWAY), "destructive"),
                        ],
                    );
                    self.show_mini_app_popup(Some(PopupPurpose::CloseConfirm), confirm, cx);
                } else {
                    self.close_mini_app_window(cx);
                }
            }
            ShellEvent::Back | ShellEvent::Reload | ShellEvent::FrameLoaded => {}
            ShellEvent::Menu { id } => match id.as_str() {
                "open_bot" => {
                    self.mini_apps
                        .render_actions
                        .push(RenderAction::OpenBotChat { bot_id });
                    self.raise_main_window_later(cx);
                    cx.notify();
                }
                "terms" => self.open_link(MINI_APP_TERMS_URL, cx),
                "privacy" => {
                    if let Some(url) = privacy_policy_url {
                        self.open_link(&url, cx);
                    }
                }
                "remove_from_menu" => {
                    let name = self
                        .mini_apps
                        .window
                        .as_ref()
                        .map(|window| window.launch.bot_name.clone())
                        .unwrap_or_default();
                    self.mini_apps
                        .flow
                        .ask(WebAppConfirm::RemoveFromMenu { bot_id, name });
                    self.open_box(crate::ui::shell::DialogKind::WebAppConfirm);
                    cx.notify();
                }
                _ => {}
            },
            ShellEvent::PopupClosed { id, button } => {
                let Some(popup) = PopupId::from_wire(&id) else {
                    return;
                };
                let purpose = self
                    .mini_apps
                    .window
                    .as_mut()
                    .and_then(|window| window.popups.remove(&popup));
                let Some(purpose) = purpose else {
                    self.answer_stage_popup(popup, &button, cx);
                    return;
                };
                match purpose {
                    PopupPurpose::App => self.with_window(|window| {
                        window.emit(BridgeReply::popup_closed(&button));
                    }),
                    PopupPurpose::Clipboard { req_id } => {
                        let text = (button == "allow")
                            .then(|| cx.read_from_clipboard().and_then(|item| item.text()))
                            .flatten();
                        self.with_window(|window| {
                            window.emit(BridgeReply::clipboard_text_received(
                                &req_id,
                                text.as_deref(),
                            ));
                        });
                    }
                    PopupPurpose::CloseConfirm => {
                        if button == "close" {
                            self.close_mini_app_window(cx);
                        }
                    }
                }
            }
        }
    }

    /// A popup no plain purpose was kept for: the stage that holds its id,
    /// if any, takes the answer. An id no stage holds is nobody's.
    fn answer_stage_popup(&mut self, popup: PopupId, button: &str, cx: &mut Context<Self>) {
        let Some((owner, bot_id)) = self.mini_apps.window.as_ref().and_then(|window| {
            window
                .popup_owner(popup)
                .map(|owner| (owner, window.launch.bot_user_id))
        }) else {
            return;
        };
        match owner {
            PopupOwner::WriteAccess => {
                let sent = (button == "allow")
                    .then(|| {
                        self.live
                            .as_mut()
                            .map(|live| live.driver.allow_bot_to_send_messages(bot_id))
                    })
                    .flatten();
                self.with_window(|window| match sent {
                    Some(Ok(request)) => {
                        window.write_access = launch_flow::WriteAccess::Allowing(request)
                    }
                    _ => {
                        window.write_access = launch_flow::WriteAccess::Idle;
                        window.emit(BridgeReply::write_access_requested(false));
                    }
                });
            }
            PopupOwner::EmojiAccess => self.answer_emoji_status_access(popup, button, cx),
            PopupOwner::EmojiStatus => self.answer_set_emoji_status(popup, button, cx),
            PopupOwner::Phone => self.answer_phone_prompt(popup, button, cx),
        }
    }

    /// Render-time half: what needs the window.
    pub(in crate::ui) fn run_pending_mini_app_action(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for action in std::mem::take(&mut self.mini_apps.render_actions) {
            match action {
                RenderAction::SwitchInline { query, chat } => {
                    self.switch_inline_into(chat, query, window, cx);
                }
                RenderAction::OpenBotChat { bot_id } => self.open_user_chat(bot_id, window, cx),
                // The checkout opens over the main window, as the mini app
                // does; the main frame runs this, so that window asks.
                RenderAction::OpenInvoice { slug } => self.as_asked_by(None, |this| {
                    this.open_mini_app_invoice(slug, window, cx);
                }),
            }
        }
    }

    /// The switch-inline text goes to the chat the app was opened from: its
    /// chat window when one shows it, else the main window, which opens
    /// that chat first. Nothing lands when the chat cannot be opened.
    fn switch_inline_into(
        &mut self,
        chat: Option<ChatId>,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(chat) = chat else {
            self.insert_switch_inline_query(&query, window, cx);
            return;
        };
        let text = query.clone();
        if self.hand_to_chat_window(chat, cx, move |this, window, cx| {
            this.insert_switch_inline_query(&text, window, cx);
        }) {
            return;
        }
        if self.open_chat_id() != Some(chat) {
            self.select_listed_chat(chat, window, cx);
        }
        if self.open_chat_id() == Some(chat) {
            self.insert_switch_inline_query(&query, window, cx);
        }
    }

    /// Whether the open window shows `bot_id`'s app (the Apps tab row).
    pub(in crate::ui) fn mini_app_open_for(&self, bot_id: i64) -> bool {
        self.mini_apps
            .window
            .as_ref()
            .is_some_and(|window| window.launch.bot_user_id == bot_id)
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "switch_inline_tests.rs"]
mod switch_inline_tests;
