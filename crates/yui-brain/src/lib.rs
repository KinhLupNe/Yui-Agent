//! Yui's brain (phase 2): what the planner and the decider are told, and
//! the Gemini adapter. Turning answers into actions is `yui-cli`'s `ask`.

pub mod gemini;
pub mod live;
pub mod memory;
pub mod painter;
pub mod prompt;
pub mod realtime;
pub mod studio;
pub mod turns;
#[cfg(windows)]
pub mod turns_wire;
