// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! How a server reads the files of its static mounts under the host policy.

use std::path::Path;

use bn_provider_abi::abi_types::bn_ctx;

use super::host_table::SendHostTable;
use super::static_reader::{read_regular_file, read_static_with_ctx};
use crate::web::static_files::{StaticFileContent, StaticFileError, StaticFileOpener};

pub(super) struct HostTableStaticOpener(pub(super) SendHostTable);

impl StaticFileOpener for HostTableStaticOpener {
    fn read_file(
        &self,
        path: &Path,
        max_bytes: usize,
    ) -> Result<StaticFileContent, StaticFileError> {
        let ctx = self.0.make_ctx();
        read_static_with_ctx(&ctx, path, max_bytes)
    }
}

/// Opener for live-server worker threads under `bni`, where the interpreter's
/// stack-bound `host_context` cannot cross threads. Constructed only after
/// `allows_filesystem` and `authorize_path(ctx, dir, false)` succeed, and
/// confined strictly to canonical regular files under `canonical_root`.
pub(super) struct AuthorizedRootOpener {
    pub(super) canonical_root: std::path::PathBuf,
}

impl StaticFileOpener for AuthorizedRootOpener {
    fn read_file(
        &self,
        path: &Path,
        max_bytes: usize,
    ) -> Result<StaticFileContent, StaticFileError> {
        let canonical = match std::fs::canonicalize(path) {
            Ok(p) => p,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Err(StaticFileError::NotFound);
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                return Err(StaticFileError::Forbidden);
            }
            Err(e) => return Err(StaticFileError::Io(e.to_string())),
        };
        if !canonical.starts_with(&self.canonical_root) {
            return Err(StaticFileError::Forbidden);
        }
        read_regular_file(&canonical, max_bytes)
    }
}

pub(super) struct CtxStaticOpener<'a>(pub(super) &'a bn_ctx);

// SAFETY: `CtxStaticOpener` is constructed and used exclusively on the calling
// thread inside `dispatch_unmatched` and never sent across threads.
unsafe impl Send for CtxStaticOpener<'_> {}
// SAFETY: same as `Send`.
unsafe impl Sync for CtxStaticOpener<'_> {}

impl StaticFileOpener for CtxStaticOpener<'_> {
    fn read_file(
        &self,
        path: &Path,
        max_bytes: usize,
    ) -> Result<StaticFileContent, StaticFileError> {
        read_static_with_ctx(self.0, path, max_bytes)
    }
}
