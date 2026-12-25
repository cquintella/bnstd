//! The static file reader: a path the host authorised, opened as a regular
//! file without waiting and without following a final symbolic link.

use bn_provider_abi::abi_types::bn_ctx;

/// `CreateFileW` flag: open a reparse point itself, not its target.
#[cfg(windows)]
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

/// Reads `path` after the host authorised it, so `HOST.FileSystem`
/// (`--sandbox`, `--read-root`, `mode = "deny"`) governs every read.
pub(crate) fn read_static_with_ctx(
    ctx: &bn_ctx,
    path: &std::path::Path,
    max_bytes: usize,
) -> Result<crate::web::static_files::StaticFileContent, crate::web::static_files::StaticFileError>
{
    use crate::web::static_files::StaticFileError;
    let Some(path_str) = path.to_str() else {
        return Err(StaticFileError::NotFound);
    };
    bn_provider_abi::host_file::authorize_path(ctx, path_str, false)
        .map_err(|error| static_failure(&error.into_io_error()))?;
    read_regular_file(path, max_bytes)
}

fn static_failure(error: &std::io::Error) -> crate::web::static_files::StaticFileError {
    use crate::web::static_files::StaticFileError;
    match error.kind() {
        std::io::ErrorKind::NotFound => StaticFileError::NotFound,
        std::io::ErrorKind::PermissionDenied => StaticFileError::Forbidden,
        _ => StaticFileError::Io(error.to_string()),
    }
}

/// Reads a regular file whose resolved path was already authorised. The open
/// never waits (a FIFO would block the server thread until a writer appears)
/// and never follows a final symbolic link, and the type is read from the
/// opened descriptor, so a swap after the path check changes nothing.
pub(crate) fn read_regular_file(
    path: &std::path::Path,
    max_bytes: usize,
) -> Result<crate::web::static_files::StaticFileContent, crate::web::static_files::StaticFileError>
{
    use crate::web::static_files::{StaticFileContent, StaticFileError};
    use std::io::Read as _;
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        libc::O_NONBLOCK | libc::O_NOFOLLOW,
    );
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::custom_flags(&mut options, FILE_FLAG_OPEN_REPARSE_POINT);
    let file = options.open(path).map_err(|error| {
        // The resolved path ended in a link after all, or names a socket.
        #[cfg(unix)]
        if matches!(
            error.raw_os_error(),
            Some(libc::ELOOP | libc::ENXIO | libc::EOPNOTSUPP)
        ) {
            return StaticFileError::NotFound;
        }
        static_failure(&error)
    })?;
    let metadata = file.metadata().map_err(|error| static_failure(&error))?;
    if !metadata.is_file() {
        return Err(StaticFileError::NotFound);
    }
    let limit = u64::try_from(max_bytes).unwrap_or(u64::MAX);
    if metadata.len() > limit {
        return Err(StaticFileError::TooLarge);
    }
    // A file system without times, or a time before 1970, dates the file at the
    // epoch: it only makes a client ask for the file again.
    let mtime_secs = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |elapsed| elapsed.as_secs());
    // One byte past the limit tells a file that grew from one that fits.
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| static_failure(&error))?;
    if bytes.len() > max_bytes {
        return Err(StaticFileError::TooLarge);
    }
    Ok(StaticFileContent { bytes, mtime_secs })
}
