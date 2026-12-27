// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The body of an answer, which tells when the client took each part of it.

use std::convert::Infallible;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use hyper::body::{Body, Bytes, Frame, SizeHint};

use crate::web::{Served, Unsent};

/// The bytes sent between two looks at whether the client takes them.
const PART_BYTES: usize = 64 * 1024;

/// What ends when the last byte of an answer left, not when the answer is made:
/// a slow reader is no idle client, and its answer still takes memory.
struct Sent {
    _served: Served,
    /// `None` for an answer of the server's own, which is a short text.
    unsent: Option<Unsent>,
}

/// The body of one answer.
pub(super) struct Answer {
    left: Bytes,
    sent: Arc<Sent>,
}

impl Answer {
    pub(super) fn new(body: Bytes, served: Served, unsent: Option<Unsent>) -> Self {
        let sent = Sent {
            _served: served,
            unsent,
        };
        Self {
            left: body,
            sent: Arc::new(sent),
        }
    }
}

/// A part being sent; Hyper drops it once it is written.
struct Part {
    bytes: Bytes,
    sent: Arc<Sent>,
}

impl AsRef<[u8]> for Part {
    fn as_ref(&self) -> &[u8] {
        &self.bytes
    }
}

impl Drop for Part {
    fn drop(&mut self) {
        if let Some(unsent) = &self.sent.unsent {
            unsent.took_part();
        }
    }
}

impl Body for Answer {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        if self.left.is_empty() {
            return Poll::Ready(None);
        }
        let length = self.left.len().min(PART_BYTES);
        let part = Part {
            bytes: self.left.split_to(length),
            sent: Arc::clone(&self.sent),
        };
        Poll::Ready(Some(Ok(Frame::data(Bytes::from_owner(part)))))
    }

    fn is_end_stream(&self) -> bool {
        self.left.is_empty()
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(u64::try_from(self.left.len()).unwrap_or(u64::MAX))
    }
}
