// SPDX-License-Identifier: GPL-3.0-or-later
//! Locate the installed ARM helper in either receiver process.
use std::{fs, io, path::PathBuf};

pub(crate) fn helper(name: &str) -> io::Result<PathBuf> {
    // Use sibling ARM adapters in the private installation. The 8.11 shared
    // libraries themselves are always resolved by the platform dynamic loader.
    let executable = std::env::current_exe()?;
    let directory =
        if std::process::id() == 1 && executable == std::path::Path::new("/mnt/wireless") {
            std::path::Path::new("/opt/avh-lab")
        } else {
            executable
                .parent()
                .ok_or_else(|| io::Error::other("Missing program directory"))?
        };
    let path = directory.join(name);
    if !fs::symlink_metadata(&path)?.is_file() {
        return Err(io::Error::other("Invalid media adapter"));
    }
    Ok(path)
}
