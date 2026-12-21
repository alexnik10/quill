//! Folder tabs: the strip above the chat list and the column on its left
//! ("Tabs on the left", tdesktop `window/window_filters_menu.cpp`), with the
//! "Tabs appearance" choice (text, icons, both).
#![deny(clippy::indexing_slicing)]

use super::app::{ChatListFilter, QuillApp};
use super::chat_theme::{accent, accent_strong, text_on_fill};
use super::folder_extras::FolderTabTarget;
use super::folder_glyphs::folder_glyph;
use super::folder_tabs_drag::{folder_tab_drag, slot_can_reorder};
use super::folder_tabs_fit::{FadeEdges, RevealKey, fade_edges, needs_reveal};
use super::pressable::PressableDiv;
use gpui_kit::assets::IconName;
use gpui_kit::component::button::*;
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::component::*;
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use quill::folder_icons::{FolderTabsMode, FolderTabsView};
use quill::lang::{keys, tr};
use quill::state::FolderBadge;

/// Column width (tdesktop `windowFiltersWidth` is 72px; the topic column
/// uses 68px with the same name width).
pub(super) const RAIL_WIDTH: f32 = 68.;
/// Narrower column when only icons show.
pub(super) const RAIL_WIDTH_ICONS: f32 = 52.;
const RAIL_NAME_WIDTH: f32 = 54.;

/// What a slot selects. The order of the slots is the order of the tabs:
/// the folders with All at its position among them (Premium can move it),
/// then the Unread and Archived category filters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FolderSlotKind {
    All,
    Newsfeed,
    Folder(i32),
    Unread,
    Archived,
}

pub(super) struct FolderSlot {
    pub kind: FolderSlotKind,
    pub name: String,
    pub glyph: IconName,
    /// Unread chats in this folder (tdesktop `setUnreadCount`).
    pub badge: Option<FolderBadge>,
}

/// The slots for a folder list `(id, name, icon name)` with All at
/// `main_position` among the folders (clamped to the end).
pub(super) fn build_slots(
    folders: &[(i32, String, String)],
    main_position: usize,
) -> Vec<FolderSlot> {
    let mut slots: Vec<FolderSlot> = folders
        .iter()
        .map(|(id, name, icon)| FolderSlot {
            kind: FolderSlotKind::Folder(*id),
            name: name.clone(),
            glyph: folder_glyph(icon),
            badge: None,
        })
        .collect();
    slots.insert(
        main_position.min(slots.len()),
        FolderSlot {
            kind: FolderSlotKind::All,
            name: tr(keys::FILTERS_ALL_SHORT).into(),
            glyph: folder_glyph(tr(keys::FILTERS_ALL_SHORT)),
            badge: None,
        },
    );
    slots.push(FolderSlot {
        kind: FolderSlotKind::Unread,
        name: tr(keys::FILTERS_NAME_UNREAD).into(),
        glyph: folder_glyph(tr(keys::FILTERS_NAME_UNREAD)),
        badge: None,
    });
    slots.push(FolderSlot {
        kind: FolderSlotKind::Archived,
        name: tr(keys::FILTERS_TYPE_NO_ARCHIVED).into(),
        glyph: IconName::Archive,
        badge: None,
    });
    slots
}

/// Which slot is selected for the current filter and folder tab.
pub(super) fn selected_slot(
    slots: &[FolderSlot],
    filter: ChatListFilter,
    folder_tab: Option<i32>,
) -> usize {
    let wanted = match (filter, folder_tab) {
        (ChatListFilter::Unread, _) => FolderSlotKind::Unread,
        (ChatListFilter::Archived, _) => FolderSlotKind::Archived,
        (_, Some(id)) => FolderSlotKind::Folder(id),
        _ => FolderSlotKind::All,
    };
    slots.iter().position(|s| s.kind == wanted).unwrap_or(0)
}

/// The unread-chats counter on a folder tab: accent when something unmuted
/// is unread, muted gray when every counted chat is muted. On the solid
/// accent pill of the selected tab it inverts, or it would vanish into it.
fn folder_badge_pill(badge: FolderBadge, on_accent: bool, cx: &App) -> AnyElement {
    let (bg, fg) = match (on_accent, badge.muted) {
        (true, _) => (Hsla::from(text_on_fill()), Hsla::from(accent_strong())),
        (false, true) => (
            cx.theme().muted_foreground.opacity(0.55),
            Hsla::from(text_on_fill()),
        ),
        (false, false) => (Hsla::from(accent_strong()), Hsla::from(text_on_fill())),
    };
    let label = if badge.count > 999 {
        format!("{}K", badge.count / 1000)
    } else {
        badge.count.to_string()
    };
    div()
        .id(("folder-badge", badge.count as usize))
        .flex_none()
        .h(px(16.))
        .min_w(px(16.))
        .px(px(4.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(bg)
        .text_color(fg)
        .text_size(px(10.))
        .font_semibold()
        .child(label)
        .into_any_element()
}

/// One folder tab. The kit draws an icon tab as the icon alone and names
/// it by its label in the overflow menu, so icons-only tabs keep the folder
/// name as their label. Icon plus text puts the icon in the tab's prefix
/// instead.
fn folder_tab(
    slot: &FolderSlot,
    on_accent: bool,
    show_icon: bool,
    show_text: bool,
    premium: bool,
    weak: &WeakEntity<QuillApp>,
    cx: &App,
) -> Tab {
    let mut tab = Tab::new().label(slot.name.clone());
    tab = match (show_icon, show_text) {
        (true, false) => tab.icon(slot.glyph).aria_label(slot.name.clone()),
        // The icon takes the label's colour: on the accent pill a muted
        // grey would not show.
        (true, true) => tab.prefix(Icon::new(slot.glyph).size(px(14.)).map(
            |icon| match on_accent {
                true => icon.text_color(text_on_fill()),
                false => icon.text_color(cx.theme().muted_foreground),
            },
        )),
        _ => tab,
    };
    if let Some(badge) = slot.badge {
        tab = tab.suffix(folder_badge_pill(badge, on_accent, cx));
    }
    // Right-click: Edit / Mark as read / Remove (the All tab:
    // Mark all as read / Edit folders; Newsfeed: Hide Newsfeed).
    let menu_target = match slot.kind {
        FolderSlotKind::All => Some(FolderTabTarget::All),
        FolderSlotKind::Newsfeed => Some(FolderTabTarget::Newsfeed),
        FolderSlotKind::Folder(id) => Some(FolderTabTarget::Folder(id)),
        FolderSlotKind::Unread | FolderSlotKind::Archived => None,
    };
    if let Some(target) = menu_target {
        let menu_weak = weak.clone();
        tab = tab.on_mouse_down(MouseButton::Right, move |event, _, cx| {
            let position = event.position;
            let _ = menu_weak.update(cx, |this, cx| {
                this.open_folder_tab_menu(target, position, cx)
            });
        });
    }
    tab.reorderable(slot_can_reorder(slot.kind, premium))
}

/// The fade over an edge of the strip that hides tabs.
fn folder_tabs_fade(start: bool, width: f32, color: Hsla) -> Div {
    let (from, to) = (color, color.opacity(0.));
    let (left, right) = if start { (from, to) } else { (to, from) };
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .w(px(width))
        .when(start, |this| this.left_0())
        .when(!start, |this| this.right_0())
        .bg(linear_gradient(
            90.,
            linear_color_stop(left, 0.),
            linear_color_stop(right, 1.),
        ))
}

/// The chevron beside the strip: every tab in a menu, the selected one
/// checked.
#[inline(never)]
fn folder_tabs_more(
    slots: &[FolderSlot],
    selected: usize,
    weak: &WeakEntity<QuillApp>,
) -> AnyElement {
    let menu_kinds: Vec<FolderSlotKind> = slots.iter().map(|s| s.kind).collect();
    let menu_labels: Vec<SharedString> = slots
        .iter()
        .map(|s| SharedString::from(s.name.clone()))
        .collect();
    let menu_weak = weak.clone();
    Button::new("folder-tabs-more")
        .xsmall()
        .ghost()
        .dropdown_caret(true)
        .dropdown_menu(move |mut menu, _, _| {
            menu = menu.scrollable(true);
            for (ix, label) in menu_labels.iter().enumerate() {
                let weak = menu_weak.clone();
                let kind = menu_kinds.get(ix).copied();
                menu = menu.item(
                    PopupMenuItem::new(label.clone())
                        .checked(ix == selected)
                        .on_click(move |_, _, cx| {
                            if let Some(kind) = kind {
                                let _ =
                                    weak.update(cx, |this, cx| this.select_folder_slot(kind, cx));
                            }
                        }),
                );
            }
            menu
        })
        .anchor(Anchor::TopRight)
        .into_any_element()
}

/// The gear that opens Settings > Folders.
#[inline(never)]
fn folder_manage_button(weak: WeakEntity<QuillApp>) -> AnyElement {
    Button::new("folder-manage")
        .icon(IconName::Settings)
        .small()
        .tooltip(tr(keys::Q_CHATLIST_CHAT_FOLDERS))
        .accessibility_label(tr(keys::Q_CHATLIST_MANAGE_CHAT_FOLDERS))
        .ghost()
        .on_click(move |_, _, cx| {
            let _ = weak.update(cx, |this, cx| this.open_folder_manage(cx));
        })
        .into_any_element()
}

impl QuillApp {
    /// Whether the Newsfeed tab appears in the folder picker and channel
    /// News/Chats actions are shown.
    pub(in crate::ui) fn newsfeed_tab_visible(&self) -> bool {
        self.session()
            .is_some_and(|s| s.newsfeed.availability.available)
            && self.chat_prefs.show_newsfeed
    }

    pub(super) fn folder_slots(&self) -> Vec<FolderSlot> {
        let folders: Vec<(i32, String, String)> = self
            .session()
            .map(|s| {
                s.chat_list
                    .chat_folders
                    .iter()
                    .map(|f| (f.id, f.name.clone(), f.icon_name.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let main_position = self.session().map_or(0, |s| s.chat_list.main_list_position);
        let mut slots = build_slots(&folders, main_position);
        if self.newsfeed_tab_visible() {
            let insert_at = slots
                .iter()
                .position(|s| s.kind == FolderSlotKind::All)
                .map_or(0, |pos| pos.saturating_add(1));
            slots.insert(
                insert_at.min(slots.len()),
                FolderSlot {
                    kind: FolderSlotKind::Newsfeed,
                    name: tr(keys::Q_NEWSFEED_TITLE).into(),
                    glyph: IconName::Sparkles,
                    badge: None,
                },
            );
        }
        if let Some(session) = self.session() {
            let include_muted = session.settings.badge_prefs.include_muted_folders;
            for slot in &mut slots {
                let pair = match slot.kind {
                    FolderSlotKind::All => session.chat_list.unread_totals.main.chats,
                    FolderSlotKind::Folder(id) => {
                        session.chat_list.folder_unread_chats.get(&id).copied()
                    }
                    FolderSlotKind::Newsfeed
                    | FolderSlotKind::Unread
                    | FolderSlotKind::Archived => None,
                };
                slot.badge = pair.and_then(|pair| pair.folder_badge(include_muted));
            }
        }
        slots
    }

    pub(super) fn selected_folder_slot(&self, slots: &[FolderSlot]) -> usize {
        if self.newsfeed.is_open()
            && let Some(ix) = slots
                .iter()
                .position(|s| s.kind == FolderSlotKind::Newsfeed)
        {
            return ix;
        }
        selected_slot(
            slots,
            self.chat_list.view.filter(),
            self.chat_list.view.folder(),
        )
    }

    /// Whether the folders sit in a column left of the chat list.
    pub(super) fn folder_rail_active(&self) -> bool {
        self.appearance.folder_tabs_view == FolderTabsView::Left
            && self.pane_mode() == super::app::PaneMode::Ready
            // Web K hides its folder column while the list is a drawer.
            && self.list_dock_by_width() == super::shell_layout::ListDock::Beside
    }

    /// Width the column takes from the chat-list column (0 when the tabs
    /// are on top).
    pub(super) fn folder_rail_width(&self) -> f32 {
        if !self.folder_rail_active() {
            return 0.;
        }
        let (icon, text) = self
            .appearance
            .folder_tabs_mode
            .resolved(self.appearance.folder_tabs_view);
        if icon && !text {
            RAIL_WIDTH_ICONS
        } else {
            RAIL_WIDTH
        }
    }

    pub(super) fn select_folder_slot(&mut self, kind: FolderSlotKind, cx: &mut Context<Self>) {
        match kind {
            FolderSlotKind::Newsfeed => self.open_newsfeed(cx),
            FolderSlotKind::Unread => {
                self.close_newsfeed_view(cx);
                self.set_chat_list_view(ChatListFilter::Unread, self.chat_list.view.folder());
                self.notify_chat_list(cx);
            }
            FolderSlotKind::Archived => {
                self.close_newsfeed_view(cx);
                self.set_chat_list_view(ChatListFilter::Archived, None);
                self.notify_chat_list(cx);
            }
            FolderSlotKind::All => {
                self.close_newsfeed_view(cx);
                self.open_folder_tab(None, cx);
            }
            FolderSlotKind::Folder(id) => {
                self.close_newsfeed_view(cx);
                self.open_folder_tab(Some(id), cx);
            }
        }
    }

    /// kit Phase 3: folder tabs as a kit `TabBar` — `Main` plus the
    /// `updateChatFolders` folders, with the settings button as the bar's
    /// suffix and the Unread/Archived category filters as trailing tabs.
    /// Selecting a folder filters the chat list to `chatListFolder` chats
    /// and fires a single-shot `loadChats(chatListFolder)` when live
    /// (`open_folder_tab`). Slice CL2: the filters filter the loaded model,
    /// never the server query; `Archived` is global, so it leaves any
    /// folder tab. The manage entry stays always present so folders can be
    /// created even when the account has none yet. Tabs show text, icons
    /// or both per the "Tabs appearance" setting.
    ///
    /// The tab bar, the chevron menu and the gear are built in their own
    /// functions: a debug build gives every by-value builder step its own
    /// stack slot (`TabBar` is 11 KB, `Button` 7 KB), and one function
    /// building all three took 315 KB of the main thread's stack
    /// (docs/decisions/main-thread-stack.md).
    pub(super) fn folder_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let slots = self.folder_slots();
        let selected = self.selected_folder_slot(&slots);
        let scroll = self.folders.tabs_scroll.clone();
        let key = RevealKey {
            selected,
            tab_count: slots.len(),
            strip_width: f32::from(self.list_width()) as i32,
        };
        if needs_reveal(self.folders.tabs_revealed.get(), key) {
            self.folders.tabs_revealed.set(Some(key));
            scroll.scroll_to_item(selected);
        }
        let fades = fade_edges(
            f32::from(scroll.offset().x),
            f32::from(scroll.max_offset().x),
        );
        let fade_color = cx.theme().sidebar;
        // Over glass (the bar, or Floating's card: one notch) an opaque
        // fade would be a block of the list's colour: the strip only clips
        // there.
        let fades = match super::glass::draws(super::glass::GlassRole::Bar, cx) {
            true => FadeEdges::default(),
            false => fades,
        };
        let weak = cx.weak_entity();
        let use_layered_underline =
            !super::chrome::list_parts::folder_tabs_pill(self.chrome_metrics())
                && super::anim_layer::current().is_some();
        self.folders.rail_indicator.reset();
        if !use_layered_underline {
            self.folders.tabs_underline.reset();
        }
        // The strip clips at its own edge, so the chevron and the gear sit
        // beside it as flex_none siblings and can never overlap a tab. A
        // fade marks an edge that hides tabs; wheel and trackpad scroll it.
        div()
            .id("folder-tabs-row")
            .role(gpui_kit::Role::Group)
            .a11y_tag(quill::agent::ui_driver::redact::PART_FOLDERS)
            .flex()
            .items_center()
            .gap_0p5()
            .w_full()
            .min_w_0()
            .child(
                div()
                    .id("folder-tabs-strip")
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .on_scroll(cx.listener(|this, _, _, cx| this.notify_sidebar(cx)))
                    .child(self.folder_tab_bar(
                        &slots,
                        selected,
                        &scroll,
                        use_layered_underline,
                        cx,
                    ))
                    .when(use_layered_underline, |this| {
                        this.child(
                            self.folders
                                .tabs_underline
                                .painter(*cx.theme().tokens.primary),
                        )
                    })
                    .when(fades.start > 0., |this| {
                        this.child(folder_tabs_fade(true, fades.start, fade_color))
                    })
                    .when(fades.end > 0., |this| {
                        this.child(folder_tabs_fade(false, fades.end, fade_color))
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .child(folder_tabs_more(&slots, selected, &weak)),
            )
            .child(div().flex_none().child(folder_manage_button(weak)))
            .into_any_element()
    }

    /// The kit `TabBar` of the folder strip.
    #[inline(never)]
    fn folder_tab_bar(
        &self,
        slots: &[FolderSlot],
        selected: usize,
        scroll: &ScrollHandle,
        use_layered_underline: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (show_icon, show_text) = self
            .appearance
            .folder_tabs_mode
            .resolved(self.appearance.folder_tabs_view);
        let weak = cx.weak_entity();
        let premium = self.session().is_some_and(|s| s.my_is_premium());
        // The selected tab sits on a solid accent pill in Floating unless
        // the pill is glass (the kit draws a pill with the lit row's
        // `Highlight` glass).
        let accent_pill = super::chrome::list_parts::folder_tabs_pill(self.chrome_metrics())
            && !super::glass::draws(super::glass::GlassRole::Highlight, cx);
        let tabs: Vec<Tab> = slots
            .iter()
            .enumerate()
            .map(|(ix, slot)| {
                let on_accent = accent_pill && ix == selected;
                folder_tab(slot, on_accent, show_icon, show_text, premium, &weak, cx)
            })
            .collect();
        let kinds: Vec<FolderSlotKind> = slots.iter().map(|s| s.kind).collect();
        let reorder_kinds = kinds.clone();
        let reorder_weak = weak.clone();
        let tab_count = kinds.len();
        let bar = TabBar::new("folder-tabs")
            .children(tabs)
            .selected_index(selected);
        let underline = self.folders.tabs_underline.clone();
        super::chrome::list_parts::folder_tabs(bar, self.chrome_metrics())
            .with_size(self.control_size())
            .max_width(px(140.))
            .track_scroll(scroll)
            .w_full()
            .when(use_layered_underline, |bar| {
                bar.external_indicator(true)
                    .on_selected_bounds(move |ix, bounds, _window, cx| {
                        let animate =
                            !super::motion::interface_animations_off() && !cx.reduce_motion();
                        underline.record_selected(
                            ix,
                            bounds,
                            animate,
                            cx.background_executor().now(),
                        );
                    })
            })
            .on_reorder(move |from, to, _window, cx| {
                let _ = reorder_weak.update(cx, |this, cx| {
                    this.reorder_folder_slot(&reorder_kinds, from, to, cx);
                });
            })
            .on_click(move |ix, _window, cx| {
                if let Some(kind) = kinds.get(*ix).copied() {
                    let clicked = *ix;
                    let _ = weak.update(cx, |this, cx| {
                        this.folders.tabs_revealed.set(Some(RevealKey {
                            selected: clicked,
                            tab_count,
                            strip_width: f32::from(this.list_width()) as i32,
                        }));
                        this.select_folder_slot(kind, cx);
                    });
                }
            })
            .into_any_element()
    }

    /// The Left layout's column (tdesktop `FiltersMenu`): one item per
    /// slot, the folders' icon over its name, an accent bar on the active
    /// one, and the folder settings button at the foot.
    ///
    /// Built as a vertical icon-over-label list rather than a kit `TabBar`
    /// (which is horizontal), so drag-to-reorder here uses `folder_tab_drag`
    /// while the top strip uses `TabBar::on_reorder`.
    pub(super) fn folder_rail(&self, cx: &mut Context<Self>) -> AnyElement {
        let slots = self.folder_slots();
        let (show_icon, show_text) = self
            .appearance
            .folder_tabs_mode
            .resolved(self.appearance.folder_tabs_view);
        let selected = self.selected_folder_slot(&slots);
        let width = self.folder_rail_width();
        let premium = self.session().is_some_and(|s| s.my_is_premium());
        self.folders.tabs_underline.reset();
        let use_layered_indicator = super::anim_layer::current().is_some();
        if !use_layered_indicator {
            self.folders.rail_indicator.reset();
        }
        let weak = cx.weak_entity();
        let mut list = div()
            .id("folder-rail-scroll")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .on_scroll(cx.listener(|this, _, _, cx| this.notify_sidebar(cx)));
        for (ix, slot) in slots.iter().enumerate() {
            let active = ix == selected;
            let color = if active {
                Hsla::from(accent())
            } else {
                cx.theme().muted_foreground
            };
            let kind = slot.kind;
            let name = slot.name.clone();
            let menu_target = match kind {
                FolderSlotKind::All => Some(FolderTabTarget::All),
                FolderSlotKind::Newsfeed => Some(FolderTabTarget::Newsfeed),
                FolderSlotKind::Folder(id) => Some(FolderTabTarget::Folder(id)),
                FolderSlotKind::Unread | FolderSlotKind::Archived => None,
            };
            let item = div()
                .id(("folder-rail-item", ix))
                .relative()
                .flex()
                .flex_col()
                .flex_none()
                .items_center()
                .justify_center()
                .w_full()
                .py(px(8.))
                .gap(px(4.))
                .cursor_pointer()
                .pressable(cx.theme())
                .role(Role::Tab)
                .aria_selected(active)
                .aria_label(name.clone())
                .tab_index(0)
                .on_click(cx.listener(move |this, _, _, cx| this.select_folder_slot(kind, cx)))
                .when_some(menu_target, |this, target| {
                    this.on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            this.open_folder_tab_menu(target, event.position, cx);
                        }),
                    )
                })
                .when(show_icon, |this| {
                    this.child(Icon::new(slot.glyph).size(px(22.)).text_color(color))
                })
                .when(show_text, |this| {
                    this.child(
                        div()
                            .w(px(RAIL_NAME_WIDTH.min(width - 6.)))
                            .text_size(px(10.))
                            .line_height(px(12.))
                            .text_center()
                            .line_clamp(2)
                            .text_ellipsis()
                            .text_color(color)
                            .child(name),
                    )
                })
                .when_some(slot.badge, |this, badge| {
                    this.child(
                        div()
                            .absolute()
                            .top(px(2.))
                            .right(px(6.))
                            .child(folder_badge_pill(badge, false, cx)),
                    )
                })
                .when(active, |this| {
                    if use_layered_indicator {
                        let indicator = self.folders.rail_indicator.clone();
                        this.child(
                            canvas(
                                move |bounds, _window, cx| {
                                    let animate = super::motion::ui_motion_enabled(cx);
                                    indicator.record_selected(
                                        ix,
                                        bounds,
                                        animate,
                                        cx.background_executor().now(),
                                    );
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .inset_0(),
                        )
                    } else {
                        this.child(
                            div()
                                .absolute()
                                .left_0()
                                .top(px(8.))
                                .bottom(px(8.))
                                .w(px(4.))
                                .rounded_r(px(2.))
                                .bg(accent()),
                        )
                    }
                });
            list = list.child(
                folder_tab_drag(item, kind, slot.name.clone().into(), premium, &weak)
                    .test_support(),
            );
        }
        div()
            .id("folder-rail")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(width))
            .h_full()
            .min_h_0()
            .map(|this| {
                crate::ui::chrome::frames::rail_frame(
                    this,
                    &self.chrome(),
                    cx.theme(),
                    self.card_glass(cx).as_ref(),
                )
            })
            .role(Role::TabList)
            .aria_label(tr(keys::SETTINGS_SECTION_FILTERS))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(list)
                    .when(use_layered_indicator, |this| {
                        this.child(self.folders.rail_indicator.painter(Hsla::from(accent())))
                    }),
            )
            .child(
                div().flex().flex_none().justify_center().py_2().child(
                    Button::new("folder-manage")
                        .icon(IconName::Settings)
                        .small()
                        .tooltip(tr(keys::Q_CHATLIST_CHAT_FOLDERS))
                        .accessibility_label(tr(keys::Q_CHATLIST_MANAGE_CHAT_FOLDERS))
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| this.open_folder_manage(cx))),
                ),
            )
            .into_any_element()
    }

    /// "Tabs view" and "Tabs appearance" (tdesktop Settings > Folders).
    pub(super) fn folder_tabs_settings(&self, cx: &mut Context<Self>) -> AnyElement {
        use crate::ui::settings_window::rows::group;
        use gpui_kit::component::radio::{Radio, RadioGroup};
        let view = self.appearance.folder_tabs_view;
        let mode = self.appearance.folder_tabs_mode;
        let views = [
            (FolderTabsView::Left, tr(keys::FILTERS_VERTICAL)),
            (FolderTabsView::Top, tr(keys::FILTERS_HORIZONTAL)),
        ];
        let view_group =
            div().flex().flex_col().px_3().py_2().child(
                RadioGroup::vertical("folder-tabs-view")
                    .selected_index(views.iter().position(|(v, _)| *v == view))
                    .children(views.iter().map(|(v, label)| {
                        Radio::new(("folder-tabs-view", *v as usize)).label(*label)
                    }))
                    .on_click(cx.listener(move |this, &ix: &usize, _, cx| {
                        if let Some((v, _)) = views.get(ix) {
                            let v = *v;
                            this.set_appearance(cx, |a| a.folder_tabs_view = v);
                        }
                    })),
            );
        let mode_group = div().flex().flex_col().px_3().py_2().child(
            RadioGroup::vertical("folder-tabs-mode")
                .selected_index(FolderTabsMode::ALL.iter().position(|m| *m == mode))
                .children(
                    FolderTabsMode::ALL
                        .iter()
                        .map(|m| Radio::new(("folder-tabs-mode", *m as usize)).label(m.label())),
                )
                .on_click(cx.listener(|this, &ix: &usize, _, cx| {
                    if let Some(m) = FolderTabsMode::ALL.get(ix).copied() {
                        this.set_appearance(cx, |a| a.folder_tabs_mode = m);
                    }
                })),
        );
        let view_group = group(
            Some(tr(keys::FILTERS_VIEW_SUBTITLE)),
            [view_group.into_any_element()],
        );
        let mode_group = group(
            Some(tr(keys::FILTERS_TABS_SUBTITLE)),
            [mode_group.into_any_element()],
        );
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.setting_spot(&["folders.tabs_view"], view_group, cx))
            .child(self.setting_spot(&["folders.tabs_appearance"], mode_group, cx))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{FolderSlotKind, build_slots, selected_slot};
    use crate::ui::app::ChatListFilter;

    fn folders() -> Vec<(i32, String, String)> {
        vec![
            (4, "Work".into(), "Work".into()),
            (9, "News".into(), "Channels".into()),
        ]
    }

    #[test]
    fn slots_are_all_folders_unread_archived() {
        let slots = build_slots(&folders(), 0);
        let kinds: Vec<_> = slots.iter().map(|s| s.kind).collect();
        assert_eq!(
            kinds,
            vec![
                FolderSlotKind::All,
                FolderSlotKind::Folder(4),
                FolderSlotKind::Folder(9),
                FolderSlotKind::Unread,
                FolderSlotKind::Archived,
            ]
        );
        assert_eq!(slots[1].name, "Work");
    }

    #[test]
    fn selection_follows_filter_then_folder() {
        let slots = build_slots(&folders(), 0);
        assert_eq!(selected_slot(&slots, ChatListFilter::All, None), 0);
        assert_eq!(selected_slot(&slots, ChatListFilter::All, Some(9)), 2);
        assert_eq!(selected_slot(&slots, ChatListFilter::Unread, Some(9)), 3);
        assert_eq!(selected_slot(&slots, ChatListFilter::Archived, None), 4);
        // A folder that vanished falls back to All.
        assert_eq!(selected_slot(&slots, ChatListFilter::All, Some(77)), 0);
    }

    #[test]
    fn all_sits_at_the_main_list_position() {
        let kinds = |position| -> Vec<_> {
            build_slots(&folders(), position)
                .iter()
                .map(|s| s.kind)
                .collect()
        };
        assert_eq!(
            kinds(1),
            vec![
                FolderSlotKind::Folder(4),
                FolderSlotKind::All,
                FolderSlotKind::Folder(9),
                FolderSlotKind::Unread,
                FolderSlotKind::Archived,
            ]
        );
        assert_eq!(kinds(9).get(2), Some(&FolderSlotKind::All));
        let slots = build_slots(&folders(), 2);
        assert_eq!(selected_slot(&slots, ChatListFilter::All, None), 2);
    }
}

#[cfg(test)]
#[cfg(feature = "demo-capture")]
#[path = "folder_tabs_tests.rs"]
mod indicator_tests;
