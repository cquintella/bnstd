// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! One client transfer for both backends. A `BNWeb.Client` verb describes a
//! [`Transfer`]; the rules it is held to (the `maximum` a program passes, the
//! content type merged into its headers, the policy of a client without one,
//! the multipart body of a form) live here, and the two adapters only turn
//! handles and values into a `Transfer` and its outcome back into theirs.

use super::{ClientReply, EgressPolicy, Form};
use crate::web_error::{SizeLimit, WebFailure};

/// The prefix of a random boundary between the parts of a multipart form body.
const FORM_BOUNDARY_PREFIX: &str = "----BNWebFormBoundary";
/// The header a body's media type travels in.
const CONTENT_TYPE: &str = "content-type";
/// The name a file part gets when its path has none.
const DEFAULT_FILE_NAME: &str = "file";

/// One outbound exchange, as a `BNWeb.Client` verb describes it.
#[derive(Debug)]
pub struct Transfer<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub body: &'a [u8],
    /// The media type of `body`, sent unless `headers` already names one.
    pub content_type: Option<&'a str>,
    pub headers: Vec<(String, String)>,
    /// The `maximum` the program passed, unchecked.
    pub maximum: i64,
    /// The client's policy; `None` is a client without one, which connects to
    /// any resolved destination.
    pub policy: Option<&'a EgressPolicy>,
    /// Optional per-client runtime options (proxy, retry, address family, TLS).
    pub options: Option<&'a crate::web_abi::client_options::ClientOptions>,
}

/// What a transfer leaves for the access log of its client.
#[derive(Debug, Default)]
pub struct ClientAccess {
    pub status: i64,
    pub bytes: i64,
    pub duration_ms: i64,
    pub headers: Vec<(String, String)>,
}

/// The outcome of a [`Transfer`]: the reply or its failure, and the access
/// record when the exchange was attempted.
#[derive(Debug)]
pub struct TransferOutcome {
    pub result: Result<ClientReply, WebFailure>,
    pub access: Option<ClientAccess>,
}

impl Transfer<'_> {
    /// Performs the exchange. A `maximum` outside its bounds fails before any
    /// connection and leaves no access record.
    #[must_use]
    pub fn run(self) -> TransferOutcome {
        let maximum = match body_maximum(self.maximum) {
            Ok(maximum) => maximum,
            Err(failure) => {
                return TransferOutcome {
                    result: Err(failure),
                    access: None,
                };
            }
        };
        let headers = with_content_type(self.headers, self.content_type);
        let default_policy = EgressPolicy::default();
        let policy = self.policy.unwrap_or(&default_policy);
        let started = std::time::Instant::now();
        let outcome = crate::http::client_transfer_with_options(
            self.method,
            self.url,
            self.body,
            &headers,
            policy,
            maximum,
            self.options,
        );
        let duration_ms = super::elapsed_ms(started);
        let access = match &outcome {
            Ok(reply) => ClientAccess {
                status: i64::from(reply.status),
                bytes: i64::try_from(reply.body.len()).unwrap_or(i64::MAX),
                duration_ms,
                headers: reply.headers.clone(),
            },
            Err(_) => ClientAccess {
                duration_ms,
                ..ClientAccess::default()
            },
        };
        let result = outcome.and_then(|reply| {
            if reply.body.len() > maximum {
                Err(WebFailure::BodyLimitExceeded(format!(
                    "{}/{maximum}",
                    reply.body.len()
                )))
            } else {
                Ok(reply)
            }
        });
        TransferOutcome {
            result,
            access: Some(access),
        }
    }
}

/// The `maximum` of a reply body: negative is `INVALID_ARGUMENT`; above the
/// configured response body limit is `LIMIT`.
///
/// # Errors
///
/// The failure of a `maximum` outside `0..=max_response_body_bytes`.
pub fn body_maximum(maximum: i64) -> Result<usize, WebFailure> {
    let limit = crate::web_limits().max_response_body_bytes;
    let maximum = usize::try_from(maximum).map_err(|_| {
        WebFailure::InvalidArgument(crate::catalog::text("client.negative_maximum").into())
    })?;
    if maximum > limit {
        return Err(WebFailure::TooLarge {
            what: SizeLimit::BodyMaximum,
            limit,
        });
    }
    Ok(maximum)
}

/// Checks the bytes of a file and a reply together against the `maximum`.
///
/// # Errors
///
/// `BODY_LIMIT_EXCEEDED` when `total` passes `maximum`.
pub fn check_body_total(total: usize, maximum: usize) -> Result<(), WebFailure> {
    if total > maximum {
        return Err(WebFailure::BodyLimitExceeded(format!("{total}/{maximum}")));
    }
    Ok(())
}

/// `headers` with `content_type` added unless one of them already names the
/// media type.
#[must_use]
pub fn with_content_type(
    mut headers: Vec<(String, String)>,
    content_type: Option<&str>,
) -> Vec<(String, String)> {
    if let Some(content_type) = content_type
        && !headers
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case(CONTENT_TYPE))
    {
        headers.push((CONTENT_TYPE.into(), content_type.into()));
    }
    headers
}

impl Form {
    /// The `multipart/form-data` body of the form and its content type.
    ///
    /// # Errors
    ///
    /// Returns [`WebFailure`] when entropy is unavailable, a file part cannot
    /// be read under the active filesystem policy, or the form body exceeds the
    /// configured request body limit.
    pub fn multipart_with<F>(&self, mut read_file: F) -> Result<(Vec<u8>, String), WebFailure>
    where
        F: FnMut(&str, usize) -> Result<Vec<u8>, WebFailure>,
    {
        let boundary = form_boundary()?;
        let limit = crate::web_limits().max_body_bytes;
        let mut body = Vec::new();
        for (name, value) in &self.fields {
            let safe_name = sanitize_header_token(name);
            push_bounded(
                &mut body,
                format!(
                    "--{boundary}\r\nContent-Disposition: form-data; name=\"{safe_name}\"\r\n\r\n{value}\r\n"
                )
                .as_bytes(),
                limit,
            )?;
        }
        for (name, path, content_type) in &self.files {
            let safe_name = sanitize_header_token(name);
            let filename = sanitize_header_token(
                std::path::Path::new(path)
                    .file_name()
                    .and_then(|file| file.to_str())
                    .unwrap_or(DEFAULT_FILE_NAME),
            );
            let safe_content_type = sanitize_header_token(content_type);
            push_bounded(
                &mut body,
                format!(
                    "--{boundary}\r\nContent-Disposition: form-data; name=\"{safe_name}\"; filename=\"{filename}\"\r\nContent-Type: {safe_content_type}\r\n\r\n"
                )
                .as_bytes(),
                limit,
            )?;
            let remaining = limit.checked_sub(body.len()).ok_or(WebFailure::TooLarge {
                what: SizeLimit::RequestBody,
                limit,
            })?;
            let bytes = read_file(path, remaining)?;
            push_bounded(&mut body, &bytes, limit)?;
            push_bounded(&mut body, b"\r\n", limit)?;
        }
        push_bounded(&mut body, format!("--{boundary}--\r\n").as_bytes(), limit)?;
        Ok((body, format!("multipart/form-data;boundary={boundary}")))
    }
}

fn form_boundary() -> Result<String, WebFailure> {
    use crate::web_state::{EntropyProvider as _, SystemEntropy};
    use std::fmt::Write as _;
    let mut entropy = [0_u8; 16];
    SystemEntropy.fill(&mut entropy).map_err(|_| {
        WebFailure::Unavailable(crate::catalog::text("session.entropy_unavailable").into())
    })?;
    let mut boundary = String::with_capacity(FORM_BOUNDARY_PREFIX.len() + 32);
    boundary.push_str(FORM_BOUNDARY_PREFIX);
    for byte in entropy {
        let _ = write!(boundary, "{byte:02x}");
    }
    Ok(boundary)
}

fn push_bounded(body: &mut Vec<u8>, chunk: &[u8], limit: usize) -> Result<(), WebFailure> {
    if body.len().saturating_add(chunk.len()) > limit {
        return Err(WebFailure::TooLarge {
            what: SizeLimit::RequestBody,
            limit,
        });
    }
    body.extend_from_slice(chunk);
    Ok(())
}

fn sanitize_header_token(value: &str) -> String {
    value
        .chars()
        .map(|ch| match ch {
            '\r' | '\n' | '"' => '_',
            other => other,
        })
        .collect()
}

/// Maps a static-file read failure into the `WebFailure` contract for form file
/// parts.
pub(crate) fn map_form_file_error(
    path: &str,
    error: super::static_files::StaticFileError,
) -> WebFailure {
    use super::static_files::StaticFileError;
    match error {
        StaticFileError::TooLarge => WebFailure::TooLarge {
            what: SizeLimit::RequestBody,
            limit: crate::web_limits().max_body_bytes,
        },
        StaticFileError::NotFound => WebFailure::NotFound(crate::catalog::fill(
            "client.form_file_missing",
            &[("path", &path)],
        )),
        StaticFileError::Forbidden => WebFailure::InvalidArgument(crate::catalog::fill(
            "client.form_file_denied",
            &[("path", &path)],
        )),
        StaticFileError::Io(reason) => WebFailure::InvalidArgument(crate::catalog::fill(
            "client.form_file_io",
            &[("path", &path), ("error", &reason)],
        )),
    }
}

/// The methods the 0.3 `Client.Request` API sends.
const REQUEST_METHODS: [&str; 6] = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD"];

/// The outcome of a 0.3 `Client.Request`: the response or its failure, and
/// the access record when the exchange was attempted.
#[derive(Debug)]
pub struct RequestOutcome {
    pub result: Result<super::Response, WebFailure>,
    pub access: Option<ClientAccess>,
}

/// `Client.Request`: a method of [`REQUEST_METHODS`], a client URL and a text
/// body, sent by the `options` of the client as every other [`Transfer`].
#[must_use]
pub fn request(
    method: &str,
    url: &str,
    body: &str,
    options: Option<&crate::web_abi::client_options::ClientOptions>,
) -> RequestOutcome {
    let checked = if REQUEST_METHODS.contains(&method) {
        super::validate_client_url(url)
    } else {
        Err(WebFailure::UnsupportedMethod(method.into()))
    };
    if let Err(failure) = checked {
        return RequestOutcome {
            result: Err(failure),
            access: None,
        };
    }
    let maximum = crate::web_limits().max_response_body_bytes;
    let outcome = Transfer {
        method,
        url,
        body: body.as_bytes(),
        content_type: None,
        headers: Vec::new(),
        maximum: i64::try_from(maximum).unwrap_or(i64::MAX),
        policy: None,
        options,
    }
    .run();
    RequestOutcome {
        result: outcome.result.and_then(text_response),
        access: outcome.access,
    }
}

/// `reply` as the committed response `Client.Request` answers.
///
/// # Errors
///
/// `INVALID_ARGUMENT` for a body that is not UTF-8.
pub(crate) fn text_response(reply: ClientReply) -> Result<super::Response, WebFailure> {
    let body = String::from_utf8(reply.body).map_err(|_| {
        WebFailure::InvalidArgument(crate::catalog::text("client.body_not_utf8").into())
    })?;
    let mut response = super::Response::new();
    response.status = reply.status;
    response.headers = reply.headers;
    response.body = body.into_bytes();
    response.commit()?;
    Ok(response)
}
