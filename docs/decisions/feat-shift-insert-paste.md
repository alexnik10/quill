# Shift+Insert pastes on Windows and Linux

Many Windows and Linux users paste with Shift+Insert. The input engine now
binds it to the same `Paste` action as Ctrl+V, so every text field takes it,
and in the composer it attaches clipboard images and copied files too. macOS
is unchanged.

Ctrl+Insert (copy) and Shift+Delete (cut), the other two chords of that older
set, are not bound here.

The agent driver already refuses `shift-insert` as a paste chord
(`src/agent/ui_driver/keys.rs`).
