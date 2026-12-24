use std::{
    convert::Infallible,
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    task::Poll,
};

use http_body_util::{BodyExt, Full};
use hyper::{Request, Response, StatusCode, body::Bytes, service::service_fn};
use hyper_util::{
    rt::{TokioExecutor, TokioIo, TokioTimer},
    server::conn::auto,
};
use tokio_rustls::TlsAcceptor;

use bn_core_net::TcpStream;

use crate::web::{RouteOutcome, ServerState, StopPhase};
use crate::web_error::WebFailure;

pub type Handler = Arc<
    dyn Fn(&crate::web::Request, &mut crate::web::Response) -> Result<(), WebFailure> + Send + Sync,
>;

struct HandlerTaskGuard(std::sync::Arc<crate::web::HandlerTasks>);

impl Drop for HandlerTaskGuard {
    fn drop(&mut self) {
        self.0.end();
    }
}

struct HandlerAdmissionGuard(std::sync::Arc<std::sync::Mutex<ServerState>>);

impl Drop for HandlerAdmissionGuard {
    fn drop(&mut self) {
        if let Ok(mut state) = self.0.lock() {
            state.finish_handler();
        }
    }
}

#[cfg(test)]
/// Serves one already-accepted HOST.Net stream using Hyper's HTTP/1.1 and
/// HTTP/2 auto-detection. Handlers remain synchronous inside the bounded
/// `ServerState` dispatch callback.
pub(crate) fn serve_connection(
    stream: TcpStream,
    state: Arc<Mutex<ServerState>>,
) -> io::Result<()> {
    serve_connection_with_handler(stream, state, None)
}

#[cfg(test)]
pub(crate) fn serve_connection_with_handler(
    stream: TcpStream,
    state: Arc<Mutex<ServerState>>,
    handler: Option<Handler>,
) -> io::Result<()> {
    on_this_thread(serve_stream(stream, state, None, handler))
}

#[cfg(test)]
pub(crate) fn serve_tls_connection_with_handler(
    stream: TcpStream,
    state: Arc<Mutex<ServerState>>,
    config: Arc<rustls::ServerConfig>,
    handler: Option<Handler>,
) -> io::Result<()> {
    on_this_thread(serve_stream(stream, state, Some(config), handler))
}

#[cfg(test)]
fn on_this_thread(served: impl Future<Output = io::Result<()>>) -> io::Result<()> {
    tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()?
        .block_on(served)
}

/// Serves one accepted connection to its end, over TLS when `tls` is given.
pub(crate) async fn serve_stream(
    stream: TcpStream,
    state: Arc<Mutex<ServerState>>,
    tls: Option<Arc<rustls::ServerConfig>>,
    handler: Option<Handler>,
) -> io::Result<()> {
    let (options, stop_notice) = {
        let server = state
            .lock()
            .map_err(|_| io::Error::other("server state unavailable"))?;
        (server.options(), server.stop_notice())
    };
    let peer = peer_of(&stream);
    // The permit is given back after the socket closes.
    let (stream, _permit) = stream.into_std();
    stream.set_nonblocking(true)?;
    let stream = tokio::net::TcpStream::from_std(stream)?;
    let Some(config) = tls else {
        let io = TokioIo::new(stream);
        return serve_hyper_connection(io, peer, state, handler, false, options).await;
    };
    let timeout = std::time::Duration::from_millis(options.tls_handshake_ms);
    let Some(stream) = shake_hands(stream, config, timeout, stop_notice).await? else {
        return Ok(());
    };
    serve_hyper_connection(TokioIo::new(stream), peer, state, handler, true, options).await
}

/// The TLS session of a client; `None` when `Stop` began first, because it
/// asked for nothing yet.
async fn shake_hands(
    stream: tokio::net::TcpStream,
    config: Arc<rustls::ServerConfig>,
    timeout: std::time::Duration,
    stop_notice: crate::web::StopNotice,
) -> io::Result<Option<tokio_rustls::server::TlsStream<tokio::net::TcpStream>>> {
    if !crate::tls::supports_http_alpn(&config.alpn_protocols) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "TLS configuration must advertise h2 or http/1.1",
        ));
    }
    let mut handshake = std::pin::pin!(tokio::time::timeout(
        timeout,
        TlsAcceptor::from(config).accept(stream),
    ));
    let mut stop_begins = std::pin::pin!(stop_notice.reached(StopPhase::Draining));
    let shaken = std::future::poll_fn(|context| match handshake.as_mut().poll(context) {
        Poll::Ready(shaken) => Poll::Ready(Some(shaken)),
        Poll::Pending => stop_begins.as_mut().poll(context).map(|()| None),
    })
    .await;
    shaken
        .map(|shaken| {
            shaken
                .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "TLS handshake timed out"))?
                .map_err(io::Error::other)
        })
        .transpose()
}

/// The address of the client of `stream`; `None` when it is gone.
fn peer_of(stream: &TcpStream) -> Option<std::net::IpAddr> {
    let endpoint = stream.remote_endpoint().ok()?;
    Some(endpoint.address().as_std())
}

fn body_length(response: &Response<Full<Bytes>>) -> usize {
    let exact = hyper::body::Body::size_hint(response.body()).exact();
    usize::try_from(exact.unwrap_or(0)).unwrap_or(0)
}

/// What ends a connection that Hyper serves.
type ServeError = Box<dyn std::error::Error + Send + Sync>;

/// `error` as the input or output error that ended a connection: of the kind
/// `TimedOut` when the client was too slow to ask.
fn connection_failure(error: ServeError) -> io::Error {
    let error = match error.downcast::<io::Error>() {
        Ok(error) => return *error,
        Err(error) => error,
    };
    let too_slow = error
        .downcast_ref::<hyper::Error>()
        .is_some_and(hyper::Error::is_timeout);
    if too_slow {
        return io::Error::new(io::ErrorKind::TimedOut, error);
    }
    io::Error::other(error)
}

/// Whether `error` is the end a stop gives a connection that asked for nothing
/// yet, which is no failure.
fn ended_by_stop(error: &(dyn std::error::Error + 'static)) -> bool {
    error
        .downcast_ref::<io::Error>()
        .is_some_and(|error| error.kind() == io::ErrorKind::Interrupted)
}

/// Serves `connection` to its end, which `Stop` brings: at once when nothing was
/// `asked` on it, after the answers it owes otherwise, and as it is when the time
/// is over. One that asked for nothing by `patience` has timed out. `finish` tells
/// the connection to take no other request.
async fn until_stopped<C>(
    mut connection: std::pin::Pin<&mut C>,
    finish: impl Fn(std::pin::Pin<&mut C>),
    asked: &AtomicBool,
    patience: tokio::time::Instant,
    stop_notice: crate::web::StopNotice,
) -> Result<(), ServeError>
where
    C: Future<Output = Result<(), ServeError>>,
{
    let mut stop_begins = std::pin::pin!(stop_notice.clone().reached(StopPhase::Draining));
    let mut time_is_over = std::pin::pin!(stop_notice.reached(StopPhase::Cutting));
    let mut patience_is_over = std::pin::pin!(tokio::time::sleep_until(patience));
    let mut stopping = false;
    std::future::poll_fn(|context| {
        if !stopping && stop_begins.as_mut().poll(context).is_ready() {
            stopping = true;
            if !asked.load(Ordering::Acquire) {
                return Poll::Ready(Ok(()));
            }
            // Writes the answers of the requests it has, then ends.
            finish(connection.as_mut());
        }
        if stopping && time_is_over.as_mut().poll(context).is_ready() {
            return Poll::Ready(Ok(()));
        }
        match connection.as_mut().poll(context) {
            Poll::Ready(Err(error)) if ended_by_stop(error.as_ref()) => Poll::Ready(Ok(())),
            Poll::Ready(served) => Poll::Ready(served),
            // Looked at after the connection, which may have just asked.
            Poll::Pending if !asked.load(Ordering::Acquire) => patience_is_over
                .as_mut()
                .poll(context)
                .map(|()| Err(io::Error::from(io::ErrorKind::TimedOut).into())),
            Poll::Pending => Poll::Pending,
        }
    })
    .await
}

async fn serve_hyper_connection<I>(
    io: I,
    peer: Option<std::net::IpAddr>,
    state: Arc<Mutex<ServerState>>,
    handler: Option<Handler>,
    secure_transport: bool,
    options: crate::web::ServerOptions,
) -> io::Result<()>
where
    I: hyper::rt::Read + hyper::rt::Write + Unpin + Send + 'static,
{
    let mut builder = auto::Builder::new(TokioExecutor::new());
    let connection_timeout = std::time::Duration::from_millis(options.connection_total_ms);
    // One instant bounds the connection and any handler it runs. A handler
    // deadline measured from the handler start would always fall after the
    // connection deadline, which then closed the connection with no response
    // instead of the `408` below. With the same instant, `Timeout` polls the
    // connection (and so the timed-out handler) before its own timer.
    let opened = tokio::time::Instant::now();
    let deadline = opened + connection_timeout;
    let header_timeout = std::time::Duration::from_millis(options.header_read_ms);
    let idle_timeout = std::time::Duration::from_millis(options.idle_keep_alive_ms);
    let (serial_gate, active_handler_tasks, stop_notice) = {
        let server = state
            .lock()
            .map_err(|_| io::Error::other("server state unavailable"))?;
        let tasks = server.active_handler_tasks();
        (server.serial_gate(), tasks, server.stop_notice())
    };
    // Whether a request came: `Stop` lets this connection answer it.
    let asked = Arc::new(AtomicBool::new(false));
    let asks = Arc::clone(&asked);
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(header_timeout);
    builder
        .http2()
        .timer(TokioTimer::new())
        .keep_alive_interval(idle_timeout)
        .keep_alive_timeout(idle_timeout);
    let service = service_fn(move |request: Request<hyper::body::Incoming>| {
        let state = Arc::clone(&state);
        let handler = handler.clone();
        let request_options = options.clone();
        let serial_gate = std::sync::Arc::clone(&serial_gate);
        let active_handler_tasks = std::sync::Arc::clone(&active_handler_tasks);
        asks.store(true, Ordering::Release);
        async move {
            let started = std::time::Instant::now();
            let request_id =
                crate::web_state::new_request_id(&crate::web_state::SystemEntropy).ok();
            let method = request.method().as_str().to_string();
            let path = request.uri().path().to_string();
            let protocol = match request.version() {
                hyper::Version::HTTP_2 => "HTTP/2",
                _ => "HTTP/1.1",
            };
            let remote = peer.map_or_else(|| "-".to_owned(), |addr| addr.to_string());
            let mut response = route_response(
                request,
                peer,
                secure_transport,
                &state,
                handler,
                request_options,
                deadline,
                serial_gate,
                active_handler_tasks,
            )
            .await;
            if let Some(request_id) = &request_id {
                response.headers_mut().insert(
                    "x-request-id",
                    hyper::header::HeaderValue::from_str(request_id)
                        .expect("request IDs use only ASCII hex"),
                );
            }
            apply_default_security_headers(&mut response, secure_transport);
            let status = response.status().as_u16();
            let body_bytes = body_length(&response);
            if let Ok(mut server) = state.lock() {
                server.log_access(crate::web::AccessLogRecord {
                    remote,
                    method,
                    path,
                    protocol: protocol.to_owned(),
                    status: i64::from(status),
                    bytes: i64::try_from(body_bytes).unwrap_or(i64::MAX),
                    duration_ms: crate::web::elapsed_ms(started),
                    request_id: request_id.unwrap_or_default(),
                    ..crate::web::AccessLogRecord::default()
                });
            }
            Ok::<_, Infallible>(response)
        }
    });
    let mut connection = std::pin::pin!(builder.serve_connection(io, service));
    let served = until_stopped(
        connection.as_mut(),
        |connection| connection.graceful_shutdown(),
        &asked,
        opened + header_timeout,
        stop_notice,
    );
    tokio::time::timeout_at(deadline, served)
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "connection deadline exceeded"))?
        .map_err(connection_failure)
}

fn apply_default_security_headers(response: &mut Response<Full<Bytes>>, secure_transport: bool) {
    response.headers_mut().insert(
        "x-content-type-options",
        hyper::header::HeaderValue::from_static("nosniff"),
    );
    if secure_transport {
        response.headers_mut().insert(
            "strict-transport-security",
            hyper::header::HeaderValue::from_static("max-age=31536000"),
        );
    }
}

/// Told to a request that `Stop` finds waiting for its turn or its body.
fn server_stopping() -> Response<Full<Bytes>> {
    response(StatusCode::SERVICE_UNAVAILABLE, "server is stopping")
}

fn state_unavailable() -> Response<Full<Bytes>> {
    response(
        StatusCode::INTERNAL_SERVER_ERROR,
        "server state unavailable",
    )
}

/// Why a request body was not read to its end.
enum BodyRefusal {
    Invalid,
    /// Past the bytes one body may have.
    TooLarge(usize),
    /// Past the bytes the server holds of all its bodies.
    ServerFull,
}

/// The bytes of `body`. Each part is counted before it is kept, against the
/// `maximum` of one body and the `share` of all the bodies of the server.
async fn read_body(
    mut body: hyper::body::Incoming,
    maximum: usize,
    share: &mut bn_provider_abi::budget::Share,
) -> Result<Vec<u8>, BodyRefusal> {
    // At least the `Content-Length`; zero for a body of unknown length.
    let announced = hyper::body::Body::size_hint(&body).lower();
    if usize::try_from(announced).map_or(true, |announced| announced > maximum) {
        return Err(BodyRefusal::TooLarge(maximum));
    }
    let mut bytes = Vec::new();
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| BodyRefusal::Invalid)?;
        let Some(part) = frame.data_ref() else {
            continue;
        };
        if part.len() > maximum - bytes.len() {
            return Err(BodyRefusal::TooLarge(maximum));
        }
        share
            .grow(part.len())
            .map_err(|_| BodyRefusal::ServerFull)?;
        bytes.extend_from_slice(part);
    }
    Ok(bytes)
}

#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
async fn route_response(
    request: Request<hyper::body::Incoming>,
    peer: Option<std::net::IpAddr>,
    secure_transport: bool,
    state: &Arc<Mutex<ServerState>>,
    handler: Option<Handler>,
    options: crate::web::ServerOptions,
    deadline: tokio::time::Instant,
    serial_gate: std::sync::Arc<tokio::sync::Semaphore>,
    active_handler_tasks: std::sync::Arc<crate::web::HandlerTasks>,
) -> Response<Full<Bytes>> {
    let (parts, body) = request.into_parts();
    let Some(peer) = peer else {
        return response(StatusCode::BAD_REQUEST, "peer address unavailable");
    };
    // Counted before any other work, so nothing a client asks for is free.
    let forwarded = parts
        .headers
        .get("x-forwarded-for")
        .and_then(|value| value.to_str().ok());
    let client = crate::web::effective_client_address(peer, forwarded, options.trusted_proxy);
    match state.lock().map(|mut server| server.admit_client(client)) {
        Ok(true) => {}
        Ok(false) => {
            return response_with_retry_after(
                StatusCode::TOO_MANY_REQUESTS,
                crate::web::RATE_LIMIT_EXCEEDED,
                1,
            );
        }
        Err(_) => return state_unavailable(),
    }
    let header_bytes = parts
        .headers
        .iter()
        .map(|(name, value)| name.as_str().len().saturating_add(value.as_bytes().len()))
        .sum::<usize>();
    if parts.headers.len() > options.max_header_fields
        || header_bytes > options.max_header_bytes
        || parts.uri.to_string().len() > options.max_target_bytes
    {
        return response(
            StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
            "request headers or target exceed configured bounds",
        );
    }
    let Ok(mut share) = state.lock().map(|server| server.body_share()) else {
        return state_unavailable();
    };
    let Ok(stop_notice) = state.lock().map(|server| server.stop_notice()) else {
        return state_unavailable();
    };
    let body = {
        let mut read = std::pin::pin!(tokio::time::timeout(
            std::time::Duration::from_millis(options.body_read_ms),
            read_body(body, options.max_body_bytes, &mut share),
        ));
        let mut stop_begins = std::pin::pin!(stop_notice.reached(StopPhase::Draining));
        std::future::poll_fn(|context| match read.as_mut().poll(context) {
            Poll::Ready(read) => Poll::Ready(Some(read)),
            Poll::Pending => stop_begins.as_mut().poll(context).map(|()| None),
        })
        .await
    };
    let Some(body) = body else {
        return server_stopping();
    };
    let body = match body {
        Ok(Ok(body)) => body,
        Ok(Err(BodyRefusal::Invalid)) => {
            return response(StatusCode::BAD_REQUEST, "invalid request body");
        }
        Ok(Err(BodyRefusal::TooLarge(limit))) => {
            let too_large = WebFailure::TooLarge {
                what: crate::web_error::SizeLimit::RequestBody,
                limit,
            };
            return response(StatusCode::PAYLOAD_TOO_LARGE, &too_large.message());
        }
        Ok(Err(BodyRefusal::ServerFull)) => {
            if let Ok(mut server) = state.lock() {
                server.record_request_failure(false);
            }
            return response(
                StatusCode::SERVICE_UNAVAILABLE,
                crate::catalog::text("server.bodies_in_flight"),
            );
        }
        Err(_) => return response(StatusCode::REQUEST_TIMEOUT, "request body timed out"),
    };
    let Ok(body) = String::from_utf8(body) else {
        return response(StatusCode::BAD_REQUEST, "request body is not UTF-8");
    };
    let target = parts
        .uri
        .path_and_query()
        .map_or_else(|| parts.uri.path().to_owned(), ToString::to_string);
    let Ok(headers) = parts
        .headers
        .iter()
        .map(|(name, value)| {
            value
                .to_str()
                .map(|value| (name.as_str().to_owned(), value.to_owned()))
                .map_err(|_| ())
        })
        .collect::<Result<Vec<_>, _>>()
    else {
        return response(StatusCode::BAD_REQUEST, "invalid request header");
    };
    let Ok(mut request) =
        crate::web::Request::new(parts.method.as_str(), &target, headers, &body, peer)
    else {
        return response(StatusCode::BAD_REQUEST, "invalid request");
    };
    request.secure = secure_transport;
    request.body_share = Some(Arc::new(share));
    let mut params = Vec::new();
    let (status, allow, matched) = {
        let Ok(mut state) = state.lock() else {
            return state_unavailable();
        };
        let mut status = StatusCode::NOT_FOUND;
        let mut allow = None;
        let mut matched = false;
        let path = request.target.path.as_str();
        let method = request.method.as_str();
        let dispatch_result = state.dispatch_admitted(method, path, |outcome| {
            (status, allow) = route_status(method, &outcome);
            if let RouteOutcome::Matched(_, found) = &outcome {
                matched = true;
                params = crate::web::sorted_params(found);
            }
        });
        if dispatch_result.is_err() {
            status = StatusCode::SERVICE_UNAVAILABLE;
            state.record_request_failure(false);
        }
        (status, allow, matched)
    };
    request.params = params;
    let (queue, sessions) = {
        let server = state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (server.queue(), server.sessions())
    };
    if let Some(table) = &sessions {
        let Ok(cookie) = request.cookie(crate::web::sessions::SESSION_COOKIE) else {
            return response(
                StatusCode::REQUEST_HEADER_FIELDS_TOO_LARGE,
                crate::catalog::text("server.too_many_cookies"),
            );
        };
        let cookie = cookie.map(str::to_owned);
        request.session = Some(crate::web::sessions::RequestSession::begin(
            table,
            cookie.as_deref(),
        ));
    }
    if matched && let Some(handler) = handler {
        if let Some(queue) = queue {
            return run_on_queue(
                &queue,
                handler,
                request,
                state,
                deadline,
                &active_handler_tasks,
            )
            .await;
        }
        return run_serially(
            handler,
            request,
            state,
            deadline,
            &serial_gate,
            &active_handler_tasks,
        )
        .await;
    }
    if !matched {
        let static_mount_data = {
            let server = state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            server.match_static_mount(request.target.path.as_str()).map(
                |(mount, subpath, opener)| {
                    (
                        mount.clone(),
                        subpath.to_owned(),
                        std::sync::Arc::clone(opener),
                    )
                },
            )
        };
        if let Some((mount, subpath, opener)) = static_mount_data {
            return serve_mount(
                mount,
                target,
                subpath,
                request,
                options.max_body_bytes,
                opener,
            )
            .await;
        }
    }
    let body = match status {
        StatusCode::NOT_FOUND => "not found",
        StatusCode::METHOD_NOT_ALLOWED => "method not allowed",
        _ => "",
    };
    response_with_allow(status, body, allow.as_deref())
}

/// The file of `mount` that `request` asks for, read off the transport threads,
/// so a slow disk holds only its own client.
async fn serve_mount(
    mount: crate::web::StaticMount,
    target: String,
    subpath: String,
    request: crate::web::Request,
    max_body_bytes: usize,
    opener: crate::web::SharedOpener,
) -> Response<Full<Bytes>> {
    let served = tokio::task::spawn_blocking(move || {
        let condition = |name: &str| {
            let values = request.header(name).ok()?;
            values.get(0).map(str::to_owned)
        };
        crate::web::serve_static_file(
            &mount,
            &target,
            &subpath,
            &request.method,
            condition("If-None-Match").as_deref(),
            condition("If-Modified-Since").as_deref(),
            max_body_bytes,
            opener.as_ref(),
        )
    })
    .await;
    static_outcome_to_response(
        served.unwrap_or_else(|error| {
            crate::web::StaticServeOutcome::InternalError(error.to_string())
        }),
    )
}

fn static_outcome_to_response(outcome: crate::web::StaticServeOutcome) -> Response<Full<Bytes>> {
    match outcome {
        crate::web::StaticServeOutcome::Ok {
            status,
            content_type,
            content_length,
            etag,
            last_modified,
            body,
        } => {
            let mut res = Response::builder()
                .status(StatusCode::from_u16(status).unwrap_or(StatusCode::OK))
                .body(Full::new(Bytes::from(body)))
                .unwrap_or_else(|_| Response::new(Full::new(Bytes::new())));
            let headers = res.headers_mut();
            if let Ok(v) = hyper::header::HeaderValue::from_str(content_type) {
                headers.insert(hyper::header::CONTENT_TYPE, v);
            }
            if let Ok(v) = hyper::header::HeaderValue::from_str(&content_length.to_string()) {
                headers.insert(hyper::header::CONTENT_LENGTH, v);
            }
            if let Ok(v) = hyper::header::HeaderValue::from_str(&etag) {
                headers.insert(hyper::header::ETAG, v);
            }
            if let Ok(v) = hyper::header::HeaderValue::from_str(&last_modified) {
                headers.insert(hyper::header::LAST_MODIFIED, v);
            }
            res
        }
        crate::web::StaticServeOutcome::NotModified {
            etag,
            last_modified,
        } => {
            let mut res = Response::builder()
                .status(StatusCode::NOT_MODIFIED)
                .body(Full::new(Bytes::new()))
                .unwrap_or_else(|_| Response::new(Full::new(Bytes::new())));
            let headers = res.headers_mut();
            if let Ok(v) = hyper::header::HeaderValue::from_str(&etag) {
                headers.insert(hyper::header::ETAG, v);
            }
            if let Ok(v) = hyper::header::HeaderValue::from_str(&last_modified) {
                headers.insert(hyper::header::LAST_MODIFIED, v);
            }
            res
        }
        crate::web::StaticServeOutcome::MethodNotAllowed => response_with_allow(
            StatusCode::METHOD_NOT_ALLOWED,
            "method not allowed",
            Some("GET, HEAD"),
        ),
        crate::web::StaticServeOutcome::BadRequest(msg) => response(StatusCode::BAD_REQUEST, msg),
        crate::web::StaticServeOutcome::PayloadTooLarge => response(
            StatusCode::PAYLOAD_TOO_LARGE,
            "static file exceeds configured body limit",
        ),
        crate::web::StaticServeOutcome::NotFound => response(StatusCode::NOT_FOUND, "not found"),
        crate::web::StaticServeOutcome::Forbidden => response(StatusCode::FORBIDDEN, "forbidden"),
        crate::web::StaticServeOutcome::InternalError(_) => {
            response(StatusCode::INTERNAL_SERVER_ERROR, "internal server error")
        }
    }
}

/// The response a handler built, with the session cookie its session work
/// needs, committed for the request method.
fn finish_handler_response(
    request: &crate::web::Request,
    mut application_response: crate::web::Response,
) -> Response<Full<Bytes>> {
    if let Some(session) = &request.session
        && session.apply(&mut application_response).is_err()
    {
        return response(
            StatusCode::INTERNAL_SERVER_ERROR,
            crate::catalog::text("response.session_cookie_failed"),
        );
    }
    if application_response
        .finish_for_method(&request.method)
        .is_err()
    {
        return response(StatusCode::INTERNAL_SERVER_ERROR, "response commit failed");
    }
    response_from_web(application_response)
}

/// Runs the handler of a server without a queue: one handler at a time
/// (`bnweb.md`, "Server lifecycle"), off the transport threads. A request
/// waits for its turn while `pendingWork` admits it; past the deadline it
/// answers `408`, and once `Stop` began, `503`.
async fn run_serially(
    handler: Handler,
    request: crate::web::Request,
    state: &Arc<Mutex<ServerState>>,
    deadline: tokio::time::Instant,
    serial_gate: &std::sync::Arc<tokio::sync::Semaphore>,
    active_handler_tasks: &std::sync::Arc<crate::web::HandlerTasks>,
) -> Response<Full<Bytes>> {
    let record = |timed_out: bool| {
        if let Ok(mut server) = state.lock() {
            server.record_request_failure(timed_out);
        }
    };
    let admitted = state
        .lock()
        .is_ok_and(|mut server| server.try_begin_handler().is_ok());
    if !admitted {
        record(false);
        return response(StatusCode::SERVICE_UNAVAILABLE, "handler queue is full");
    }
    let _handler_admission = HandlerAdmissionGuard(std::sync::Arc::clone(state));
    let turn =
        match tokio::time::timeout_at(deadline, std::sync::Arc::clone(serial_gate).acquire_owned())
            .await
        {
            Ok(Ok(turn)) => turn,
            Ok(Err(_)) => {
                record(false);
                return server_stopping();
            }
            Err(_) => {
                record(true);
                return response(StatusCode::REQUEST_TIMEOUT, "handler timed out");
            }
        };
    active_handler_tasks.begin();
    let task_guard = HandlerTaskGuard(std::sync::Arc::clone(active_handler_tasks));
    let task_request = request.clone();
    // The turn is held until the handler returns, even past the deadline.
    let handler_result = tokio::time::timeout_at(
        deadline,
        tokio::task::spawn_blocking(move || {
            let _task_guard = task_guard;
            let _turn = turn;
            let mut application_response = crate::web::Response::new();
            application_response.secure = task_request.secure;
            let result = handler(&task_request, &mut application_response);
            (result, application_response)
        }),
    )
    .await;
    match handler_result {
        Ok(Ok((Ok(()), application_response))) => {
            finish_handler_response(&request, application_response)
        }
        Ok(Ok((Err(_), _)) | Err(_)) => {
            record(false);
            response(StatusCode::INTERNAL_SERVER_ERROR, "handler failed")
        }
        Err(_) => {
            record(true);
            response(StatusCode::REQUEST_TIMEOUT, "handler timed out")
        }
    }
}
/// Runs the handler as one task of the program's `BNDispatch` queue
/// (`Server.UseQueue`): at most its workers at once, each in its own program
/// copy. A full or closed queue answers `503`; past the deadline, `408`.
async fn run_on_queue(
    queue: &bn_provider_abi::shared_queue::SharedQueueHandle,
    handler: Handler,
    request: crate::web::Request,
    state: &Arc<Mutex<ServerState>>,
    deadline: tokio::time::Instant,
    active_handler_tasks: &std::sync::Arc<crate::web::HandlerTasks>,
) -> Response<Full<Bytes>> {
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let task_request = request.clone();
    // Counted until the task ends or is dropped unrun, so `Stop` waits for it.
    active_handler_tasks.begin();
    let task_guard = HandlerTaskGuard(std::sync::Arc::clone(active_handler_tasks));
    let submitted = queue.submit("BNWeb handler", move || {
        let _task_guard = task_guard;
        let mut application_response = crate::web::Response::new();
        application_response.secure = task_request.secure;
        let result = handler(&task_request, &mut application_response);
        let _ = sender.send((result, application_response));
    });
    let record = |timed_out: bool| {
        if let Ok(mut server) = state.lock() {
            server.record_request_failure(timed_out);
        }
    };
    if submitted.is_err() {
        record(false);
        return response(StatusCode::SERVICE_UNAVAILABLE, "handler queue is full");
    }
    match tokio::time::timeout_at(deadline, receiver).await {
        Ok(Ok((Ok(()), application_response))) => {
            finish_handler_response(&request, application_response)
        }
        Ok(Ok((Err(_), _))) => {
            record(false);
            response(StatusCode::INTERNAL_SERVER_ERROR, "handler failed")
        }
        // The task was cancelled with the queue: it never ran.
        Ok(Err(_)) => {
            record(false);
            response(
                StatusCode::SERVICE_UNAVAILABLE,
                crate::catalog::text("queue.closed"),
            )
        }
        Err(_) => {
            record(true);
            response(StatusCode::REQUEST_TIMEOUT, "handler timed out")
        }
    }
}

fn response_from_web(web_response: crate::web::Response) -> Response<Full<Bytes>> {
    let mut builder = Response::builder().status(web_response.status);
    for (name, value) in web_response.headers {
        builder = builder.header(name, value);
    }
    builder
        .body(Full::new(Bytes::from(web_response.body)))
        .unwrap_or_else(|_| response(StatusCode::INTERNAL_SERVER_ERROR, "invalid response"))
}

fn route_status(method: &str, outcome: &RouteOutcome<'_>) -> (StatusCode, Option<String>) {
    match outcome {
        RouteOutcome::Matched(_, _) => (StatusCode::OK, None),
        RouteOutcome::MethodNotAllowed(methods) if method == "OPTIONS" => {
            (StatusCode::NO_CONTENT, Some(methods.join(", ")))
        }
        RouteOutcome::MethodNotAllowed(methods) => {
            (StatusCode::METHOD_NOT_ALLOWED, Some(methods.join(", ")))
        }
        RouteOutcome::NotFound => (StatusCode::NOT_FOUND, None),
    }
}

fn response(status: StatusCode, body: &str) -> Response<Full<Bytes>> {
    response_with_allow(status, body, None)
}

fn response_with_allow(
    status: StatusCode,
    body: &str,
    allow: Option<&str>,
) -> Response<Full<Bytes>> {
    let mut builder = Response::builder()
        .status(status)
        .header("content-length", body.len());
    if let Some(allow) = allow {
        builder = builder.header("allow", allow);
    }
    builder
        .body(Full::new(Bytes::copy_from_slice(body.as_bytes())))
        .unwrap_or_else(|_| Response::new(Full::new(Bytes::new())))
}

fn response_with_retry_after(
    status: StatusCode,
    body: &str,
    retry_after: u64,
) -> Response<Full<Bytes>> {
    Response::builder()
        .status(status)
        .header("content-length", body.len())
        .header("retry-after", retry_after)
        .body(Full::new(Bytes::copy_from_slice(body.as_bytes())))
        .unwrap_or_else(|_| Response::new(Full::new(Bytes::new())))
}

mod client;
#[cfg(test)]
mod deadline_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
use client::*;
pub use client::{
    client_transfer_with_options, client_transfer_with_policy, client_transfer_with_policy_bounded,
};
