## Trackpad swipes over the history, chat list and forum column (2026-12-13)

tdesktop's two-finger swipes that Quill lacked. The quick action on a chat row, the pull to the next channel and the media viewer's swipes existed already ([codex-chatlist-swipe-stories](codex-chatlist-swipe-stories.md)).

| Where | Fingers left | Fingers right |
| --- | --- | --- |
| History | The message slides and is replied to; where it cannot be replied to in place, the "reply in another chat" chooser opens | Back: from a thread to where it was opened, from a topic to the topics (in a narrow chat window of a forum too), otherwise to the chat list |
| Chat list | Next folder | Previous folder; on the first tab, the main menu; in the archive, a community or the unread filter, out of it |
| Forum topics in place of the list | - | Back to the chats |

- **Rules** (`ui/controls/swipe_handler.cpp`, core in `src/section_swipe.rs`): phased precise scrolls only, deltas scaled by 0.2, threshold 50. A message needs about 250 px of raw travel, an arrow 0.35 of that. The first sideways event names the direction and its travel is dropped; then the gesture locks horizontal or vertical by a margin of 1. An arrow's range slides with the pull, so backing off cancels from any point. The action runs on release past the threshold, and the pull springs back over `min(1, ratio) * 150 ms`.
- **Locking**: fingers that turn back before the gesture locks ask what the other direction would do (nothing there leaves the gesture to the list), so jitter never locks a swipe backwards. The event that locks is the pull's first: it is consumed, drawn, and may pass the threshold (haptic, arrow range) at once. A sliding message never goes past its place.
- **Momentum**: Windows sends an end when the fingers lift, then phaseless moves, then a second end. The moves after a swipe are swallowed until they pause for 300 ms, so the list does not drift. A purely vertical scroll (a smooth-scrolling mouse) is the list's even then, and does not keep that window open.
- **Cancel**: a cancelled gesture, the pointer leaving the surface, or the window losing focus springs the pull back and runs nothing; a window without the focus does not swipe (its list scrolls). macOS reports the system taking a gesture (pinch, Mission Control, Cmd+Tab) as `NSEventPhase::Cancelled`; the vendored `gpui-pre-macos` now passes it on as `TouchPhase::Cancelled` instead of a move (`third_party/gpui-pre-macos/QUILL-CHANGES.md`). The row swipe takes it as before (runs nothing); the pull to the next channel springs back without opening the next chat. A pull held while the fingers rest still runs on the late end.
- **On release** the target is checked again: a reply needs its chat still open and its message still shown and not deleted; a folder change needs the folder to exist and the list to still show the plain chats tab. "Reply in another chat" is offered only where TDLib's `can_be_replied_in_another_chat` allows it, when known (as in the message menu).
- **Linux**: Wayland and X11 report every scroll without phases (`TouchPhase::Moved`), so no gesture ever begins and the swipes are a no-op there; the list scrolls as before.
- **Folders against the quick action** (`dialogs_widget.cpp`): folders change only while "Chat list quick action" is "Change folder" (the stored value stays `disabled`). With an action set, the left swipe belongs to the row.
- **UI glue** (`src/ui/section_swipe_ui.rs`): one capture-phase wheel listener per surface, over its hitbox. The history's state lives in `ChatUi`, so another chat starts with none; the list and the forum column each have their own in `ChatListUi`, since both can be on screen. The lock drops all of them.
- **Left alone**: the stories strip and an expanded similar-channels strip scroll sideways themselves.
- **Deviations**: a reply icon shows in the gap the message leaves; a reply by swipe never quotes selected text; haptics are macOS only. As with the row swipe, GPUI does not report "natural scrolling", so with it off the directions are mirrored.

Tests: `section_swipe` (pure) and `section_swipe_ui_tests.rs` (demo app, scripted wheel events).
