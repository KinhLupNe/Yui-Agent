//! Yui's pure logic. Nothing in this crate calls the operating system, so all
//! of it is tested on any OS (`cargo test -p yui-core`). The Windows crate
//! (`yui-win`) only turns these decisions into system calls.

pub mod aim;
pub mod anchor;
pub mod apps;
pub mod art;
pub mod board;
pub mod command;
pub mod coords;
pub mod dialog;
pub mod draw;
pub mod fastpath;
pub mod frame;
pub mod gate;
pub mod held;
pub mod keys;
pub mod log;
pub mod manual;
pub mod motion;
pub mod note;
pub mod pic;
pub mod place;
pub mod refs;
pub mod ruler;
pub mod show;
pub mod snap;
pub mod stream;
pub mod table;
pub mod tidy;
pub mod trace;
pub mod typing;
pub mod verify;
pub mod voice;
pub mod work;
