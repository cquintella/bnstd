// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The places a server has for connections. A full server gives the place of
//! the connection that waits longest for its client to the next one
//! (`bnweb.md`, "Server lifecycle"), so no client holds them all.

use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// What the connection waits for, which says how long it may.
#[derive(Clone, Copy, Debug)]
enum Turn {
    /// The client, since this instant, for the head of a request.
    Asking(Instant),
    /// The client, for the first byte of another request.
    Idle,
    /// The server, for its answer, until the last byte of it is sent.
    Served,
    /// Nothing in turn: HTTP/2 carries requests together and has its own pings.
    Multiplexed,
}

/// How long a connection may wait for its client.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Patience {
    /// For the whole head of a request.
    pub(crate) head: Duration,
    /// Between an answer and the next request.
    pub(crate) idle: Duration,
}

/// Why a connection waited long enough.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Overdue {
    /// The head of a request did not arrive whole.
    Head,
    /// No other request came, which is no failure.
    Idle,
}

#[derive(Debug)]
struct SeatState {
    turn: Turn,
    /// A request came on this connection.
    has_asked: bool,
    /// The requests of the connection that the server is answering.
    answering: usize,
    /// When the client last sent or took a byte, or got its last answer.
    heard_at: Instant,
    /// The answers whose bodies the client did not take whole yet.
    unsent: usize,
    /// The bytes of those bodies.
    unsent_bytes: usize,
    /// When the client last took a part of them, or the first of them was made.
    took_at: Instant,
    /// The place went to another connection.
    is_closed: bool,
}

/// The place of one connection: whom it waits for, and since when.
#[derive(Debug)]
pub struct Seat {
    state: Mutex<SeatState>,
    closed: tokio::sync::Notify,
    /// The turn changed, and with it the time the connection may wait.
    turned: tokio::sync::Notify,
}

impl Default for Seat {
    fn default() -> Self {
        Self {
            state: Mutex::new(SeatState {
                turn: Turn::Asking(Instant::now()),
                has_asked: false,
                answering: 0,
                heard_at: Instant::now(),
                unsent: 0,
                unsent_bytes: 0,
                took_at: Instant::now(),
                is_closed: false,
            }),
            closed: tokio::sync::Notify::new(),
            turned: tokio::sync::Notify::new(),
        }
    }
}

impl Seat {
    fn state(&self) -> MutexGuard<'_, SeatState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The client took a byte.
    fn heard(&self) {
        self.state().heard_at = Instant::now();
    }

    /// The client sent a byte: the first after an answer begins a request.
    fn heard_from(&self) {
        let now = Instant::now();
        let mut state = self.state();
        state.heard_at = now;
        if matches!(state.turn, Turn::Idle) {
            state.turn = Turn::Asking(now);
            self.turned.notify_one();
        }
    }

    /// The connection is open, its TLS handshake over: the client may ask.
    pub(crate) fn opened(&self) {
        self.state().turn = Turn::Asking(Instant::now());
    }

    pub(crate) fn has_asked(&self) -> bool {
        self.state().has_asked
    }

    /// The head of a request arrived; its client waits until the guard ends.
    pub(crate) fn asked(self: &Arc<Self>, is_multiplexed: bool) -> Served {
        let mut state = self.state();
        state.has_asked = true;
        state.turn = if is_multiplexed {
            Turn::Multiplexed
        } else {
            Turn::Served
        };
        self.turned.notify_one();
        Served(Arc::clone(self))
    }

    /// Until when the connection may wait as it is; `None` without a limit.
    fn limit(&self, patience: Patience) -> Option<(Instant, Overdue)> {
        let state = self.state();
        match state.turn {
            Turn::Asking(since) => Some((since + patience.head, Overdue::Head)),
            Turn::Idle => Some((state.heard_at + patience.idle, Overdue::Idle)),
            Turn::Served | Turn::Multiplexed => None,
        }
    }

    /// Ends when the connection waited for its client longer than `patience`.
    pub(crate) async fn overdue(&self, patience: Patience) -> Overdue {
        loop {
            let turned = self.turned.notified();
            match self.limit(patience) {
                Some((limit, overdue)) if limit <= Instant::now() => return overdue,
                // Either end leads to another look at the turn.
                Some((limit, _)) => drop(tokio::time::timeout_at(limit.into(), turned).await),
                None => turned.await,
            }
        }
    }

    /// Since when the connection waits for its client; `None` while the server
    /// owes it an answer.
    fn waits_since(&self) -> Option<Instant> {
        let state = self.state();
        (state.answering == 0).then_some(state.heard_at)
    }

    /// Ends the connection; `false` when a request came in the meantime.
    fn close(&self) -> bool {
        let mut state = self.state();
        if state.answering > 0 {
            return false;
        }
        state.is_closed = true;
        self.closed.notify_one();
        true
    }

    pub(super) fn is_closed(&self) -> bool {
        self.state().is_closed
    }

    /// Holds an answer of `bytes` until it is sent; `None` when the place is gone.
    pub(super) fn hold(self: &Arc<Self>, bytes: usize) -> Option<Unsent> {
        let mut state = self.state();
        if state.is_closed {
            return None;
        }
        if state.unsent == 0 {
            state.took_at = Instant::now();
        }
        state.unsent += 1;
        state.unsent_bytes += bytes;
        Some(Unsent {
            seat: Arc::clone(self),
            bytes,
        })
    }

    /// Since when the client takes nothing of the answers that wait for it;
    /// `None` unless there are several.
    fn stalled_since(&self) -> Option<Instant> {
        let state = self.state();
        (state.unsent > 1).then_some(state.took_at)
    }

    /// Ends the connection, whatever it is owed.
    fn cut(&self) {
        self.state().is_closed = true;
        self.closed.notify_one();
    }

    /// Ends when the place goes to another connection.
    pub(super) async fn closed(&self) {
        self.closed.notified().await;
    }

    /// Keeps the connection while a request that arrived whole is answered;
    /// `None` when its place is already gone.
    pub(crate) fn answering(self: &Arc<Self>) -> Option<Answering> {
        let mut state = self.state();
        if state.is_closed {
            return None;
        }
        state.answering += 1;
        Some(Answering(Arc::clone(self)))
    }
}

/// One request that came, until its answer is sent.
pub(crate) struct Served(Arc<Seat>);

impl Drop for Served {
    fn drop(&mut self) {
        let mut state = self.0.state();
        if matches!(state.turn, Turn::Served) {
            state.turn = Turn::Idle;
            state.heard_at = Instant::now();
            self.0.turned.notify_one();
        }
    }
}

/// One request being answered; the connection waits for its client again after
/// the last one.
pub(crate) struct Answering(Arc<Seat>);

impl Drop for Answering {
    fn drop(&mut self) {
        let mut state = self.0.state();
        state.answering -= 1;
        state.heard_at = Instant::now();
    }
}

/// The body of one answer, until the client took all of it.
pub(crate) struct Unsent {
    seat: Arc<Seat>,
    bytes: usize,
}

impl Unsent {
    /// The client took a part of the body.
    pub(crate) fn took_part(&self) {
        self.seat.state().took_at = Instant::now();
    }
}

impl Drop for Unsent {
    fn drop(&mut self) {
        let mut state = self.seat.state();
        state.unsent -= 1;
        state.unsent_bytes -= self.bytes;
    }
}

/// The places in use of one server.
#[derive(Debug, Default)]
pub(super) struct Seats(Vec<Arc<Seat>>);

impl Seats {
    pub(super) fn add(&mut self) -> Arc<Seat> {
        let seat = Arc::new(Seat::default());
        self.0.push(Arc::clone(&seat));
        seat
    }

    /// Whether `seat` still had its place.
    pub(super) fn remove(&mut self, seat: &Arc<Seat>) -> bool {
        let place = self.0.iter().position(|used| Arc::ptr_eq(used, seat));
        place.map(|place| self.0.swap_remove(place)).is_some()
    }

    /// The bytes of the answers that wait for their clients.
    pub(super) fn unsent_bytes(&self) -> usize {
        self.0.iter().map(|seat| seat.state().unsent_bytes).sum()
    }

    /// Ends the connection with several answers waiting whose client went longest
    /// without taking a part of them; `false` when there is none.
    pub(super) fn close_most_stalled(&mut self) -> bool {
        let stalled = self
            .0
            .iter()
            .enumerate()
            .filter_map(|(place, seat)| Some((seat.stalled_since()?, place)))
            .min();
        let Some((_, place)) = stalled else {
            return false;
        };
        self.0.swap_remove(place).cut();
        true
    }

    /// Ends the connection that waits longest for its client; `false` when the
    /// server owes an answer to every one.
    pub(super) fn close_longest_waiting(&mut self) -> bool {
        loop {
            let longest = self
                .0
                .iter()
                .enumerate()
                .filter_map(|(place, seat)| Some((seat.waits_since()?, place)))
                .min();
            let Some((_, place)) = longest else {
                return false;
            };
            if self.0[place].close() {
                self.0.swap_remove(place);
                return true;
            }
        }
    }
}

/// A socket that tells the seat of its connection each time the client sends or
/// takes a byte. It is below TLS, so a handshake counts too.
pub(crate) struct Heard<S> {
    stream: S,
    seat: Arc<Seat>,
}

impl<S> Heard<S> {
    pub(crate) const fn new(stream: S, seat: Arc<Seat>) -> Self {
        Self { stream, seat }
    }

    fn wrote(&self, written: Poll<io::Result<usize>>) -> Poll<io::Result<usize>> {
        if matches!(written, Poll::Ready(Ok(count)) if count > 0) {
            self.seat.heard();
        }
        written
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for Heard<S> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buffer.filled().len();
        let read = Pin::new(&mut self.stream).poll_read(context, buffer);
        if buffer.filled().len() > before {
            self.seat.heard_from();
        }
        read
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Heard<S> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let written = Pin::new(&mut self.stream).poll_write(context, bytes);
        self.wrote(written)
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        parts: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let written = Pin::new(&mut self.stream).poll_write_vectored(context, parts);
        self.wrote(written)
    }

    fn is_write_vectored(&self) -> bool {
        self.stream.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::Seats;

    #[test]
    fn the_place_goes_from_the_connection_that_waits_longest() {
        let mut seats = Seats::default();
        let [first, second, third] = std::array::from_fn(|_| seats.add());
        first.heard();
        assert!(seats.close_longest_waiting());
        assert!(!seats.remove(&second), "the second waited longest");
        assert!(seats.close_longest_waiting());
        assert!(!seats.remove(&third));
        assert!(seats.remove(&first));
        assert!(!seats.close_longest_waiting(), "no place is in use");
    }

    #[test]
    fn a_connection_owed_an_answer_keeps_its_place() {
        let mut seats = Seats::default();
        let seat = seats.add();
        let (one, other) = (seat.answering(), seat.answering());
        assert!(one.is_some() && other.is_some());
        drop(one);
        assert!(!seats.close_longest_waiting(), "one answer is still owed");
        drop(other);
        assert!(seats.close_longest_waiting());
        assert!(seat.answering().is_none(), "the place is gone");
        assert!(!seats.remove(&Arc::clone(&seat)));
    }

    #[test]
    fn the_client_that_takes_nothing_of_several_answers_loses_its_place_first() {
        let mut seats = Seats::default();
        let (one, stalled, taking) = (seats.add(), seats.add(), seats.add());
        let hold = |seat: &Arc<super::Seat>| seat.hold(10).expect("the place is not gone");
        let single = hold(&one);
        let _stalled = (hold(&stalled), hold(&stalled));
        let taken = (hold(&taking), hold(&taking));
        taken.0.took_part();
        assert_eq!(seats.unsent_bytes(), 50);
        assert!(seats.close_most_stalled());
        assert!(stalled.is_closed() && stalled.hold(10).is_none());
        assert_eq!(seats.unsent_bytes(), 30, "its answers are not counted");
        drop(taken.0);
        assert!(!seats.close_most_stalled(), "one answer each");
        assert!(!one.is_closed() && !taking.is_closed());
        drop(single);
        assert_eq!(seats.unsent_bytes(), 10);
    }
}
