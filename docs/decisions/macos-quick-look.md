# macOS Quick Look file previews

Branch `feat/macos-quick-look`. Adds native macOS Quick Look previews using GPUI `0.3.16`'s `Window::can_preview_files(&self) -> bool` and `Window::preview_file(&self, path: &Path, toggle_action: &dyn Action)`.

## Decisions

- **Single guarded doorway (`QuillApp::preview_file`).** All Quick Look triggers route through `QuillApp::preview_downloaded_file`, `QuillApp::viewer_quick_look`, or `QuillApp::preview_send_card_item`, which all call `QuillApp::preview_file` in `src/ui/os_open.rs`. That method checks `refused_while_locked()`, `guard::refuse_outside_if_injecting(...)`, `window.can_preview_files()`, and verifies an existing regular file (`path.is_file()`) before invoking `window.preview_file`. `clippy.toml` disallows direct calls to `gpui_kit::Window::preview_file` elsewhere, and `scripts/lock-surfaces.txt` records `src/ui/os_open.rs::preview_file` as a lock-checked surface.
- **Platform gating.** Every Quick Look button, link, and context menu item checks `window.can_preview_files()` so platforms without native Quick Look support show no dead controls.
- **Protected content.** Chats with protected content suppress Quick Look in chat document chips, message context menus (`can_save`), Shared Media `Files` rows and context menus, and the media viewer (`!protected`).
- **`Space` toggle in Media Viewer.** `ViewerQuickLook` in `src/ui/actions.rs` is bound to `space` at the end of both `default_bindings()` and `apply_custom_bindings()` so `dispatch_tree.bindings_for_action(&ViewerQuickLook, &window.context_stack())` resolves `"space"` as the panel's dismiss keystroke (overriding unfocused root bindings such as `StoryTogglePause`). In `viewer_actions` (`src/ui/window_actions.rs`), `ViewerQuickLook` delegates to `app.viewer_quick_look(window, cx)` and returns `false` (`cx.propagate()`) whenever the viewer is not displaying a local, non-video, non-protected `FileCard`, letting Space continue to drive video play/pause, story pause, text input, and normal keystrokes everywhere else.
- **Send Card tiles.** File rows in the Send Card (`send_card_file_row`) render an inline Quick Look button; photo/video/video-note media tiles (`send_card_tile`) expose Quick Look through their context menu so the tile button model (`TileAction`) stays unchanged.
- **Message menu order.** `MediaAction::QuickLook` sits right before `ShowInFolder` for local savable document messages. `order::COPY_TEXT..=order::COPY_POST_LINK` shifted from `45..=50` to `46..=51` to keep the static `MEDIA + MEDIA_SLOTS <= COPY_TEXT` invariant intact.

## Out of scope / Follow-up

- `Space` to preview directly from Shared Media rows or Downloads rows without opening the Media Viewer.
- Automated tests verify Quick Look requests and dismiss keystrokes via GPUI's `VisualTestContext::previewed_file()`, and offline `demo-capture` verifies the rendered controls visually; native macOS `QLPreviewPanel` presentation itself relies on `gpui-pre-macos`.
