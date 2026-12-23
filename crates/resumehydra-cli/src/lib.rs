//! ResumeHydra local app library: the on-disk store, the loopback server and
//! the bring-your-own-key AI assistant. Shared by the `resumehydra` command
//! line and the desktop window.

pub mod ai;
pub mod cover_store;
pub mod server;
pub mod store;
