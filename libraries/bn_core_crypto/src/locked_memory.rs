// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Secret bytes kept in memory locked in RAM (`mlock`, `VirtualLock`) where
//! the platform permits (`bncrypto.md`, Types and Memory Safety), so the
//! operating system does not write them to swap or a hibernation file.
//!
//! A lock covers whole pages, and unlocking a page unlocks it for every value
//! on it. So each secret owns its pages: its buffer has one page more than it
//! needs, and the bytes live in the page-aligned span inside it; only that
//! span, which no other allocation shares, is locked. The lock and unlock go
//! through the `region` crate; this module has no `unsafe`.

use zeroize::Zeroize;

/// Secret bytes in pages of their own, locked in RAM when the platform
/// permits it (a refusal, such as the `RLIMIT_MEMLOCK` quota, leaves them
/// unlocked and usable), and erased before they are unlocked and freed.
pub struct LockedSecret {
    /// Unlocks the span when dropped; `None` when the platform refused.
    lock: Option<region::LockGuard>,
    /// Never resized after `new`, so the span never moves.
    buffer: Vec<u8>,
    start: usize,
    len: usize,
}

impl LockedSecret {
    /// A locked copy of `bytes`.
    #[must_use]
    pub fn new(bytes: &[u8]) -> Self {
        if bytes.is_empty() {
            return Self::empty();
        }
        let page = region::page::size();
        let span = bytes
            .len()
            .div_ceil(page)
            .checked_mul(page)
            .and_then(|span| span.checked_add(page).map(|capacity| (span, capacity)));
        let Some((span, capacity)) = span else {
            return Self::unlocked(bytes);
        };
        let mut buffer = vec![0_u8; capacity];
        let start = buffer.as_ptr().align_offset(page);
        if start >= page {
            return Self::unlocked(bytes);
        }
        // Locked before the secret is written, so it is never pageable.
        let lock = buffer
            .get(start..start + span)
            .and_then(|pages| region::lock(pages.as_ptr(), pages.len()).ok());
        if let Some(target) = buffer.get_mut(start..start + bytes.len()) {
            target.copy_from_slice(bytes);
        }
        Self {
            lock,
            buffer,
            start,
            len: bytes.len(),
        }
    }

    /// No bytes: what `NEW` and `Zeroize()` leave.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            lock: None,
            buffer: Vec::new(),
            start: 0,
            len: 0,
        }
    }

    /// A copy the platform could not place in pages of its own.
    fn unlocked(bytes: &[u8]) -> Self {
        Self {
            lock: None,
            buffer: bytes.to_vec(),
            start: 0,
            len: bytes.len(),
        }
    }

    /// Whether the bytes are locked in RAM.
    #[must_use]
    pub const fn is_locked(&self) -> bool {
        self.lock.is_some()
    }

    /// The bytes.
    #[must_use]
    pub fn as_slice(&self) -> &[u8] {
        self
    }

    /// The bytes, in place.
    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        let (start, end) = (self.start, self.start + self.len);
        self.buffer.get_mut(start..end).unwrap_or_default()
    }

    /// The addresses of the locked span, for the page-ownership test.
    #[cfg(test)]
    fn locked_span(&self) -> Option<std::ops::Range<usize>> {
        let page = region::page::size();
        let span = self.len.div_ceil(page) * page;
        self.lock.as_ref().map(|_| {
            let start = self.buffer.as_ptr() as usize + self.start;
            start..start + span
        })
    }
}

impl std::ops::Deref for LockedSecret {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        self.buffer
            .get(self.start..self.start + self.len)
            .unwrap_or_default()
    }
}

/// Erases the bytes and leaves none, as `Vec::zeroize` does; the pages stay
/// locked until the value is dropped.
impl Zeroize for LockedSecret {
    fn zeroize(&mut self) {
        self.buffer.as_mut_slice().zeroize();
        self.len = 0;
    }
}

impl Drop for LockedSecret {
    fn drop(&mut self) {
        // Erased first, then unlocked, then freed (the fields drop after).
        self.buffer.as_mut_slice().zeroize();
        self.lock = None;
    }
}

impl zeroize::ZeroizeOnDrop for LockedSecret {}

/// Never shows the bytes.
impl std::fmt::Debug for LockedSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LockedSecret")
            .field("length", &self.len)
            .field("locked", &self.is_locked())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use zeroize::Zeroize;

    use super::LockedSecret;

    #[test]
    fn keeps_the_bytes_and_zeroize_leaves_none() {
        let mut secret = LockedSecret::new(&[7; 32]);
        assert_eq!(&*secret, &[7; 32]);
        secret.as_mut_slice()[0] = 9;
        assert_eq!(secret[0], 9);
        secret.zeroize();
        assert!(secret.is_empty());
        assert!(LockedSecret::new(&[]).is_empty());
    }

    /// The supported platforms (macOS, Linux, Windows) lock a small secret.
    #[test]
    fn a_small_secret_is_locked() {
        assert!(LockedSecret::new(&[1; 32]).is_locked());
    }

    /// Each secret locks whole pages of its own: aligned, covering its bytes,
    /// and disjoint from another secret's, so unlocking one never unlocks the
    /// other.
    #[test]
    fn each_secret_locks_pages_of_its_own() {
        let page = region::page::size();
        let first = LockedSecret::new(&[1; 32]);
        let second = LockedSecret::new(&[2; 32]);
        let (Some(a), Some(b)) = (first.locked_span(), second.locked_span()) else {
            panic!("both secrets locked");
        };
        for span in [&a, &b] {
            assert_eq!(span.start % page, 0);
            assert_eq!(span.len() % page, 0);
        }
        assert!(
            a.end <= b.start || b.end <= a.start,
            "{a:?} and {b:?} overlap"
        );
        assert!(first.as_ptr() as usize >= a.start && first.as_ptr() as usize + 32 <= a.end);
    }

    #[test]
    fn debug_never_shows_the_bytes() {
        let formatted = format!("{:?}", LockedSecret::new(&[0xA5; 32]));
        assert!(!formatted.contains("165"), "{formatted}");
    }
}
