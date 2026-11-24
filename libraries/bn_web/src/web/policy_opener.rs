// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The static file opener of the compiled server. It calls the runtime's
//! static reader, the one the interpreter uses too, so the process filesystem
//! policy (`--sandbox`, `--read-root`) decides what a mount serves and a path
//! gets the same answer on both backends.
use std::path::Path;

use bn_rt::static_file::StaticReadError;

use super::static_files::{StaticFileContent, StaticFileError, StaticFileOpener};

/// Opener that reads through the runtime's policy-checked static reader.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PolicyFileOpener;

impl StaticFileOpener for PolicyFileOpener {
    fn read_file(
        &self,
        path: &Path,
        max_bytes: usize,
    ) -> Result<StaticFileContent, StaticFileError> {
        let file =
            bn_rt::static_file::read_under_policy(path, max_bytes).map_err(|err| match err {
                StaticReadError::NotFound => StaticFileError::NotFound,
                StaticReadError::Forbidden => StaticFileError::Forbidden,
                StaticReadError::TooLarge => StaticFileError::TooLarge,
                StaticReadError::Io(message) => StaticFileError::Io(message),
            })?;
        Ok(StaticFileContent {
            bytes: file.bytes,
            mtime_secs: file.mtime_secs,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::PolicyFileOpener;
    use crate::web::static_files::{StaticFileError, StaticFileOpener};

    /// The compiled server's opener reaches the runtime reader: the statuses
    /// map to the same outcomes the interpreter's opener returns.
    #[test]
    fn reads_through_the_runtime_and_maps_its_statuses() {
        let directory = std::env::temp_dir().join(format!("bnweb-policy-{}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("directory");
        let file = directory.join("page.txt");
        std::fs::write(&file, b"page").expect("write");
        std::fs::write(directory.join("empty.txt"), b"").expect("write empty");
        let opener = PolicyFileOpener;
        assert_eq!(opener.read_file(&file, 16).expect("read").bytes, b"page");
        assert!(
            opener
                .read_file(&directory.join("empty.txt"), 16)
                .expect("read empty")
                .bytes
                .is_empty()
        );
        assert_eq!(opener.read_file(&file, 2), Err(StaticFileError::TooLarge));
        assert_eq!(
            opener.read_file(&directory.join("absent"), 16),
            Err(StaticFileError::NotFound)
        );
        assert_eq!(
            opener.read_file(&directory, 16),
            Err(StaticFileError::NotFound)
        );
        std::fs::remove_dir_all(&directory).expect("cleanup");
    }
}
