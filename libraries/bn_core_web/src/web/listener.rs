// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The transport of a running server: the thread that accepts connections, and
//! the runtime that serves each one as a task, so a connection that waits holds
//! no thread.

use std::io;
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::Duration;

use tokio::runtime::{Handle, Runtime};

use super::seats::Seat;
use super::{ServerOptions, ServerState, locked};
use crate::web_error::WebFailure;

/// How long the listener waits for a client before it looks for a stop.
const ACCEPT_WAIT: Duration = Duration::from_millis(25);

/// How long the listener rests after an accept that failed. The process had no
/// socket left, or the client gave up: the next one may be served.
const ACCEPT_RETRY: Duration = Duration::from_millis(25);

/// The threads that serve the connections of one server.
#[derive(Debug)]
pub(super) struct ServerRuntime(Option<Runtime>);

impl ServerRuntime {
    fn new(threads: usize) -> io::Result<(Self, Handle)> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(threads)
            .thread_name("bnweb-worker")
            .enable_io()
            .enable_time()
            .build()?;
        let tasks = runtime.handle().clone();
        Ok((Self(Some(runtime)), tasks))
    }
}

impl Drop for ServerRuntime {
    /// Does not wait: the last owner of the server may be one of its own tasks,
    /// where waiting for a runtime panics. A server that stopped has no
    /// connection left here.
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

/// The place of one connection in the limit of its server, given back when the
/// connection ends, also by a panic.
pub(super) struct ConnectionPlace {
    server: Arc<Mutex<ServerState>>,
    seat: Arc<Seat>,
}

impl ConnectionPlace {
    /// `None` when the server has no place left or takes no more connections.
    pub(super) fn take(server: &Arc<Mutex<ServerState>>) -> Option<Self> {
        let seat = locked(server).take_seat()?;
        Some(Self {
            server: Arc::clone(server),
            seat,
        })
    }
}

impl Drop for ConnectionPlace {
    fn drop(&mut self) {
        locked(&self.server).leave_seat(&self.seat);
    }
}

/// Held by the listener thread: a panic there leaves the server failed, so its
/// status does not say that it still accepts.
pub(super) struct ListenerGuard(pub(super) Arc<Mutex<ServerState>>);

impl Drop for ListenerGuard {
    fn drop(&mut self) {
        if std::thread::panicking() {
            locked(&self.0).mark_failed();
        }
    }
}

/// Undoes a start that failed, also by a panic: the server can be started again.
struct StartAttempt(Option<Arc<Mutex<ServerState>>>);

impl StartAttempt {
    fn succeeded(mut self) {
        self.0 = None;
    }
}

impl Drop for StartAttempt {
    fn drop(&mut self) {
        if let Some(server) = &self.0 {
            locked(server).undo_start();
        }
    }
}

/// Serves `stream` to its end, or until its place goes to another connection,
/// which counts as a client that was too slow; the socket closes before its place is given back.
async fn serve(
    stream: bn_core_net::TcpStream,
    place: ConnectionPlace,
    tls: Option<Arc<rustls::ServerConfig>>,
    handler: crate::http::Handler,
) {
    let served = {
        let mut serving = std::pin::pin!(crate::http::serve_stream(
            stream,
            Arc::clone(&place.server),
            Arc::clone(&place.seat),
            tls,
            Some(handler),
        ));
        let mut closed = std::pin::pin!(place.seat.closed());
        std::future::poll_fn(|context| match serving.as_mut().poll(context) {
            Poll::Ready(served) => Poll::Ready(served),
            // Looked at after the connection, which may have an answer to write.
            Poll::Pending => closed
                .as_mut()
                .poll(context)
                .map(|()| Err(io::ErrorKind::TimedOut.into())),
        })
        .await
    };
    if let Err(error) = served {
        locked(&place.server).record_connection_error(error.kind() == io::ErrorKind::TimedOut);
    }
}

/// Binds the endpoint `address` and `port` name.
pub fn listen(
    address: &str,
    port: i32,
    options: &ServerOptions,
) -> Result<bn_core_net::TcpListener, WebFailure> {
    let invalid = |key| WebFailure::InvalidArgument(crate::catalog::text(key).into());
    let address =
        bn_core_net::Address::parse(address).map_err(|_| invalid("server.invalid_address"))?;
    let port = u16::try_from(port).map_err(|_| invalid("server.port_out_of_range"))?;
    let endpoint = bn_core_net::Endpoint::new(address, port);
    bn_core_net::TcpListener::bind_with_backlog(endpoint, options.backlog)
        .map_err(|error| crate::web_error::listen_failure(&error))
}

/// Starts the transport of a started server: its runtime and the thread that
/// accepts from `listener`. A server whose transport fails is not started.
pub fn spawn_listener_thread(
    state: &Arc<Mutex<ServerState>>,
    listener: bn_core_net::TcpListener,
    handler: crate::http::Handler,
    tls_config: Option<Arc<rustls::ServerConfig>>,
) -> Result<(), WebFailure> {
    let attempt = StartAttempt(Some(Arc::clone(state)));
    let accept_state = Arc::clone(state);
    let (exit_notice, threads) = {
        let server = locked(state);
        if server.has_listener() {
            return Err(WebFailure::ServerAlreadyStarted);
        }
        (
            server.drain_signal().notify_on_drop(),
            server.options().worker_count,
        )
    };
    let (runtime, tasks) = ServerRuntime::new(threads).map_err(|_| {
        WebFailure::Unavailable(crate::catalog::text("server.runtime_failed").into())
    })?;
    let thread_name = if tls_config.is_some() {
        "bnweb-tls-listener"
    } else {
        "bnweb-listener"
    };
    let accepting = std::thread::Builder::new()
        .name(thread_name.into())
        .spawn(move || {
            let _exit_notice = exit_notice;
            let _guard = ListenerGuard(Arc::clone(&accept_state));
            while !locked(&accept_state).is_stopping() {
                match listener.accept_timeout(ACCEPT_WAIT) {
                    Ok(Some(stream)) => {
                        // Without a place, the stream closes here.
                        if let Some(place) = ConnectionPlace::take(&accept_state) {
                            tasks.spawn(serve(
                                stream,
                                place,
                                tls_config.clone(),
                                Arc::clone(&handler),
                            ));
                        }
                    }
                    Ok(None) => {}
                    Err(_) => std::thread::sleep(ACCEPT_RETRY),
                }
            }
        })
        .map_err(|_| {
            WebFailure::Unavailable(crate::catalog::text("server.listener_spawn_failed").into())
        })?;
    let mut server = locked(state);
    server.install_runtime(runtime);
    server.install_listener(accepting);
    drop(server);
    attempt.succeeded();
    Ok(())
}
