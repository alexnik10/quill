//! Windows: the app icon on the Quill windows' class and on every open
//! Quill window (`WM_SETICON`), which the taskbar and Alt-Tab show.
#![deny(clippy::indexing_slicing)]

use windows::Win32::Foundation::E_INVALIDARG;
use windows::Win32::UI::WindowsAndMessaging::{CreateIcon, HICON};

/// Largest icon side accepted when building a Win32 `HICON`.
const MAX_ICON_SIDE: u32 = 1024;

/// Build an `HICON` from straight RGBA: BGRA XOR bits (32 bpp keeps the
/// per-pixel alpha) with an all-opaque AND mask. The caller owns the icon
/// and destroys it with `DestroyIcon`.
pub(crate) fn icon_from_rgba(rgba: &[u8], width: u32, height: u32) -> windows::core::Result<HICON> {
    let expected = (width > 0 && height > 0 && width <= MAX_ICON_SIDE && height <= MAX_ICON_SIDE)
        .then(|| {
            (width as usize)
                .checked_mul(height as usize)
                .and_then(|pixels| pixels.checked_mul(4))
        })
        .flatten();
    if expected != Some(rgba.len()) {
        return Err(windows::core::Error::from(E_INVALIDARG));
    }
    let mut bgra = rgba.to_vec();
    for px in bgra.as_chunks_mut::<4>().0.iter_mut() {
        px.swap(0, 2);
    }
    let and_mask = vec![0u8; (width.div_ceil(16) * 2 * height) as usize];
    // SAFETY: `width` and `height` are nonzero and bounded, `bgra` has
    // `width * height * 4` bytes, and `and_mask` has the exact row-aligned
    // monochrome bitmask size; both buffers outlive the call.
    unsafe {
        CreateIcon(
            None,
            width as i32,
            height as i32,
            1,
            32,
            and_mask.as_ptr(),
            bgra.as_ptr(),
        )
    }
}

#[cfg(feature = "ui")]
pub(super) use shown::apply;

#[cfg(feature = "ui")]
mod shown {
    use super::super::Artwork;
    use super::icon_from_rgba;
    use std::cell::Cell;
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, EnumThreadWindows, GCLP_HICON, GCLP_HICONSM, GetClassLongPtrW, GetClassNameW,
        GetSystemMetrics, HICON, ICON_BIG, ICON_SMALL, SM_CXICON, SM_CXSMICON, SendMessageW,
        SetClassLongPtrW, WM_SETICON,
    };

    /// GPUI's window class (`gpui_platform_windows` `WINDOW_CLASS_NAME`): the
    /// windows whose icon is Quill's. Others on the UI thread (the tray's
    /// hidden window) keep theirs.
    const QUILL_WINDOW_CLASS: &str = "Zed::Window";

    /// What the windows show besides the class's own icon.
    #[derive(Clone, Copy)]
    enum Shown {
        /// The class's icon from the executable: nothing of ours to free.
        Built,
        /// Icons made here, owned until the next change replaces them.
        Made { big: HICON, small: HICON },
    }

    thread_local! {
        static SHOWN: Cell<Shown> = const { Cell::new(Shown::Built) };
        /// The class icon GPUI registered (the executable's, `LR_SHARED`:
        /// never destroyed), read while it is still on the class.
        static BUILT_ICON: Cell<isize> = const { Cell::new(0) };
    }

    /// The top-level windows of this (the UI) thread with GPUI's class.
    fn quill_windows() -> Vec<HWND> {
        unsafe extern "system" fn each(hwnd: HWND, found: LPARAM) -> windows::core::BOOL {
            let mut name = [0u16; 32];
            // SAFETY: `hwnd` is a live window handed over by the enumeration.
            let len = unsafe { GetClassNameW(hwnd, &mut name) };
            let len = usize::try_from(len).unwrap_or(0);
            if name
                .get(..len)
                .is_some_and(|name| String::from_utf16_lossy(name) == QUILL_WINDOW_CLASS)
            {
                // SAFETY: `found` is the `Vec` borrowed for the enumeration
                // below, which runs this callback synchronously.
                let found = unsafe { &mut *(found.0 as *mut Vec<HWND>) };
                found.push(hwnd);
            }
            true.into()
        }
        let mut found: Vec<HWND> = Vec::new();
        // SAFETY: GetCurrentThreadId has no preconditions.
        let thread = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        // SAFETY: the callback only runs during this call, while `found`
        // is alive and not otherwise borrowed.
        let _ = unsafe {
            EnumThreadWindows(
                thread,
                Some(each),
                LPARAM(&mut found as *mut Vec<HWND> as isize),
            )
        };
        found
    }

    /// `artwork` at a system icon size (`SM_CXICON` or `SM_CXSMICON`).
    fn made(artwork: &Artwork, side: i32) -> Option<HICON> {
        let side = u32::try_from(side).ok().filter(|side| *side > 0)?;
        let rgba = artwork.rgba(side)?;
        icon_from_rgba(rgba.as_raw(), side, side).ok()
    }

    /// Show `artwork` on the Quill windows. False when there is no Quill
    /// window yet or the icon could not be made.
    pub(in crate::app_icon) fn apply(artwork: &Artwork) -> bool {
        if artwork.is_built_in_icon() && matches!(SHOWN.get(), Shown::Built) {
            return true;
        }
        let windows = quill_windows();
        let Some(&first) = windows.first() else {
            return false;
        };
        // SAFETY: `first` is a live window of this thread.
        let class_icon = unsafe { GetClassLongPtrW(first, GCLP_HICON) } as isize;
        if matches!(SHOWN.get(), Shown::Built) {
            BUILT_ICON.set(class_icon);
        }
        let next = match artwork.is_built_in_icon() {
            true => Shown::Built,
            false => {
                // SAFETY: plain system metric reads.
                let (big_side, small_side) = unsafe {
                    (
                        GetSystemMetrics(SM_CXICON).clamp(64, 256),
                        GetSystemMetrics(SM_CXSMICON).clamp(16, 128),
                    )
                };
                let (Some(big), Some(small)) = (made(artwork, big_side), made(artwork, small_side))
                else {
                    return false;
                };
                Shown::Made { big, small }
            }
        };
        let (class_big, class_small, window_big, window_small) = match next {
            Shown::Built => (BUILT_ICON.get(), 0, 0, 0),
            Shown::Made { big, small } => (
                big.0 as isize,
                small.0 as isize,
                big.0 as isize,
                small.0 as isize,
            ),
        };
        // SAFETY: `first` is a live window of GPUI's class; the class keeps
        // the handles, which stay alive until the next change replaces them.
        unsafe {
            SetClassLongPtrW(first, GCLP_HICON, class_big);
            SetClassLongPtrW(first, GCLP_HICONSM, class_small);
        }
        for hwnd in windows {
            // SAFETY: a live window of this thread; a null icon drops the
            // window's own icon, so it shows the class's again.
            unsafe {
                SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(ICON_BIG as usize)),
                    Some(LPARAM(window_big)),
                );
                SendMessageW(
                    hwnd,
                    WM_SETICON,
                    Some(WPARAM(ICON_SMALL as usize)),
                    Some(LPARAM(window_small)),
                );
            }
        }
        // Nothing points at the previous icons any more: free them.
        if let Shown::Made { big, small } = SHOWN.replace(next) {
            // SAFETY: made here, and replaced on the class and every window
            // above.
            unsafe {
                let _ = DestroyIcon(big);
                let _ = DestroyIcon(small);
            }
        }
        true
    }
}
