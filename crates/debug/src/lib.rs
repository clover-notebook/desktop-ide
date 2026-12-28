//! What the app knows about a program that is being debugged. LLDB does the work,
//! in a program of its own, and this part starts it, tells it where to stop and
//! asks it for values.

pub mod breakpoints;
pub mod drawn;
pub mod expression;
pub mod followed;
pub mod heap;
pub mod inline;
pub mod lldb;
pub mod machine;
pub mod memory;
pub mod running;
pub mod session;
pub mod values;
