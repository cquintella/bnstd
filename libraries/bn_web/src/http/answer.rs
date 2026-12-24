// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The body of an answer, which tells when the socket of the client took all of it.

use std::convert::Infallible;
use std::pin::Pin;
use std::task::{Context, Poll};

use http_body_util::Full;
use hyper::body::{Body, Bytes, Frame, SizeHint};

use crate::web::Served;

/// The body of one answer. Its request is served until the last byte left, not
/// when the answer is made: a slow reader is no idle client.
pub(super) struct Answer {
    body: Full<Bytes>,
    served: Option<Served>,
}

impl Answer {
    pub(super) const fn new(body: Full<Bytes>, served: Served) -> Self {
        Self {
            body,
            served: Some(served),
        }
    }
}

/// Bytes being sent; Hyper drops them once they are written.
struct Sending {
    bytes: Bytes,
    _served: Option<Served>,
}

impl AsRef<[u8]> for Sending {
    fn as_ref(&self) -> &[u8] {
        &self.bytes
    }
}

impl Body for Answer {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        let frame = Pin::new(&mut self.body).poll_frame(context);
        // `Full` gives its bytes in one frame, so that frame takes the guard.
        frame.map_ok(|frame| {
            frame.map_data(|bytes| {
                Bytes::from_owner(Sending {
                    bytes,
                    _served: self.served.take(),
                })
            })
        })
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}
