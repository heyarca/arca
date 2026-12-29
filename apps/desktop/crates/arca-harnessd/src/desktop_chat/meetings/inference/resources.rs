use super::*;

pub(super) async fn permitted(s: &Meetings, check: &str) -> bool {
    #[cfg(test)]
    {
        let _ = (s, check);
        true
    }
    #[cfg(not(test))]
    {
        let Some(root) = s.chat.binary.parent().and_then(FsPath::parent) else {
            return false;
        };
        let mut command = Command::new(root.join("harnessd/arca-recording-resources"));
        command.arg(check).kill_on_drop(true);
        matches!(
            tokio::time::timeout(Duration::from_secs(2), command.status()).await,
            Ok(Ok(status)) if status.success()
        )
    }
}

/// Leave space for hours of capture, including two 16 kHz PCM channels.
pub(super) fn check_space(dir: &FsPath, bytes: u64) -> Result<()> {
    let volume = rustix::fs::statvfs(dir).map_err(|_| Failure("could not check model storage"))?;
    if volume.f_bavail.saturating_mul(volume.f_frsize) < bytes + 2 * 1024 * 1024 * 1024 {
        return Err(Failure("not enough space for the speech model"));
    }
    Ok(())
}
