pub mod key_spec;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(windows)]
pub mod windows;

#[cfg(windows)]
use self::windows as current;
#[cfg(windows)]
pub use current::*;
#[cfg(target_os = "linux")]
pub use linux::*;
