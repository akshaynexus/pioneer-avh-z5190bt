//! Material user interface shared by the Linux tools and the freestanding ARM home application.
#![cfg_attr(target_os = "none", no_std)]
extern crate alloc;

pub mod artwork;
pub mod bridge;
pub mod draw;
#[cfg(target_os = "none")]
mod heap;
pub mod home;
pub mod icons;
pub mod media;
pub mod menu;
pub mod motion;
pub mod screen;
mod tones;
pub mod ui;
#[cfg(all(feature = "vm-display", not(target_os = "none")))]
mod vm_media;
