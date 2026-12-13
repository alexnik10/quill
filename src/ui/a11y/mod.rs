//! Core screen-reader accessibility helpers: fluent ARIA/AccessKit builders,
//! per-window live-region announcer, and headless snapshot test utilities.
#![deny(clippy::indexing_slicing)]

mod announcer;
mod ext;
mod pane_nav;
mod shell_live;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod shell_tests;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
pub(in crate::ui) mod test_support;
#[cfg(test)]
#[cfg(feature = "demo-capture")]
mod tests;

#[allow(unused_imports)]
pub(in crate::ui) use announcer::{A11yAnnouncer, LIVE_ASSERTIVE_ID, LIVE_POLITE_ID};
pub(in crate::ui) use ext::A11yExt;
pub(in crate::ui) use pane_nav::PaneStep;
pub(in crate::ui) use shell_live::ShellLiveTracker;
