//! A process-lifetime lock for one local workspace, and conservative recovery
//! of abandoned *derived* frame scratch. No project/import/export cleanup.
use std::{
    fs::{self, File, OpenOptions},
    io,
    path::Path,
};

/// The lock file stays in place; removing it would allow a second process to
/// lock a different inode. The kernel releases the advisory lock on process exit.
pub fn acquire(root: &Path) -> Result<File, String> {
    fs::create_dir_all(root).map_err(|e| format!("Could not create workspace: {e}"))?;
    let path = root.join(".workspace.lock");
    match fs::symlink_metadata(&path) {
        Ok(m) if !m.file_type().is_file() => {
            return Err("Workspace lock path is not a regular file".into());
        }
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("Could not inspect workspace lock: {e}")),
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|e| format!("Could not open workspace lock: {e}"))?;
    file.try_lock().map_err(|e| {
        format!("Workspace already in use or could not be exclusively locked: {e}. Stop the other editor before starting a new one.")
    })?;
    Ok(file)
}

/// Uuid::new_v4().simple().to_string() used by the export endpoint.
fn generated_job_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() == 32
        && bytes
            .iter()
            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(c))
        && bytes[12] == b'4'
        && matches!(bytes[16], b'8' | b'9' | b'a' | b'b')
}

/// A stale streaming job contains either no files or the one current
/// encoder scratch file, render.mp4. Preserve the *entire* directory if
/// anything unexpected exists (including symlinks or nested folders).
pub fn cleanup_frames(root: &Path) -> usize {
    let frames = root.join("frames");
    if !fs::symlink_metadata(&frames).is_ok_and(|m| m.file_type().is_dir()) {
        return 0;
    }
    let Ok(entries) = fs::read_dir(&frames) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        if !entry.file_name().to_str().is_some_and(generated_job_name)
            || !entry.file_type().is_ok_and(|t| t.is_dir())
        {
            continue;
        }
        let dir = entry.path();
        let Ok(contents) = fs::read_dir(&dir) else {
            continue;
        };
        let mut known = None;
        let mut safe = true;
        for item in contents {
            match item {
                Ok(f)
                    if f.file_name() == "render.mp4"
                        && f.file_type().is_ok_and(|t| t.is_file()) =>
                {
                    known = Some(f.path());
                }
                _ => {
                    safe = false;
                    break;
                }
            }
        }
        if !safe {
            continue;
        }
        // Recheck types before unlink. Never use remove_dir_all or follow a
        // user-created symlink. Fail closed if a path changed or cannot be read.
        if !fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_dir()) {
            continue;
        }
        if let Some(file) = known {
            if !fs::symlink_metadata(&file).is_ok_and(|m| m.file_type().is_file())
                || fs::remove_file(file).is_err()
            {
                continue;
            }
        }
        // If another file appeared, remove_dir fails rather than erasing it.
        if fs::remove_dir(dir).is_ok() {
            removed += 1;
        }
    }
    removed
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_generated_simple_v4_names() {
        assert!(generated_job_name("0123456789ab4def8123456789abcdef"));
        assert!(!generated_job_name("0123456789ab1def8123456789abcdef"));
        assert!(!generated_job_name("0123456789ab4def7123456789abcdef"));
        assert!(!generated_job_name("0123456789AB4DEF8123456789ABCDEF"));
        assert!(!generated_job_name("other"));
    }
}
