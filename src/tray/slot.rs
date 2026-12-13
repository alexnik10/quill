//! Where the `tray-icon` handle (macOS and Windows) stands between syncs:
//! not made yet, failing to be made, shown, or taken down for good as
//! Quill quits. Generic over the handle so the steps are tested without a
//! real tray.

/// The tray handle's stage.
pub enum TraySlot<T> {
    /// None yet, or turned off: the next sync makes one.
    Absent,
    /// The last try failed and was logged; later tries retry quietly until
    /// one succeeds or the icon is turned off.
    Failing,
    Shown(T),
    /// Quill is quitting: a sync during the quit's cleanup must not put the
    /// icon back.
    Removed,
}

impl<T> TraySlot<T> {
    /// One sync with "Show tray icon" `enabled`; `make` tries to create the
    /// handle. Returns the error of the first failed try since the last
    /// success or switch-off, for the caller to log once: the sync runs
    /// every second while the OS has no tray.
    pub fn sync<E>(&mut self, enabled: bool, make: impl FnOnce() -> Result<T, E>) -> Option<E> {
        match self {
            Self::Removed => None,
            _ if !enabled => {
                // Dropping the handle takes the icon down.
                *self = Self::Absent;
                None
            }
            Self::Shown(_) => None,
            Self::Absent | Self::Failing => match make() {
                Ok(handle) => {
                    *self = Self::Shown(handle);
                    None
                }
                Err(error) => {
                    let first = matches!(self, Self::Absent);
                    *self = Self::Failing;
                    first.then_some(error)
                }
            },
        }
    }

    /// The shown handle went bad (macOS: no status-item window yet): make a
    /// new one on the next sync.
    pub fn forget_shown(&mut self) {
        if matches!(self, Self::Shown(_)) {
            *self = Self::Absent;
        }
    }

    pub fn shown_mut(&mut self) -> Option<&mut T> {
        match self {
            Self::Shown(handle) => Some(handle),
            _ => None,
        }
    }

    pub fn shown(&self) -> Option<&T> {
        match self {
            Self::Shown(handle) => Some(handle),
            _ => None,
        }
    }

    /// Takes the icon down for the rest of the run. Returns what was held,
    /// for the caller to drop outside any borrow of the slot.
    pub fn remove(&mut self) -> Self {
        std::mem::replace(self, Self::Removed)
    }
}

#[cfg(test)]
mod tests {
    use super::TraySlot;

    fn made(
        slot: &mut TraySlot<u32>,
        enabled: bool,
        result: Result<u32, &'static str>,
    ) -> Option<&'static str> {
        slot.sync(enabled, || result)
    }

    #[test]
    fn a_failing_tray_is_logged_once_until_it_works_or_is_turned_off() {
        let mut slot = TraySlot::Absent;
        assert_eq!(made(&mut slot, true, Err("no tray")), Some("no tray"));
        assert_eq!(made(&mut slot, true, Err("no tray")), None);
        assert_eq!(made(&mut slot, true, Ok(1)), None);
        assert_eq!(slot.shown(), Some(&1));
        // Lost again later: the next failure is news.
        slot.forget_shown();
        assert_eq!(made(&mut slot, true, Err("gone")), Some("gone"));
        // Off and on again starts over.
        assert_eq!(made(&mut slot, false, Ok(2)), None);
        assert!(slot.shown().is_none());
        assert_eq!(made(&mut slot, true, Err("still none")), Some("still none"));
    }

    #[test]
    fn a_shown_tray_is_kept_and_turning_it_off_drops_it() {
        let mut slot = TraySlot::Absent;
        assert_eq!(made(&mut slot, true, Ok(1)), None);
        let mut tries = 0;
        let _ = slot.sync(true, || -> Result<u32, ()> {
            tries += 1;
            Ok(2)
        });
        assert_eq!((tries, slot.shown()), (0, Some(&1)));
        let _ = made(&mut slot, false, Ok(3));
        assert!(slot.shown().is_none());
    }

    /// After a quit took the icon down, no sync makes one again, and a
    /// second removal holds nothing.
    #[test]
    fn a_removed_tray_stays_down() {
        let mut slot = TraySlot::Absent;
        let _ = made(&mut slot, true, Ok(1));
        assert!(matches!(slot.remove(), TraySlot::Shown(1)));
        let mut tries = 0;
        for enabled in [true, false, true] {
            let out = slot.sync(enabled, || -> Result<u32, &str> {
                tries += 1;
                Err("never")
            });
            assert_eq!(out, None);
        }
        assert_eq!(tries, 0);
        assert!(slot.shown().is_none());
        assert!(matches!(slot.remove(), TraySlot::Removed));
    }
}
