// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNWeb.Client` members for the interpreter (split from `lib.rs` by domain).

#![allow(clippy::wildcard_imports)]
use super::*;

impl WebProvider {
    pub(super) fn web_client_call(
        &mut self,
        core: &mut dyn CoreContext,
        name: &str,
        method: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        match method {
            "New" => {
                require_arity(name, arguments, 1, span)?;
                if !matches!(
                    arguments.first(),
                    Some(Value::Object { .. } | Value::LibraryHandle { .. })
                ) {
                    return Err(type_mismatch(
                        "BNLog.Logger",
                        "non-logger value",
                        "BNWeb.Client.New",
                        span,
                    ));
                }
                let object = core.allocate_object("BNWeb.Client", span)?;
                if let (Value::Object { handle, .. }, Some(logger_id)) =
                    (&object, arguments.first().and_then(logger_id))
                {
                    self.clients.insert(*handle, logger_id);
                }
                Ok(object)
            }
            _ if is_lifecycle_stub(name) => Ok(Value::Null),
            "Request" | "RequestWithPolicy" => {
                let with_policy = method == "RequestWithPolicy";
                require_arity(name, arguments, if with_policy { 5 } else { 4 }, span)?;
                let (Value::String(method), Value::String(url), Value::String(body)) =
                    (&arguments[1], &arguments[2], &arguments[3])
                else {
                    return Err(type_mismatch(
                        "STRING, STRING, STRING",
                        "non-STRING request argument",
                        "BNWeb.Client.Request",
                        span,
                    ));
                };
                let policy = if with_policy {
                    let Value::Object { handle, .. } = &arguments[4] else {
                        return Err(type_mismatch(
                            "EgressPolicy",
                            "non-policy value",
                            "BNWeb.Client.RequestWithPolicy",
                            span,
                        ));
                    };
                    // A released policy is refused, never dropped: dropping it
                    // would connect to any destination.
                    let Some(policy) = self.egress_policies.get(handle) else {
                        return Ok(failed(
                            name,
                            &WebFailure::InvalidArgument(
                                bn_web::catalog::text("client.policy_not_live").into(),
                            ),
                        ));
                    };
                    Some(policy)
                } else {
                    None
                };
                let Value::Object { handle: client, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                let outcome = crate::web::client::request(method, url, body, policy);
                if let Some(access) = &outcome.access {
                    self.log_client_access(core, *client, method, url, access);
                }
                let response = match outcome.result {
                    Ok(response) => response,
                    Err(message) => {
                        return Ok(failed(name, &message));
                    }
                };
                let object = core.allocate_object("BNWeb.Response", span)?;
                let Value::Object { handle, .. } = object else {
                    unreachable!("allocate_object returns object")
                };
                self.responses.insert(handle, response);
                Ok(Value::Object {
                    handle,
                    class: "BNWeb.Response".into(),
                })
            }
            "Close" => {
                require_arity(name, arguments, 1, span)?;
                if let Some(Value::Object { handle, .. }) = arguments.first() {
                    self.clients.remove(handle);
                }
                Ok(Value::Null)
            }
            "Get" | "GetDecoded" => {
                require_arity(name, arguments, 3, span)?;
                let (Value::String(url), Value::Integer(max, _)) =
                    (&arguments[1], &arguments[2])
                else {
                    return Err(arg_err("Arguments", span));
                };
                let maximum = client_transfer::maximum_of(*max);
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                self.execute_client_transfer(
                    core,
                    name,
                    *handle,
                    "GET",
                    url,
                    &[],
                    None,
                    None,
                    maximum,
                    span,
                )
            }
            "GetWithHeaders" | "GetDecodedWithHeaders" => {
                require_arity(name, arguments, 4, span)?;
                let (
                    Value::String(url),
                    Value::Object { handle: h_h, .. },
                    Value::Integer(max, _),
                ) = (&arguments[1], &arguments[2], &arguments[3])
                else {
                    return Err(arg_err("Arguments", span));
                };
                let maximum = client_transfer::maximum_of(*max);
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                self.execute_client_transfer(
                    core,
                    name,
                    *handle,
                    "GET",
                    url,
                    &[],
                    None,
                    Some(*h_h),
                    maximum,
                    span,
                )
            }
            "GetQuery" => {
                require_arity(name, arguments, 4, span)?;
                let (
                    Value::String(url),
                    Value::Object { handle: q_h, .. },
                    Value::Integer(max, _),
                ) = (&arguments[1], &arguments[2], &arguments[3])
                else {
                    return Err(arg_err("Arguments", span));
                };
                let q_enc = self
                    .queries
                    .get(q_h)
                    .map(bn_web::Query::encode)
                    .unwrap_or_default();
                let full_url = if url.contains('?') {
                    format!("{url}&{q_enc}")
                } else {
                    format!("{url}?{q_enc}")
                };
                let maximum = client_transfer::maximum_of(*max);
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                self.execute_client_transfer(
                    core,
                    name,
                    *handle,
                    "GET",
                    &full_url,
                    &[],
                    None,
                    None,
                    maximum,
                    span,
                )
            }
            "GetQueryWithHeaders" => {
                require_arity(name, arguments, 5, span)?;
                let (
                    Value::String(url),
                    Value::Object { handle: q_h, .. },
                    Value::Object { handle: h_h, .. },
                    Value::Integer(max, _),
                ) = (&arguments[1], &arguments[2], &arguments[3], &arguments[4])
                else {
                    return Err(arg_err("Arguments", span));
                };
                let q_enc = self
                    .queries
                    .get(q_h)
                    .map(bn_web::Query::encode)
                    .unwrap_or_default();
                let full_url = if url.contains('?') {
                    format!("{url}&{q_enc}")
                } else {
                    format!("{url}?{q_enc}")
                };
                let maximum = client_transfer::maximum_of(*max);
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                self.execute_client_transfer(
                    core,
                    name,
                    *handle,
                    "GET",
                    &full_url,
                    &[],
                    None,
                    Some(*h_h),
                    maximum,
                    span,
                )
            }
            "Head" => {
                require_arity(name, arguments, 3, span)?;
                let (Value::String(url), Value::Integer(max, _)) =
                    (&arguments[1], &arguments[2])
                else {
                    return Err(arg_err("Arguments", span));
                };
                let maximum = client_transfer::maximum_of(*max);
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                self.execute_client_transfer(
                    core,
                    name,
                    *handle,
                    "HEAD",
                    url,
                    &[],
                    None,
                    None,
                    maximum,
                    span,
                )
            }
            "HeadWithHeaders" => {
                require_arity(name, arguments, 4, span)?;
                let (
                    Value::String(url),
                    Value::Object { handle: h_h, .. },
                    Value::Integer(max, _),
                ) = (&arguments[1], &arguments[2], &arguments[3])
                else {
                    return Err(arg_err("Arguments", span));
                };
                let maximum = client_transfer::maximum_of(*max);
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                self.execute_client_transfer(
                    core,
                    name,
                    *handle,
                    "HEAD",
                    url,
                    &[],
                    None,
                    Some(*h_h),
                    maximum,
                    span,
                )
            }
            "Delete" => {
                require_arity(name, arguments, 3, span)?;
                let (Value::String(url), Value::Integer(max, _)) =
                    (&arguments[1], &arguments[2])
                else {
                    return Err(arg_err("Arguments", span));
                };
                let maximum = client_transfer::maximum_of(*max);
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                self.execute_client_transfer(
                    core,
                    name,
                    *handle,
                    "DELETE",
                    url,
                    &[],
                    None,
                    None,
                    maximum,
                    span,
                )
            }
            "DeleteWithHeaders" => {
                require_arity(name, arguments, 4, span)?;
                let (
                    Value::String(url),
                    Value::Object { handle: h_h, .. },
                    Value::Integer(max, _),
                ) = (&arguments[1], &arguments[2], &arguments[3])
                else {
                    return Err(arg_err("Arguments", span));
                };
                let maximum = client_transfer::maximum_of(*max);
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                self.execute_client_transfer(
                    core,
                    name,
                    *handle,
                    "DELETE",
                    url,
                    &[],
                    None,
                    Some(*h_h),
                    maximum,
                    span,
                )
            }
            "Options" => {
                require_arity(name, arguments, 3, span)?;
                let (Value::String(url), Value::Integer(max, _)) =
                    (&arguments[1], &arguments[2])
                else {
                    return Err(arg_err("Arguments", span));
                };
                let maximum = client_transfer::maximum_of(*max);
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                self.execute_client_transfer(
                    core,
                    name,
                    *handle,
                    "OPTIONS",
                    url,
                    &[],
                    None,
                    None,
                    maximum,
                    span,
                )
            }
            "OptionsWithHeaders" => {
                require_arity(name, arguments, 4, span)?;
                let (
                    Value::String(url),
                    Value::Object { handle: h_h, .. },
                    Value::Integer(max, _),
                ) = (&arguments[1], &arguments[2], &arguments[3])
                else {
                    return Err(arg_err("Arguments", span));
                };
                let maximum = client_transfer::maximum_of(*max);
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                self.execute_client_transfer(
                    core,
                    name,
                    *handle,
                    "OPTIONS",
                    url,
                    &[],
                    None,
                    Some(*h_h),
                    maximum,
                    span,
                )
            }
            "Post" | "Put" | "Patch" => {
                require_arity(name, arguments, 5, span)?;
                let (
                    Value::String(url),
                    Value::String(body),
                    Value::String(ct),
                    Value::Integer(max, _),
                ) = (&arguments[1], &arguments[2], &arguments[3], &arguments[4])
                else {
                    return Err(arg_err("Arguments", span));
                };
                let maximum = client_transfer::maximum_of(*max);
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                let verb = match method {
                    "Post" => "POST",
                    "Put" => "PUT",
                    _ => "PATCH",
                };
                self.execute_client_transfer(
                    core,
                    name,
                    *handle,
                    verb,
                    url,
                    body.as_bytes(),
                    Some(ct),
                    None,
                    maximum,
                    span,
                )
            }
            "PostWithHeaders" | "PutWithHeaders" | "PatchWithHeaders" => {
                require_arity(name, arguments, 6, span)?;
                let (
                    Value::String(url),
                    Value::String(body),
                    Value::String(ct),
                    Value::Object { handle: h_h, .. },
                    Value::Integer(max, _),
                ) = (
                    &arguments[1],
                    &arguments[2],
                    &arguments[3],
                    &arguments[4],
                    &arguments[5],
                )
                else {
                    return Err(arg_err("Arguments", span));
                };
                let maximum = client_transfer::maximum_of(*max);
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                let verb = match method {
                    "PostWithHeaders" => "POST",
                    "PutWithHeaders" => "PUT",
                    _ => "PATCH",
                };
                self.execute_client_transfer(
                    core,
                    name,
                    *handle,
                    verb,
                    url,
                    body.as_bytes(),
                    Some(ct),
                    Some(*h_h),
                    maximum,
                    span,
                )
            }
            "PostBytes" | "PutBytes" | "PatchBytes" => {
                require_arity(name, arguments, 5, span)?;
                let (
                    Value::String(url),
                    Value::LibraryHandle {
                        provider: b_prov,
                        kind: b_kind,
                        id: b_h,
                    },
                    Value::String(ct),
                    Value::Integer(max, _),
                ) = (&arguments[1], &arguments[2], &arguments[3], &arguments[4])
                else {
                    return Err(arg_err("Arguments", span));
                };
                if b_prov.as_ref() != "BNCrypto" || b_kind.as_ref() != "Bytes" {
                    return Err(arg_err("Arguments", span));
                }
                let bytes =
                    bn_crypto::crypto_abi::with_buffers(|b| b.get(b_h).map(|buf| buf.to_vec()))
                        .unwrap_or_default();
                let maximum = client_transfer::maximum_of(*max);
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                let verb = match method {
                    "PostBytes" => "POST",
                    "PutBytes" => "PUT",
                    _ => "PATCH",
                };
                self.execute_client_transfer(
                    core,
                    name,
                    *handle,
                    verb,
                    url,
                    &bytes,
                    Some(ct),
                    None,
                    maximum,
                    span,
                )
            }
            "PostBytesWithHeaders" | "PutBytesWithHeaders" | "PatchBytesWithHeaders" => {
                require_arity(name, arguments, 6, span)?;
                let (
                    Value::String(url),
                    Value::LibraryHandle {
                        provider: b_prov,
                        kind: b_kind,
                        id: b_h,
                    },
                    Value::String(ct),
                    Value::Object { handle: h_h, .. },
                    Value::Integer(max, _),
                ) = (
                    &arguments[1],
                    &arguments[2],
                    &arguments[3],
                    &arguments[4],
                    &arguments[5],
                )
                else {
                    return Err(arg_err("Arguments", span));
                };
                if b_prov.as_ref() != "BNCrypto" || b_kind.as_ref() != "Bytes" {
                    return Err(arg_err("Arguments", span));
                }
                let bytes =
                    bn_crypto::crypto_abi::with_buffers(|b| b.get(b_h).map(|buf| buf.to_vec()))
                        .unwrap_or_default();
                let maximum = client_transfer::maximum_of(*max);
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                let verb = match method {
                    "PostBytesWithHeaders" => "POST",
                    "PutBytesWithHeaders" => "PUT",
                    _ => "PATCH",
                };
                self.execute_client_transfer(
                    core,
                    name,
                    *handle,
                    verb,
                    url,
                    &bytes,
                    Some(ct),
                    Some(*h_h),
                    maximum,
                    span,
                )
            }
            "PostFields" => {
                require_arity(name, arguments, 4, span)?;
                let (
                    Value::String(url),
                    Value::Object { handle: f_h, .. },
                    Value::Integer(max, _),
                ) = (&arguments[1], &arguments[2], &arguments[3])
                else {
                    return Err(arg_err("Arguments", span));
                };
                let enc = self
                    .fields
                    .get(f_h)
                    .map(bn_web::Fields::encode)
                    .unwrap_or_default();
                let maximum = client_transfer::maximum_of(*max);
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                self.execute_client_transfer(
                    core,
                    name,
                    *handle,
                    "POST",
                    url,
                    enc.as_bytes(),
                    Some("application/x-www-form-urlencoded"),
                    None,
                    maximum,
                    span,
                )
            }
            "PostFieldsWithHeaders" => {
                require_arity(name, arguments, 5, span)?;
                let (
                    Value::String(url),
                    Value::Object { handle: f_h, .. },
                    Value::Object { handle: h_h, .. },
                    Value::Integer(max, _),
                ) = (&arguments[1], &arguments[2], &arguments[3], &arguments[4])
                else {
                    return Err(arg_err("Arguments", span));
                };
                let enc = self
                    .fields
                    .get(f_h)
                    .map(bn_web::Fields::encode)
                    .unwrap_or_default();
                let maximum = client_transfer::maximum_of(*max);
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                self.execute_client_transfer(
                    core,
                    name,
                    *handle,
                    "POST",
                    url,
                    enc.as_bytes(),
                    Some("application/x-www-form-urlencoded"),
                    Some(*h_h),
                    maximum,
                    span,
                )
            }
            "PostForm" => {
                require_arity(name, arguments, 4, span)?;
                let (
                    Value::String(url),
                    Value::Object { handle: f_h, .. },
                    Value::Integer(max, _),
                ) = (&arguments[1], &arguments[2], &arguments[3])
                else {
                    return Err(arg_err("Arguments", span));
                };
                let (body, ct) = self.forms.get(f_h).cloned().unwrap_or_default().multipart();
                let maximum = client_transfer::maximum_of(*max);
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                self.execute_client_transfer(
                    core,
                    name,
                    *handle,
                    "POST",
                    url,
                    &body,
                    Some(&ct),
                    None,
                    maximum,
                    span,
                )
            }
            "PostFormWithHeaders" => {
                require_arity(name, arguments, 5, span)?;
                let (
                    Value::String(url),
                    Value::Object { handle: f_h, .. },
                    Value::Object { handle: h_h, .. },
                    Value::Integer(max, _),
                ) = (&arguments[1], &arguments[2], &arguments[3], &arguments[4])
                else {
                    return Err(arg_err("Arguments", span));
                };
                let (body, ct) = self.forms.get(f_h).cloned().unwrap_or_default().multipart();
                let maximum = client_transfer::maximum_of(*max);
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                self.execute_client_transfer(
                    core,
                    name,
                    *handle,
                    "POST",
                    url,
                    &body,
                    Some(&ct),
                    Some(*h_h),
                    maximum,
                    span,
                )
            }
            "PostJson" => {
                require_arity(name, arguments, 4, span)?;
                let (Value::String(url), Value::String(json), Value::Integer(max, _)) =
                    (&arguments[1], &arguments[2], &arguments[3])
                else {
                    return Err(arg_err("Arguments", span));
                };
                let maximum = client_transfer::maximum_of(*max);
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                self.execute_client_transfer(
                    core,
                    name,
                    *handle,
                    "POST",
                    url,
                    json.as_bytes(),
                    Some("application/json"),
                    None,
                    maximum,
                    span,
                )
            }
            "PostJsonWithHeaders" => {
                require_arity(name, arguments, 5, span)?;
                let (
                    Value::String(url),
                    Value::String(json),
                    Value::Object { handle: h_h, .. },
                    Value::Integer(max, _),
                ) = (&arguments[1], &arguments[2], &arguments[3], &arguments[4])
                else {
                    return Err(arg_err("Arguments", span));
                };
                let maximum = client_transfer::maximum_of(*max);
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                self.execute_client_transfer(
                    core,
                    name,
                    *handle,
                    "POST",
                    url,
                    json.as_bytes(),
                    Some("application/json"),
                    Some(*h_h),
                    maximum,
                    span,
                )
            }
            "RequestMethod" => {
                require_arity(name, arguments, 7, span)?;
                let (
                    Value::String(verb),
                    Value::String(url),
                    Value::String(body),
                    Value::String(ct),
                    Value::Object { handle: h_h, .. },
                    Value::Integer(max, _),
                ) = (
                    &arguments[1],
                    &arguments[2],
                    &arguments[3],
                    &arguments[4],
                    &arguments[5],
                    &arguments[6],
                )
                else {
                    return Err(arg_err("Arguments", span));
                };
                let maximum = client_transfer::maximum_of(*max);
                let Value::Object { handle, .. } = &arguments[0] else {
                    return Err(recv_err("Client", span));
                };
                self.execute_client_transfer(
                    core,
                    name,
                    *handle,
                    verb,
                    url,
                    body.as_bytes(),
                    Some(ct),
                    Some(*h_h),
                    maximum,
                    span,
                )
            }
            _ => Ok(failed(name, &WebFailure::ProviderUnavailable("BNWeb"))),
        }
    }
}
