# The connection state moves nothing and covers no message (#1746)

**Source:** tdesktop `window/window_connecting_widget.cpp`,
`dialogs/dialogs_widget.cpp` (`setupConnectingWidget`),
`history/view/history_view_top_bar_widget.cpp` (`updateConnectingState`,
`paintConnectingState`).

The strip under the title bar pushed the whole window down for every short
reconnect. It is replaced by two things that share one state and one delay
(`Outage`, `src/ui/connection_pill.rs`):

- **The pill**, over the foot of the chat list (or the forum topics when
  they are at the lower left) and the sign-in pages. It is not part of the
  layout. It leaves room for a row's unread badge.
- **The chat header's status line**, where an open conversation is at the
  lower left (one column, or the list hidden). A pill there lay on the newest
  message. A chat with no status line gets one for as long as it lasts: the
  two lines centre on the title's place, so the title rises a little and
  the header keeps its height.

**Nothing is drawn over Settings**, in any width: there is no free place at
the foot of its list. tdesktop opens Settings as a layer above the window
(`MainWindow::showSettings` → `showSpecialLayer`), and the connection widget
belongs to the chat list below it. The pill goes at once, and is back at once
when Settings closes if the connection is still lost.

Both show after 1 s without a connection (`kConnectingStateDelay`), and not
in the first 3 s after start (`kIgnoreStartConnectingFor`). An account
switch starts the wait over.

Unlike tdesktop:

- tdesktop's header also says it in wide layouts. Quill does not, because
  the pill already does.
- The header status has no delay of its own in tdesktop. Here it waits with
  the pill.
- The pill's text is read without hovering, carries the "Proxy settings"
  link, and goes once connected even with a proxy on. The header status has
  no link: it is on the pill, on the chat list, and in Settings.
- Behind another app no animation tick comes, so the pill snaps into place
  there.
