# Notification windows are placed in their own zoomed points

Issue #1734: on Windows with the interface scale at 110% on a 200% monitor,
every corner but the top left ran off the screen. macOS and X11 had the
same fault at any interface scale other than 100%.

A window's content is zoomed by the interface scale (`ui::interface_zoom`),
so the window is that much bigger than its 320×80 points and its own scale
is the display's scale times the interface scale. The display's usable area
is not zoomed. The old code measured the stack in the display's units and
then, on Windows and X11, multiplied by the window's scale, so every
distance from the screen's origin grew by the interface scale. macOS did not
multiply, and did not count the zoomed window size.

- `notify::custom::scaled_bounds` lays the stack out in the window's points
  and returns position and size in the display's units. Gaps and stack grow
  with the interface scale; at 100% nothing differs from before.
- Each platform sets size with position, because a new interface scale does
  not resize an open window. `apply_appearance` puts the windows back in
  place when the interface scale changes, since their clock may be stopped.
- A window that would reach past the usable area is moved back inside it,
  so a stack taller than the screen piles up at its far end (tdesktop lets
  it run off).

Windows works in device pixels (`device_rect`), with the monitor's scale
from `GetDpiForMonitor`, not from the window, which may still be on another
monitor or not yet know a new scale. Windows keeps invisible borders around
a window; `frame_rect` adds them. Only the visible part is kept inside the
usable area, so the visible gap to either side of the screen is Telegram
Desktop's 6 points times the scale. Before, the visible part was shifted
right by the border's width. The move runs after the current update, so GPUI
hears the resize and scale changes it causes, and is made twice, because
`WM_DPICHANGED` moves a window that arrives on a monitor with another scale.

macOS reads the window's screen before `setContentSize:`, then calls
`setFrameTopLeftPoint:`. X11 converts with the window's scale divided by the
interface scale.

## Video Picture-in-Picture

Its arithmetic is in the display's logical pixels, and the same interface
scale crept in at four places, on macOS too:

- Windows and X11 divided the window's frame, pointer and moves by the
  zoomed window scale (`pip::place::screen_scale`).
- The pointer position used on Windows and macOS added zoomed points to an
  origin on the screen.
- The resize edges compared a zoomed pointer with a frame on the screen.
- A size asked of GPUI (`resize`, `window_min_size`) is multiplied by the
  interface scale, so it is divided by it first.

X11's usable area is the whole X screen, as GPUI reports it: panels are not
subtracted.
