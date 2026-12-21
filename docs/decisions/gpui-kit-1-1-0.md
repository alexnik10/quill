# gpui-kit 1.1.0

`gpui-kit`, `gpui-base`, and `gpui-component` move from `=1.0.0` to `=1.1.0`.
The underlying standalone `gpui` 0.3.0 family (`gpui`,
`gpui_platform_{apple,macos,linux,windows,web}`, and
`gpui_renderer_{wgpu,d3d11}`) stays at `0.3.0` — `gpui-kit 1.1.0` pins the
exact same `0.3.0` crates, so only `third_party/gpui-base` and
`third_party/gpui-component` are re-vendored.

`src/pins.rs` records `GPUI_KIT_VERSION = "1.1.0"`, and
`.claude/skills/gpui-kit` is refreshed from tag `v1.1.0` (`SKILL.md`,
`references/coding-guides.md`, `references/gpui/layout-style.md`).

## What tdesktop does

Nothing relevant for the dependency bump itself (`docs/dependency-updates.md`).
Folder-tab drag-to-reorder on the main folder strip follows tdesktop's
`FiltersMenu` / TDLib `reorderChatFolders` rules: non-Premium accounts keep
`All` pinned at position `0`, Premium accounts may move `All` among custom
folders (`main_chat_list_position`), and synthetic tabs (`Newsfeed`, `Unread`,
`Archived`) cannot be moved or corrupt folder order.

## What changed

### Vendored crates

Each re-vendored crate has two commits: "Vendor the unmodified … registry copy
of …" (the crates.io `1.1.0` tarball without `.cargo-ok`,
`.cargo_vcs_info.json`, `Cargo.lock`, and `Cargo.toml.orig`), then "Reapply
Quill's patch to …".

| Crate | Pristine SHA | Disposition | What changed |
|---|---|---|---|
| `gpui-base` 1.1.0 | `2ec7603d5` | All 25 patch groups rebased; none dropped | Keeps `Content::Bidi` alongside upstream #4792 `BidiCaretMap` on `Content::Text`; adopts `ashpd = "0.14"` (leaving only `gpui_platform_linux 0.3.0` on `ashpd 0.13.13` in `Cargo.lock`) with FreeBSD `cfg`; omits #4920 incremental wrap (staying on `row_wrap.rs` / `on_layout_changed`, matching #4348); fixes upstream #4889/#4896 shortcut display order so `ctrl-insert`/`shift-insert` register before `ctrl-c`/`ctrl-v`; rebases PR #1671 direct right-press and removes `is_in_deferred_context`. |
| `gpui-component` 1.1.0 | `cfc626e87` | All 15 patch groups rebased; none dropped | Preserves `TabBar` sliding indicator jump counter, `glass_selection`, `bar_radius`, `external_indicator`, and `pill_parts` alongside upstream #4796 (`on_reorder`), #4895 (`menu_when_overflowing`), and #4924 (`Tab::caller_corners`); merges #4837 `MessageScroller` bottom fade and #4797 `WindowStateHost` `entity_id()` release guard with Quill's GPU-reset re-filing; adapts `Kbd::text(os)` (#4781) and wires #4908 `set_opens_on_checked_item(false)` into `MenuBarStage::expand` and `wire_submenu`; rebases PRs #1665, #1670, and #1671. |

### Breaking changes and behavior changes adopted in Quill

- **Dialog and overlay z-order (#4722, #4824):** `gpui-base 1.1.0` moves
  stacked dialogs to `(layer + 1) * 1000 + 10` (`1010`, `2010`, ...) and moves
  notifications and tooltips to `TOP_PRIORITY` / `TOP_PRIORITY + 1`. Quill
  dialog-hosted deferred layers (`src/ui/group_edit_box/title_emoji.rs`,
  `src/ui/peer_qr/panels.rs`, `src/ui/send_card/dialog.rs`, and
  `src/ui/emoji_bar.rs`) now resolve their deferred priority during layout via
  `src/ui/layer_defer.rs` (`deferred_in_layer` / `deferred_in_layer_or` over
  `gpui_base::layer_priority`), keeping them above their owning dialog and
  below any dialog stacked above it. `src/ui/agent_takeover.rs` raises
  `TAKEOVER_PRIORITY` to `gpui_base::TOP_PRIORITY + 2`.
- **Confirmation `AlertDialog` Enter behavior (#4554, #4854, #4864):** Adopted
  `gpui-kit 1.1.0`'s safer behavior where plain `Enter` activates the initially
  focused Cancel button rather than firing `on_ok` immediately. Updated the six
  confirmation tests in `src/ui/gift_delete_tests.rs` and
  `src/ui/export_quit_tests.rs` to move focus with `Tab` and deliver full
  key-down + key-up `Enter` activation, and added explicit tests asserting that
  plain `Enter` cancels cleanly. Also updated
  `src/ui/payments/card_form_view.rs` (`payment-card-country`) to handle
  unmodified `Enter` directly in `on_key_down` alongside `Space`, since
  `DialogContent` now unbinds `Enter` from the host's `Confirm` action.
- **DatePicker accessibility labels (#4786):** Added localized
  `.accessibility_label(...)` calls to all 8 `DatePicker::new` sites
  (`scheduled.rs`, `composer_date.rs`, `business/messages.rs`,
  `invite_link_box/custom.rs`, `polls/poll_deadline.rs`,
  `suggested_posts_boxes.rs`, `group_moderation/mod.rs`, and
  `dialogs/group_call_create.rs`), with snapshot verification in
  `src/ui/composer_date_tests.rs`.
- **Kit locales (#4783, #4868, #4928, #4932):** Wired `ar`, `da`, `es`, `fr`,
  `ko`, and `uk` in `src/ui/language_ui.rs::kit_locale` alongside existing
  `zh-CN`/`zh-TW`/`zh-HK`/`ru`/`it`/`ja`/`pt-BR` mappings, with unit test
  coverage in `src/ui/language_ui_tests.rs`.
- **Main folder strip drag-to-reorder (#4796):** Wired `TabBar::on_reorder` on
  `src/ui/folder_tabs.rs::folder_tab_bar` (Commit 6), enforcing non-Premium
  `All` pinning at index `0`, Premium `All` repositioning via
  `main_chat_list_position`, and protection for fixed synthetic tabs.

### Looked at, not adopted in this bump

- **Incremental wrap (#4920):** Omitted in `third_party/gpui-base` (same
  rationale as #4348: Quill's `row_wrap.rs` and `on_layout_changed` cover
  long-line wrapping and bidi paragraphs).
- **`Input` plain-input feature split (#4799):** Quill's composer depends on
  `gpui-base`'s `InputState` formatting spans and `gpui-component`'s `syntect`
  highlighting; keeping the existing feature set avoids churn.

## How verified

Host: macOS (`aarch64-apple-darwin`).

- `cargo fmt --all -- --check`: clean.
- `cargo check --workspace --all-targets --features demo-capture --locked`:
  clean (0 errors; only the two pre-existing macOS `dead_code` warnings on
  `src/ui/link_inbox.rs`).
- `cargo test -p gpui-base --features test-support --lib --locked`: 2,304
  passed, 0 failed, 1 ignored (including `text_spans`, `number_input`,
  `text_boundary`, `row_wrap`, and `text_selection`).
- `cargo test --features demo-capture --locked --bin quill`: 4,556 passed +
  `card_form_tests` 11/11 passed after fixing `payment-card-country` Enter
  activation in `src/ui/payments/card_form_view.rs` (including `layer_defer`,
  `gift_delete`, `export_quit`, `language_ui`, `composer_date`,
  `folder_tabs_drag`, `menu_bar`, `window_frame`, and `menu_switch`).
- All guard scripts: `check-implicit-state.py`, `check-stage-enums.py`,
  `check-request-match.py`, `check-owned-timers.py`,
  `check-refcell-borrows.py`, `check-screen-state.py`,
  `check-window-scope.py`, `check-layout-style.py`, `check-click-through.py`,
  `check-window-root.py`, `check-dialog-answers.py`,
  `check-drained-notes.py`, `check-submit-settle.py`, `check-lang.py`,
  `check-file-size.sh`, `check-app-name.sh`, `check-hotspots.sh`: pass.
- `python3 -m unittest discover -s scripts -p 'test_deps_watch.py'`: 17 passed.
- `bash scripts/third-party-licenses.sh`: regenerated `THIRD_PARTY_LICENSES.md`.
- Visual check (`--screenshot-demo`, Metal renderer, `1200x800`, saved to
  scratch and never committed): `ready-folder-tabs` (Classic/Floating ×
  Light/Dark + mid-drag capture showing `TabBar::on_reorder` ghost & 2px
  insertion line), `ready-glass` (Glass on/off dark), `ready-muted-indicators`
  (Light/Dark badge contrast), `ready-item-menus` (Light/Dark/Floating open
  menus + 1px separators and concentric row radius), `ready-send-card` (open
  dialog-hosted emoji panel painting above the dialog), and `ready-peer-qr`.
- Full local `gate.sh` (`cargo clippy` + `--no-default-features` core suite +
  Linux/Windows cross-checks) deferred on the host due to active parallel
  `xcodebuild` runs on this Mac; verified by GitHub Actions CI on the PR.
