//! Optional, owner-selected evidence stays outside worktrees, prompts and JSON
//! reports. Keep a private copy so moving the original won't break the review.
use crate::{Store, Task, store::private_dir};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::File,
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};
use tempfile::{Builder, NamedTempFile};

pub(crate) const MAX_BYTES: u64 = 12 * 1024 * 1024;

impl Store {
    pub(crate) fn copy_capture(&self, path: &Path) -> Result<NamedTempFile> {
        let file = File::options()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .context("Choose a local PNG or JPEG file")?;
        let meta = file.metadata()?;
        ensure!(meta.is_file(), "Choose a local PNG or JPEG file");
        self.save_capture(file, meta.len())
    }

    pub(crate) fn save_capture(&self, mut file: impl Read, length: u64) -> Result<NamedTempFile> {
        ensure!(
            (12..=MAX_BYTES).contains(&length),
            "Choose a PNG or JPEG up to 12 MB"
        );
        // Sniff the signature without decoding untrusted image data in the queue.
        let mut header = [0u8; 12];
        file.read_exact(&mut header)?;
        let ext = if header.starts_with(b"\x89PNG\r\n\x1a\n") {
            ".png"
        } else if header.starts_with(b"\xff\xd8\xff") {
            ".jpg"
        } else {
            bail!("Choose a PNG or JPEG screenshot")
        };
        let dir = self.home.join("reviews");
        private_dir(&dir)?;
        let mut dest = Builder::new()
            .prefix("capture-")
            .suffix(ext)
            .tempfile_in(dir)?;
        dest.write_all(&header)?;
        let n = std::io::copy(&mut file.take(MAX_BYTES + 1), &mut dest)?;
        ensure!(
            n + header.len() as u64 == length,
            "Screenshot changed while being copied"
        );
        dest.as_file().sync_all()?;
        Ok(dest)
    }

    pub fn screenshot(&self, task: &Task) -> Option<PathBuf> {
        let name = task.human.screenshot.as_deref()?;
        let dir = self.home.join("reviews");
        (name.starts_with("capture-")
            && !name.contains('/')
            && (name.ends_with(".png") || name.ends_with(".jpg"))
            && !dir.is_symlink())
        .then(|| dir.join(name))
    }
}
