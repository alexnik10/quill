//! Validation and hand-off of Telegram links that arrive from outside the
//! window: the OS URL-open callback (macOS `application:openURLs:`), argv of
//! a second launch forwarded over the single-instance socket, and the
//! launch argv itself.
//!
//! Links are untrusted input (any web page can fire a `tg://` URL), so
//! [`sanitize_link`] accepts only Telegram link shapes and never anything
//! that could carry a file path or a command line flag. Accepted links are
//! queued in a process-wide inbox; the UI poll loop drains it and feeds the
//! same `getDeepLinkInfo` pipeline as an in-app click (`ui::deep_links`).
#![deny(clippy::indexing_slicing)]

use crate::locks::LockExt;
use std::collections::VecDeque;
use std::sync::Mutex;

/// Longest link accepted. Telegram links are short; this bounds queue memory.
const MAX_LINK_BYTES: usize = 2048;
/// Longest Wayland activation token accepted from a second launch or the
/// notification daemon. Real tokens are short opaque strings (a UUID or random
/// hex); this bounds IPC and memory.
const MAX_ACTIVATION_TOKEN_BYTES: usize = 256;
/// Links kept while the UI is busy with another flow.
const MAX_QUEUED: usize = 8;
/// Hosts whose `http(s)` links Telegram treats as its own.
const WEB_HOSTS: [&str; 3] = ["t.me", "telegram.me", "telegram.dog"];

/// Normalizes one external string into a link Quill may act on, or `None`.
///
/// Accepts `tg://…` (and the `tg:…` shorthand, rewritten to `tg://…`) and
/// `http(s)://t.me|telegram.me|telegram.dog/<path>`. Rejects anything with
/// whitespace or control characters, userinfo/port tricks in the host, and
/// anything over [`MAX_LINK_BYTES`].
pub fn sanitize_link(raw: &str) -> Option<String> {
    let link = raw.trim();
    if link.is_empty()
        || link.len() > MAX_LINK_BYTES
        || link.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    let lower = link.to_ascii_lowercase();
    if lower.starts_with("tg:") {
        let body = link.get(3..).unwrap_or_default();
        let body = body.trim_prefix("//");
        // `tg://` alone (or `tg:///`) names nothing to open.
        if body.trim_matches('/').is_empty() {
            return None;
        }
        return Some(format!("tg://{body}"));
    }
    let after_scheme = if lower.starts_with("https://") {
        link.get(8..).unwrap_or_default()
    } else if lower.starts_with("http://") {
        link.get(7..).unwrap_or_default()
    } else {
        return None;
    };
    let host_end = after_scheme.find(['/', '?', '#'])?;
    let host = after_scheme.get(..host_end).unwrap_or_default();
    let path = after_scheme.get(host_end..).unwrap_or_default();
    if !WEB_HOSTS.iter().any(|h| host.eq_ignore_ascii_case(h)) {
        return None;
    }
    // Needs something to open: `https://t.me/` alone is the landing page.
    if path.trim_matches('/').is_empty() {
        return None;
    }
    Some(link.to_string())
}

/// Normalizes a Wayland activation token (`XDG_ACTIVATION_TOKEN`,
/// `DESKTOP_STARTUP_ID` or `org.freedesktop.Notifications.ActivationToken`),
/// or `None` when empty, oversized, or containing whitespace or control
/// characters.
pub fn sanitize_activation_token(raw: &str) -> Option<String> {
    let token = raw.trim();
    if token.is_empty()
        || token.len() > MAX_ACTIVATION_TOKEN_BYTES
        || token.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    Some(token.to_string())
}

/// A pending request to bring the main window forward, carrying any Wayland
/// activation token the launcher passed to the second instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivationAsk {
    pub token: Option<String>,
}

#[derive(Default)]
struct Inbox {
    links: VecDeque<String>,
    activation: Option<ActivationAsk>,
    /// A later launch asked this Quill to quit (`--quit`).
    quit: bool,
    /// Links turned away because the queue was full, until the UI says so.
    dropped: u32,
}

impl Inbox {
    fn note_activation(&mut self, token: Option<String>) {
        let token = token.and_then(|value| sanitize_activation_token(&value));
        match &mut self.activation {
            Some(existing) => {
                if token.is_some() {
                    existing.token = token;
                }
            }
            None => {
                self.activation = Some(ActivationAsk { token });
            }
        }
    }
}

static INBOX: Mutex<Inbox> = Mutex::new(Inbox {
    links: VecDeque::new(),
    activation: None,
    quit: false,
    dropped: 0,
});

fn inbox() -> std::sync::MutexGuard<'static, Inbox> {
    // A panicked pusher leaves plain data behind; keep using it.
    INBOX.lock_or_recover()
}

/// What became of an external link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushOutcome {
    /// Not a Telegram link: left to other handlers.
    Rejected,
    Queued,
    /// The same link already waits.
    Duplicate,
    /// The queue is full: the link was dropped and the UI will say so.
    Full,
}

impl PushOutcome {
    /// Whether the link was a Telegram link (the window is raised).
    pub fn is_link(self) -> bool {
        self != Self::Rejected
    }
}

/// Validates and queues an external link, and asks for the window to be
/// raised.
pub fn push_external_link(raw: &str) -> PushOutcome {
    let Some(link) = sanitize_link(raw) else {
        return PushOutcome::Rejected;
    };
    let mut inbox = inbox();
    inbox.note_activation(None);
    let outcome = if inbox.links.contains(&link) {
        PushOutcome::Duplicate
    } else if inbox.links.len() < MAX_QUEUED {
        inbox.links.push_back(link);
        PushOutcome::Queued
    } else {
        inbox.dropped = inbox.dropped.saturating_add(1);
        PushOutcome::Full
    };
    drop(inbox);
    wake_ui();
    outcome
}

/// Whether links were dropped for a full queue since the last call.
pub fn take_dropped() -> bool {
    std::mem::take(&mut inbox().dropped) > 0
}

/// Handles the argv of a later launch (running on the single-instance
/// listener thread): queue every valid link and raise the window. A bare
/// `--start-minimized` relaunch (autostart while already running) must not
/// steal focus.
pub fn handle_forwarded_launch(args: &[String]) {
    handle_forwarded_launch_with_token(args, None);
}

/// Like [`handle_forwarded_launch`], carrying any Wayland activation token
/// the launching process received in its environment.
pub fn handle_forwarded_launch_with_token(args: &[String], activation_token: Option<String>) {
    // tdesktop `CMD:quit`: the jump list's or desktop action's "Quit".
    if args.iter().any(|arg| arg == crate::start_files::QUIT_FLAG) {
        inbox().quit = true;
        crate::wake::CHROME.poke();
        return;
    }
    if crate::style::start::option_given(args) {
        crate::style::start::ask_running();
        // Also a silent launch without a link has to be heard now.
        wake_ui();
    }
    let mut accepted = false;
    for arg in args {
        accepted |= push_external_link(arg).is_link();
    }
    let silent = args.iter().any(|arg| arg == "--start-minimized");
    if !silent && (!accepted || activation_token.is_some()) {
        request_activation_with_token(activation_token);
    }
}

/// Asks the UI to raise the main window (a bare second launch).
pub fn request_activation() {
    request_activation_with_token(None);
}

/// Asks the UI to raise the main window, attaching any Wayland activation
/// token from the launching process.
pub fn request_activation_with_token(token: Option<String>) {
    inbox().note_activation(token);
    wake_ui();
}

/// Wake the inbox task, which sleeps while nothing arrives.
fn wake_ui() {
    crate::wake::LINKS.poke();
}

/// Consumes the pending "raise the window" request and its activation token.
pub fn take_activation_ask() -> Option<ActivationAsk> {
    inbox().activation.take()
}

/// Consumes the pending "raise the window" request.
pub fn take_activation() -> bool {
    take_activation_ask().is_some()
}

/// Puts back an activation no window could take (preserving any newer token
/// that arrived in the meantime).
pub fn keep_activation_ask(ask: ActivationAsk) {
    let mut inbox = inbox();
    match &mut inbox.activation {
        Some(newer) => {
            if newer.token.is_none() {
                newer.token = ask.token;
            }
        }
        None => inbox.activation = Some(ask),
    }
}

/// Puts back an activation no window could take.
pub fn keep_activation() {
    keep_activation_ask(ActivationAsk { token: None });
}

/// Consumes the pending "quit" request of a later `--quit` launch.
pub fn take_quit_request() -> bool {
    std::mem::take(&mut inbox().quit)
}

/// Whether a link is queued and not handed out yet.
pub fn has_pending_links() -> bool {
    !inbox().links.is_empty()
}

/// Next queued link, oldest first.
pub fn pop_link() -> Option<String> {
    inbox().links.pop_front()
}

#[cfg(test)]
mod tests {
    use super::{
        PushOutcome, handle_forwarded_launch, push_external_link, sanitize_link, take_quit_request,
    };

    #[test]
    fn a_forwarded_quit_is_taken_once() {
        handle_forwarded_launch(&["--quit".to_string()]);
        assert!(take_quit_request());
        assert!(!take_quit_request());
    }

    #[test]
    fn accepts_telegram_shapes() {
        assert_eq!(
            sanitize_link("tg://resolve?domain=durov").as_deref(),
            Some("tg://resolve?domain=durov")
        );
        assert_eq!(
            sanitize_link("TG:resolve?domain=durov").as_deref(),
            Some("tg://resolve?domain=durov")
        );
        assert!(sanitize_link("https://t.me/durov/42").is_some());
        assert!(sanitize_link("http://telegram.me/durov").is_some());
        assert!(sanitize_link("https://TELEGRAM.DOG/+AbCdEf").is_some());
        assert!(sanitize_link("  https://t.me/joinchat/xyz\n").is_some());
    }

    #[test]
    fn rejects_everything_else() {
        for bad in [
            "",
            "tg://",
            "tg:",
            "https://t.me/",
            "https://t.me",
            "https://evil.com/t.me/x",
            "https://t.me.evil.com/x",
            "https://t.me@evil.com/x",
            "https://t.me:8080/x",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "/Users/me/photo.png",
            "notes.txt",
            "--connect-smoke",
            "tg://resolve?domain=a b",
            "tg://resolve\n--flag",
            "ftp://t.me/x",
        ] {
            assert_eq!(sanitize_link(bad), None, "{bad:?}");
        }
        assert_eq!(sanitize_link(&format!("tg://{}", "a".repeat(3000))), None);
    }

    #[test]
    fn activation_token_sanitization_rejects_blank_control_and_oversized() {
        assert_eq!(
            super::sanitize_activation_token("  tok-abc_123  ").as_deref(),
            Some("tok-abc_123")
        );
        for bad in ["", "   ", "a b", "a\nb", "a\tb", "a\0b"] {
            assert_eq!(super::sanitize_activation_token(bad), None, "{bad:?}");
        }
        assert_eq!(
            super::sanitize_activation_token(&"x".repeat(super::MAX_ACTIVATION_TOKEN_BYTES + 1)),
            None
        );
    }

    #[test]
    fn inbox_queues_dedupes_and_activates() {
        // The one test that owns the global inbox, to avoid cross-test races.
        while super::pop_link().is_some() {}
        let _ = super::take_activation();
        let _ = super::take_dropped();
        assert_eq!(
            push_external_link("file:///etc/passwd"),
            PushOutcome::Rejected
        );
        assert!(!super::take_activation());
        assert_eq!(
            push_external_link("tg://resolve?domain=a"),
            PushOutcome::Queued
        );
        assert_eq!(
            push_external_link("tg://resolve?domain=a"),
            PushOutcome::Duplicate
        );
        assert_eq!(
            push_external_link("tg://resolve?domain=b"),
            PushOutcome::Queued
        );
        assert!(super::take_activation());
        assert!(!super::take_activation());
        assert_eq!(super::pop_link().as_deref(), Some("tg://resolve?domain=a"));
        assert_eq!(super::pop_link().as_deref(), Some("tg://resolve?domain=b"));
        assert_eq!(super::pop_link(), None);
        assert!(!super::take_dropped());

        // A full queue says so instead of dropping silently.
        for n in 0..super::MAX_QUEUED {
            assert_eq!(
                push_external_link(&format!("tg://resolve?domain=l{n}")),
                PushOutcome::Queued
            );
        }
        assert_eq!(
            push_external_link("tg://resolve?domain=late"),
            PushOutcome::Full
        );
        assert!(super::take_dropped());
        assert!(!super::take_dropped());
        while super::pop_link().is_some() {}
        let _ = super::take_activation();

        // A forwarded launch: links queue; a bare relaunch raises the window;
        // an autostart relaunch stays silent.
        super::handle_forwarded_launch(&["tg://resolve?domain=c".to_string()]);
        assert!(super::take_activation());
        assert_eq!(super::pop_link().as_deref(), Some("tg://resolve?domain=c"));
        super::handle_forwarded_launch(&[]);
        assert!(super::take_activation());
        super::handle_forwarded_launch(&["--start-minimized".to_string()]);
        assert!(!super::take_activation());

        // Forwarded Wayland activation tokens survive bare and link launches,
        // and `keep_activation_ask` preserves them across main-window recovery.
        super::handle_forwarded_launch_with_token(&[], Some("tok-bare".to_string()));
        let ask = super::take_activation_ask().expect("activation queued");
        assert_eq!(ask.token.as_deref(), Some("tok-bare"));
        super::keep_activation_ask(ask);
        assert_eq!(
            super::take_activation_ask().and_then(|kept| kept.token),
            Some("tok-bare".to_string())
        );

        super::handle_forwarded_launch_with_token(
            &["tg://resolve?domain=d".to_string()],
            Some("tok-link".to_string()),
        );
        assert_eq!(
            super::take_activation_ask().and_then(|ask| ask.token),
            Some("tok-link".to_string())
        );
        assert_eq!(super::pop_link().as_deref(), Some("tg://resolve?domain=d"));

        super::handle_forwarded_launch_with_token(
            &["--start-minimized".to_string()],
            Some("tok-ignored".to_string()),
        );
        assert_eq!(super::take_activation_ask(), None);
    }
}
