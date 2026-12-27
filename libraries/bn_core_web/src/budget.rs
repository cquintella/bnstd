// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! What one input may cost a library: bytes, items and levels of nesting.
//!
//! A reader takes from the budget before it reads or stores the next part, so
//! an input past a limit is refused with nothing more read or allocated. The
//! limits are the ones the contract of each library states.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The limit an input went past, with its value.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Exceeded {
    Bytes(usize),
    Items(usize),
    Depth(usize),
}

/// The most one input may hold.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Limits {
    pub bytes: usize,
    pub items: usize,
    pub depth: usize,
}

/// What is left for one input. A refusal takes nothing.
#[derive(Debug)]
pub struct Budget {
    limits: Limits,
    bytes: usize,
    items: usize,
    depth: usize,
}

/// `used` with `more` added, when `limit` admits it.
fn admitted(used: usize, more: usize, limit: usize) -> Option<usize> {
    used.checked_add(more).filter(|total| *total <= limit)
}

impl Budget {
    #[must_use]
    pub const fn new(limits: Limits) -> Self {
        Self {
            limits,
            bytes: 0,
            items: 0,
            depth: 0,
        }
    }

    /// Takes `count` more bytes.
    ///
    /// # Errors
    ///
    /// `Exceeded::Bytes` when they do not fit.
    pub fn take_bytes(&mut self, count: usize) -> Result<(), Exceeded> {
        let limit = self.limits.bytes;
        self.bytes = admitted(self.bytes, count, limit).ok_or(Exceeded::Bytes(limit))?;
        Ok(())
    }

    /// Takes one more item.
    ///
    /// # Errors
    ///
    /// `Exceeded::Items` when it does not fit.
    pub fn take_item(&mut self) -> Result<(), Exceeded> {
        let limit = self.limits.items;
        self.items = admitted(self.items, 1, limit).ok_or(Exceeded::Items(limit))?;
        Ok(())
    }

    /// Goes one level deeper.
    ///
    /// # Errors
    ///
    /// `Exceeded::Depth` when the level is past the limit.
    pub fn enter(&mut self) -> Result<(), Exceeded> {
        let limit = self.limits.depth;
        self.depth = admitted(self.depth, 1, limit).ok_or(Exceeded::Depth(limit))?;
        Ok(())
    }

    /// Comes back from `levels` levels.
    pub const fn leave(&mut self, levels: usize) {
        self.depth = self.depth.saturating_sub(levels);
    }
}

/// Bytes that many inputs share, such as the request bodies of one server.
#[derive(Clone, Debug)]
pub struct SharedBytes {
    used: Arc<AtomicUsize>,
    limit: usize,
}

impl SharedBytes {
    #[must_use]
    pub fn new(limit: usize) -> Self {
        Self {
            used: Arc::new(AtomicUsize::new(0)),
            limit,
        }
    }

    /// A share of no bytes yet.
    #[must_use]
    pub fn share(&self) -> Share {
        Share {
            whole: self.clone(),
            held: 0,
        }
    }
}

/// The bytes one input holds of a [`SharedBytes`], given back on drop.
#[derive(Debug)]
pub struct Share {
    whole: SharedBytes,
    held: usize,
}

impl Share {
    /// Holds `count` more bytes.
    ///
    /// # Errors
    ///
    /// `Exceeded::Bytes` when the inputs together would pass the limit.
    pub fn grow(&mut self, count: usize) -> Result<(), Exceeded> {
        let limit = self.whole.limit;
        // Only the number is shared, no other memory: the order does not matter.
        self.whole
            .used
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |used| {
                admitted(used, count, limit)
            })
            .map_err(|_| Exceeded::Bytes(limit))?;
        self.held += count;
        Ok(())
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        self.whole.used.fetch_sub(self.held, Ordering::Relaxed);
    }
}
