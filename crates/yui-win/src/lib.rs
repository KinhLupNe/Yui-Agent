//! Yui's hand on Windows (phase 1, design 11). Every decision lives in
//! `yui-core`; this crate turns it into system calls. On other systems it
//! compiles to nothing, so the workspace still builds and `yui-core` tests
//! run on Linux.

#[cfg(windows)]
pub mod capture;
#[cfg(windows)]
pub mod clipboard;
#[cfg(windows)]
pub mod desktop;
#[cfg(windows)]
pub mod dialog;
#[cfg(windows)]
pub mod exec;
#[cfg(windows)]
pub mod focus;
#[cfg(windows)]
pub mod hook;
#[cfg(windows)]
pub mod input;
#[cfg(windows)]
pub mod layer1;
#[cfg(windows)]
pub mod mic;
#[cfg(windows)]
pub mod mover;
#[cfg(windows)]
pub mod names;
#[cfg(windows)]
pub mod overlay;
#[cfg(windows)]
pub mod place;
#[cfg(windows)]
pub mod shell;
#[cfg(windows)]
pub mod signal;
#[cfg(windows)]
pub mod state;
#[cfg(windows)]
pub mod touch;
#[cfg(windows)]
pub mod uia;
