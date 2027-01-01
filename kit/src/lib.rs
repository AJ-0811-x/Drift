//! Draws the windows of Drift and of Drift Taskbar.
#![cfg(windows)]
// The macro that makes COM objects looks for the package windows_core. It is the same as windows::core, so no other package is needed.
extern crate self as windows_core;
mod field;
mod lay;
mod moves;
pub mod node;
mod paint;
mod pics;
mod shoot;
mod text;
mod tree;
mod ui;
mod uia;
mod window;
pub use node::*;
pub use shoot::shoot;
pub use window::run;
#[allow(unused_imports)]
use windows::core::*;
