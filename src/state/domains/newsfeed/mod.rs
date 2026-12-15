//! The Newsfeed domain (TDLib 1.8.72): chronological channel feeds by chat
//! folder, the recommended feed and its search, interest categories, the
//! feed's sponsored messages, and hiding channels from the chat lists.
mod apply;
mod error;
mod purpose;
mod query;
mod state;

pub use purpose::*;
pub use state::*;
