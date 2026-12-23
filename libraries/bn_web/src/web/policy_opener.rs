// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Default static file opener when no host context has been attached: fails
//! closed (`Forbidden`) so no production path can bypass `HOST.FileSystem`.

use std::path::Path;

use super::static_files::{StaticFileContent, StaticFileError, StaticFileOpener};

/// Fail-closed opener used when a `ServerState` has no host file table attached.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PolicyFileOpener;

impl StaticFileOpener for PolicyFileOpener {
    fn read_file(
        &self,
        _path: &Path,
        _max_bytes: usize,
    ) -> Result<StaticFileContent, StaticFileError> {
        Err(StaticFileError::Forbidden)
    }
}

/// Test-only direct filesystem opener for pure-Rust HTTP unit tests that run
/// without a host `bn_ctx`.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct TestFsOpener;

#[cfg(test)]
#[allow(
    clippy::disallowed_methods,
    reason = "test-only direct fs opener for unit tests running without a host bn_ctx"
)]
impl StaticFileOpener for TestFsOpener {
    fn read_file(
        &self,
        path: &Path,
        max_bytes: usize,
    ) -> Result<StaticFileContent, StaticFileError> {
        use std::fs;
        let meta = match fs::metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(StaticFileError::NotFound);
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                return Err(StaticFileError::Forbidden);
            }
            Err(e) => return Err(StaticFileError::Io(e.to_string())),
        };
        if !meta.is_file() {
            return Err(StaticFileError::NotFound);
        }
        if meta.len() > u64::try_from(max_bytes).unwrap_or(u64::MAX) {
            return Err(StaticFileError::TooLarge);
        }
        let mtime_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(0, |d| d.as_secs());
        let bytes = fs::read(path).map_err(|e| StaticFileError::Io(e.to_string()))?;
        if bytes.len() > max_bytes {
            return Err(StaticFileError::TooLarge);
        }
        Ok(StaticFileContent { bytes, mtime_secs })
    }
}

#[cfg(test)]
mod tests {
    use super::PolicyFileOpener;
    use crate::web::static_files::{StaticFileError, StaticFileOpener};

    #[test]
    fn policy_file_opener_fails_closed_without_host_context() {
        let opener = PolicyFileOpener;
        assert_eq!(
            opener.read_file(std::path::Path::new("/etc/hosts"), 64),
            Err(StaticFileError::Forbidden)
        );
    }
}
