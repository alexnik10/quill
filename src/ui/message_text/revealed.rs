//! Re-exports of [`quill::text::Revealed`] and [`quill::text::RunKey`] so UI
//! callers share the exact same reveal keys as `quill::message_a11y`.
#![deny(clippy::indexing_slicing)]

#[allow(unused_imports)]
pub(in crate::ui) use quill::text::{REVEALED_MAX, Revealed, RunKey};
