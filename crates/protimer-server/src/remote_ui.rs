//! The browser pages, each embedded as one self-contained file (no external
//! assets — phones/tablets on a venue AP get everything in one response).

pub const REMOTE_HTML: &str = include_str!("remote.html");
pub const CREW_HTML: &str = include_str!("crew.html");
