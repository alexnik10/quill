//! The connection pill (`ui/connection_pill.rs`).
//!
//! `QUILL_DEMO_CONNECTION=offline|proxy|connecting` (default: proxy),
//! `QUILL_DEMO_LAYOUT=floating`, `QUILL_DEMO_GLASS=on`,
//! `QUILL_DEMO_DENSITY=compact`, `QUILL_DEMO_FOLDER_RAIL=left`,
//! `QUILL_DEMO_PAGE=settings` (opens Settings) or `=no-list` (hides the chat
//! list); a narrow `QUILL_DEMO_WINDOW_SIZE` shows one column.

use crate::ui::screenshot_demo::{DemoSpec, register_demos};
use crate::ui::*;
use gpui_kit::{Context, Window};
use quill::telegram::envelope::ConnectionState;

register_demos![
    // Captured after the start's quiet, when the pill has slid in.
    DemoSpec::chat_list("ready-connection")
        .setup(QuillApp::demo_ready_connection)
        .timing(4500, 6500),
];

impl QuillApp {
    fn demo_ready_connection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.demo_ready_chats(window, cx);
        let var = |name: &str| std::env::var(name).unwrap_or_default();
        if var("QUILL_DEMO_LAYOUT") == "floating" {
            self.set_floating_layout(true, cx);
        }
        self.set_appearance(cx, |a| {
            if var("QUILL_DEMO_GLASS") == "on" {
                a.material = quill::glass::Material::Glass;
                a.glassiness = quill::glass::GlassCoverage::Notch(quill::glass::Glassiness::Full);
            }
            if var("QUILL_DEMO_DENSITY") == "compact" {
                a.density = quill::density::Density::Compact;
            }
            if var("QUILL_DEMO_FOLDER_RAIL") == "left" {
                a.folder_tabs_view = quill::folder_icons::FolderTabsView::Left;
            }
        });
        match var("QUILL_DEMO_PAGE").as_str() {
            "settings" => self.open_settings(None, cx),
            // Set, not toggled: nothing is saved.
            "no-list" => {
                self.frame.sidebar = crate::ui::sidebar_reveal::SidebarReveal::new(
                    true,
                    quill::clock::Instant::now(),
                );
            }
            _ => {}
        }
        if let Some(session) = self.demo_session.as_mut() {
            session.connection = match var("QUILL_DEMO_CONNECTION").as_str() {
                "offline" => ConnectionState::WaitingForNetwork,
                "connecting" => ConnectionState::Connecting,
                _ => ConnectionState::ConnectingToProxy,
            };
        }
    }
}
