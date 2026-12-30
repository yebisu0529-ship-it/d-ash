// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Paths that lead to another computer. Whoever asks Windows about a file there makes it connect to that computer and
//! offer to sign in as the viewer, and that is worth something to a stranger. A list from the web can name any computer.
//! So nobody asks about what a list names there before the viewer plays it.

use std::path::Path;

/// The computer that a path leads to when it is another one. A drive counts as a part of this PC, because the viewer has
/// connected it. A path to something else than a file, like `\\?\GLOBALROOT\...`, can lead anywhere, so it is a computer
/// of its own.
pub fn server_of(path: &Path) -> Option<String> {
    let path = path.to_string_lossy().replace('/', "\\").to_lowercase();
    let mut names = path.strip_prefix(r"\\")?.split('\\').filter(|name| !name.is_empty());
    let server = match (names.next(), names.next(), names.next()) {
        (Some("?" | "."), Some("unc"), Some(server)) => server,
        (Some("?" | "."), Some(drive), _) if matches!(drive.as_bytes(), [b'a'..=b'z', b':']) => return None,
        (None | Some("?" | "."), ..) => return Some(path),
        (Some(server), ..) => server,
    };
    // `server@ssl@8443` is another door of the same computer.
    Some(server.split('@').next().unwrap_or(server).into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_way_to_write_another_computer_is_known() {
        for path in [
            r"\\Evil.example\share\a.mp4",
            "//evil.example/share/a.mp4",
            r"\\\evil.example\share\a.mp4",
            r"\\evil.example@80\share\a.mp4",
            r"\\evil.example@SSL@8443\DavWWWRoot\a.mp4",
            r"\\?\UNC\evil.example\share\a.mp4",
            r"\\?\unc\EVIL.example\share\a.mp4",
            r"\\.\UNC\evil.example\share\a.mp4",
            r"\\evil.example",
        ] {
            assert_eq!(server_of(Path::new(path)).as_deref(), Some("evil.example"), "{path}");
        }
        for path in [r"\\?\globalroot\device\mup\evil.example\share\a.mp4", r"\\.\pipe\a", r"\\?\unc", r"\\"]
        {
            let server = server_of(Path::new(path));
            assert!(server.as_deref() == Some(path), "{path}");
        }
        for path in [r"C:\films\a.mkv", r"\\?\C:\films\a.mkv", r"\\.\C:\a", r"\films\a.mkv", "a.mkv", ""] {
            assert_eq!(server_of(Path::new(path)), None, "{path}");
        }
    }
}
