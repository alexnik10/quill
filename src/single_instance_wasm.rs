//! Wasm32 no-op stub for single-instance local-socket coordination.
//!
//! Browser tabs do not share a local filesystem socket or TDLib database.

use std::io;
use std::path::Path;

pub struct Heartbeat;

impl Heartbeat {
    pub fn start(&self) {}
    pub fn beat(&self) {}
    pub fn stop(&self) {}
}

pub static UI: Heartbeat = Heartbeat;

#[derive(Debug, Clone)]
pub struct Endpoint;

impl Endpoint {
    pub fn for_root(_root: &Path) -> Self {
        Self
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Acquired {
    Primary,
    Forwarded,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Launch {
    Forwarded,
    Primary,
    OwnerStuck,
    Unchecked,
}

impl Launch {
    pub fn after(acquired: &io::Result<Acquired>) -> Self {
        match acquired {
            Ok(Acquired::Forwarded) => Self::Forwarded,
            Ok(Acquired::Primary) => Self::Primary,
            Err(error) if error.kind() == io::ErrorKind::TimedOut => Self::OwnerStuck,
            Err(_) => Self::Unchecked,
        }
    }

    pub fn alert(&self, _quit: bool) -> Option<(&'static str, &'static str)> {
        None
    }
}

pub struct Connection;

pub fn acquire<F>(_endpoint: Endpoint, _args: &[String], _on_launch: F) -> io::Result<Acquired>
where
    F: Fn(Vec<String>) + Send + 'static,
{
    Ok(Acquired::Primary)
}
