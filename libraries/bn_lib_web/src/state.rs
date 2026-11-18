// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `BNWeb` state-related members (SessionStore, Scraper, ACL, CookieJar, etc.)
//! for the interpreter (split from `lib.rs` by domain).

#![allow(clippy::wildcard_imports)]
use super::*;

impl WebProvider {
    pub(super) fn web_state_call(
        &mut self,
        core: &mut dyn CoreContext,
        name: &str,
        arguments: &[Value],
        span: Span,
    ) -> Result<Value, Diagnostic> {
        let method = name.rsplit('.').next().unwrap_or_default();
        if name.contains(".SessionStore.") {
            if method == "New" {
                require_arity(name, arguments, 2, span)?;
                let capacity = integer(&arguments[0], span)?.0;
                let idle = integer(&arguments[1], span)?.0;
                if idle < 1 {
                    return Ok(failed(name, &WebFailure::InvalidSessionIdleTimeout));
                }
                let store = crate::web_state::SessionStore::new(
                    capacity,
                    std::time::Duration::from_millis(u64::try_from(idle).unwrap_or(0)),
                )
                .map_err(|message| {
                    runtime_error(bn_diag::DiagId::SESSION_CONFIG, message.message(), span)
                })?;
                let object = core.allocate_object("BNWeb.SessionStore", span)?;
                if let Value::Object { handle, .. } = object {
                    self.session_stores.insert(handle, store);
                }
                return Ok(object);
            }
            let Some(Value::Object { handle, .. }) = arguments.first() else {
                return Err(type_mismatch(
                    "SessionStore object",
                    "non-object value",
                    "SessionStore receiver",
                    span,
                ));
            };
            if method == "CONSTRUCTOR" {
                require_arity(name, arguments, 3, span)?;
                let capacity = integer(&arguments[1], span)?.0;
                let idle = integer(&arguments[2], span)?.0;
                if idle < 1 {
                    return Ok(failed(name, &WebFailure::InvalidSessionIdleTimeout));
                }
                let store = crate::web_state::SessionStore::new(
                    capacity,
                    std::time::Duration::from_millis(u64::try_from(idle).unwrap_or(0)),
                )
                .map_err(|message| {
                    runtime_error(bn_diag::DiagId::SESSION_CONFIG, message.message(), span)
                })?;
                self.session_stores.insert(*handle, store);
                return Ok(Value::Null);
            }
            let store = self.session_stores.get_mut(handle).ok_or_else(|| {
                runtime_error(
                    bn_diag::DiagId::STALE_HANDLE,
                    "SessionStore handle is not live",
                    span,
                )
            })?;
            match method {
                "Create" => {
                    require_arity(name, arguments, 2, span)?;
                    let Value::String(value) = &arguments[1] else {
                        return Err(type_mismatch(
                            "STRING",
                            "non-STRING value",
                            "SessionStore.Create",
                            span,
                        ));
                    };
                    Ok(store.create(value).map_or_else(
                        |message| failed(name, &message),
                        |value| Value::String(shared_string(value)),
                    ))
                }
                "Get" => {
                    require_arity(name, arguments, 2, span)?;
                    let Value::String(id) = &arguments[1] else {
                        return Err(type_mismatch(
                            "STRING",
                            "non-STRING value",
                            "SessionStore.Get",
                            span,
                        ));
                    };
                    Ok(store.get(id).map_or_else(
                        || failed(name, &WebFailure::SessionNotFound),
                        |value| Value::String(shared_string(value)),
                    ))
                }
                "Delete" => {
                    require_arity(name, arguments, 2, span)?;
                    let Value::String(id) = &arguments[1] else {
                        return Err(type_mismatch(
                            "STRING",
                            "non-STRING value",
                            "SessionStore.Delete",
                            span,
                        ));
                    };
                    Ok(store
                        .delete(id)
                        .map_or_else(|message| failed(name, &message), |()| Value::Null))
                }
                "Set" => {
                    require_arity(name, arguments, 3, span)?;
                    let (Value::String(id), Value::String(value)) = (&arguments[1], &arguments[2])
                    else {
                        return Err(type_mismatch(
                            "STRING, STRING",
                            "non-STRING argument",
                            "SessionStore.Set",
                            span,
                        ));
                    };
                    Ok(store
                        .set(id, value)
                        .map_or_else(|message| failed(name, &message), |()| Value::Null))
                }
                "Rotate" => {
                    require_arity(name, arguments, 3, span)?;
                    let (Value::String(id), Value::String(value)) = (&arguments[1], &arguments[2])
                    else {
                        return Err(type_mismatch(
                            "STRING, STRING",
                            "non-STRING argument",
                            "SessionStore.Rotate",
                            span,
                        ));
                    };
                    Ok(store.rotate(id, value).map_or_else(
                        |message| failed(name, &message),
                        |value| Value::String(shared_string(value)),
                    ))
                }
                _ => Ok(failed(
                    name,
                    &WebFailure::ProviderUnavailable("SessionStore"),
                )),
            }
        } else if name.contains(".Scraper.") {
            if method == "Parse" {
                require_arity(name, arguments, 1, span)?;
                let Value::String(html) = &arguments[0] else {
                    return Err(type_mismatch(
                        "STRING",
                        "non-STRING value",
                        "Scraper.Parse HTML",
                        span,
                    ));
                };
                let scraper = match crate::web_state::Scraper::parse(html) {
                    Ok(value) => value,
                    Err(message) => {
                        return Ok(failed(name, &message));
                    }
                };
                let object = core.allocate_object("BNWeb.Scraper", span)?;
                if let Value::Object { handle, .. } = object {
                    self.scrapers.insert(handle, scraper);
                }
                return Ok(object);
            }
            let Some(Value::Object { handle, .. }) = arguments.first() else {
                return Err(type_mismatch(
                    "Scraper object",
                    "non-object value",
                    "Scraper receiver",
                    span,
                ));
            };
            if method == "CONSTRUCTOR" {
                require_arity(name, arguments, 2, span)?;
                let Value::String(html) = &arguments[1] else {
                    return Err(type_mismatch(
                        "STRING",
                        "non-STRING value",
                        "Scraper constructor HTML",
                        span,
                    ));
                };
                let scraper = crate::web_state::Scraper::parse(html).map_err(|message| {
                    runtime_error(bn_diag::DiagId::SCRAPER_INPUT, message.message(), span)
                })?;
                self.scrapers.insert(*handle, scraper);
                return Ok(Value::Null);
            }
            let scraper = self.scrapers.get(handle).ok_or_else(|| {
                runtime_error(
                    bn_diag::DiagId::STALE_HANDLE,
                    "Scraper handle is not live",
                    span,
                )
            })?;
            if method == "Text" {
                require_arity(name, arguments, 2, span)?;
                let Value::String(selector) = &arguments[1] else {
                    return Err(type_mismatch(
                        "STRING",
                        "non-STRING value",
                        "Scraper.Text selector",
                        span,
                    ));
                };
                return Ok(scraper.text(selector).map_or_else(
                    |message| failed(name, &message),
                    |value| Value::String(shared_string(value)),
                ));
            }
            Ok(failed(name, &WebFailure::ProviderUnavailable("Scraper")))
        } else if name.contains(".ACL.") {
            let Some(Value::Object { handle, .. }) = arguments.first() else {
                return Err(type_mismatch(
                    "ACL object",
                    "non-object value",
                    "ACL receiver",
                    span,
                ));
            };
            if method == "CONSTRUCTOR" {
                self.acls.insert(*handle, crate::web_state::Acl::new());
                return Ok(Value::Null);
            }
            let acl = self.acls.get_mut(handle).ok_or_else(|| {
                runtime_error(
                    bn_diag::DiagId::STALE_HANDLE,
                    "ACL handle is not live",
                    span,
                )
            })?;
            match method {
                "Allow" | "Deny" => {
                    require_arity(name, arguments, 2, span)?;
                    let Value::Record { record } = &arguments[1] else {
                        return Err(type_mismatch(
                            "HOST.Net.CIDR",
                            "non-record value",
                            "ACL.Allow/Deny",
                            span,
                        ));
                    };
                    if record.type_name().as_ref() != "HOST.Net.CIDR"
                        || record.len() != slots::CIDR_FIELDS
                    {
                        return Err(type_mismatch(
                            "well-formed HOST.Net.CIDR",
                            "malformed record shape",
                            "ACL.Allow/Deny",
                            span,
                        ));
                    }
                    let (Value::String(network), Value::Integer(prefix, _)) = (
                        record.get(slots::CIDR_NETWORK).ok_or_else(|| {
                            type_mismatch("STRING", "missing network", "ACL CIDR", span)
                        })?,
                        record.get(slots::CIDR_PREFIX).ok_or_else(|| {
                            type_mismatch("INTEGER", "missing prefix", "ACL CIDR", span)
                        })?,
                    ) else {
                        return Err(type_mismatch(
                            "STRING, INTEGER",
                            "invalid CIDR fields",
                            "ACL CIDR",
                            span,
                        ));
                    };
                    let cidr = format!("{network}/{prefix}");
                    let result = if method == "Allow" {
                        acl.allow(&cidr)
                    } else {
                        acl.deny(&cidr)
                    };
                    Ok(result.map_or_else(|message| failed(name, &message), |()| Value::Null))
                }
                "Check" => {
                    require_arity(name, arguments, 2, span)?;
                    let Value::Record { record } = &arguments[1] else {
                        return Err(type_mismatch(
                            "HOST.Net.Address",
                            "non-record value",
                            "ACL.Check",
                            span,
                        ));
                    };
                    if record.type_name().as_ref() != "HOST.Net.Address"
                        || record.len() != slots::ADDRESS_FIELDS
                    {
                        return Err(type_mismatch(
                            "well-formed HOST.Net.Address",
                            "malformed record shape",
                            "ACL.Check",
                            span,
                        ));
                    }
                    let Value::String(text) =
                        record.get(slots::ADDRESS_VALUE).ok_or_else(|| {
                            type_mismatch(
                                "value: STRING",
                                "missing field",
                                "ACL.Check address",
                                span,
                            )
                        })?
                    else {
                        return Err(type_mismatch(
                            "value: STRING",
                            "non-STRING field",
                            "ACL.Check address",
                            span,
                        ));
                    };
                    let address = text.parse().map_err(|_| {
                        type_mismatch(
                            "valid IP address",
                            "invalid address text",
                            "ACL.Check address",
                            span,
                        )
                    })?;
                    Ok(Value::Boolean(acl.check(address)))
                }
                _ => Ok(failed(name, &WebFailure::ProviderUnavailable("ACL"))),
            }
        } else if name.contains(".CookieJar.") {
            let Some(Value::Object { handle, .. }) = arguments.first() else {
                return Err(type_mismatch(
                    "CookieJar object",
                    "non-object value",
                    "CookieJar receiver",
                    span,
                ));
            };
            if method == "CONSTRUCTOR" {
                self.cookie_jars
                    .insert(*handle, crate::web_state::CookieJar::new());
                return Ok(Value::Null);
            }
            let jar = self.cookie_jars.get_mut(handle).ok_or_else(|| {
                runtime_error(
                    bn_diag::DiagId::STALE_HANDLE,
                    "CookieJar handle is not live",
                    span,
                )
            })?;
            match method {
                "Set" => {
                    require_arity(name, arguments, 6, span)?;
                    let (Value::String(n), Value::String(v), Value::String(d), Value::String(p)) =
                        (&arguments[1], &arguments[2], &arguments[3], &arguments[4])
                    else {
                        return Err(type_mismatch(
                            "STRING, STRING, STRING, STRING",
                            "non-STRING argument",
                            "CookieJar.Set",
                            span,
                        ));
                    };
                    let age = integer(&arguments[5], span)?.0;
                    if age < 0 {
                        return Ok(failed(name, &WebFailure::NegativeCookieAge));
                    }
                    Ok(jar
                        .set(
                            n,
                            v,
                            d,
                            p,
                            std::time::Duration::from_millis(u64::try_from(age).unwrap_or(0)),
                        )
                        .map_or_else(|message| failed(name, &message), |()| Value::Null))
                }
                "SetWithPolicy" => {
                    require_arity(name, arguments, 9, span)?;
                    let (
                        Value::String(n),
                        Value::String(v),
                        Value::String(d),
                        Value::String(p),
                        Value::Boolean(secure),
                        Value::Boolean(http_only),
                        Value::String(same_site),
                    ) = (
                        &arguments[1],
                        &arguments[2],
                        &arguments[3],
                        &arguments[4],
                        &arguments[6],
                        &arguments[7],
                        &arguments[8],
                    )
                    else {
                        return Err(type_mismatch(
                            "cookie policy types",
                            "incompatible argument",
                            "CookieJar.SetWithPolicy",
                            span,
                        ));
                    };
                    // One policy rule for jars and responses, on both backends.
                    let age =
                        match crate::web_state::cookie_max_age(integer(&arguments[5], span)?.0) {
                            Ok(age) => age,
                            Err(message) => {
                                return Ok(failed(name, &message));
                            }
                        };
                    let options = match crate::web_state::CookieOptions::from_policy(
                        *secure, *http_only, same_site,
                    ) {
                        Ok(options) => options,
                        Err(message) => {
                            return Ok(failed(name, &message));
                        }
                    };
                    Ok(jar
                        .set_with_options(n, v, d, p, age, options)
                        .map_or_else(|message| failed(name, &message), |()| Value::Null))
                }
                "Get" => {
                    require_arity(name, arguments, 4, span)?;
                    let (Value::String(n), Value::String(d), Value::String(p)) =
                        (&arguments[1], &arguments[2], &arguments[3])
                    else {
                        return Err(type_mismatch(
                            "STRING, STRING, STRING",
                            "non-STRING argument",
                            "CookieJar.Get",
                            span,
                        ));
                    };
                    Ok(jar.get(n, d, p).map_or_else(
                        || failed(name, &WebFailure::CookieNotFound),
                        |value| Value::String(shared_string(value)),
                    ))
                }
                "Delete" => {
                    require_arity(name, arguments, 4, span)?;
                    let (Value::String(n), Value::String(d), Value::String(p)) =
                        (&arguments[1], &arguments[2], &arguments[3])
                    else {
                        return Err(type_mismatch(
                            "STRING, STRING, STRING",
                            "non-STRING argument",
                            "CookieJar.Delete",
                            span,
                        ));
                    };
                    jar.delete(n, d, p);
                    Ok(Value::Null)
                }
                "Count" => Ok(Value::Integer(jar.len() as i128, IntegerType::Int32)),
                _ => Ok(failed(name, &WebFailure::ProviderUnavailable("CookieJar"))),
            }
        } else if name.contains(".EgressPolicy.") {
            if method == "New" {
                require_arity(name, arguments, 5, span)?;
                let (Value::String(schemes), Value::String(cidrs), Value::String(ports)) =
                    (&arguments[0], &arguments[1], &arguments[2])
                else {
                    return Err(type_mismatch(
                        "STRING, STRING, STRING",
                        "non-STRING argument",
                        "EgressPolicy.New",
                        span,
                    ));
                };
                // `EgressPolicy OR Error`: a setting outside its bounds is an
                // `INVALID_ARGUMENT` the program handles (bnweb.md, "Errors").
                let (Ok(max_redirects), Ok(deadline)) = (
                    usize::try_from(integer(&arguments[3], span)?.0),
                    u64::try_from(integer(&arguments[4], span)?.0),
                ) else {
                    return Ok(failed(
                        name,
                        &WebFailure::InvalidArgument(crate::web::EGRESS_POLICY_BOUNDS.into()),
                    ));
                };
                let policy = match crate::web::EgressPolicy::from_csv(
                    schemes,
                    cidrs,
                    ports,
                    max_redirects,
                    deadline,
                ) {
                    Ok(policy) => policy,
                    Err(message) => {
                        return Ok(failed(name, &WebFailure::InvalidArgument(message.into())));
                    }
                };
                let object = core.allocate_object("BNWeb.EgressPolicy", span)?;
                if let Value::Object { handle, .. } = object {
                    self.egress_policies.insert(handle, policy);
                }
                Ok(object)
            } else {
                Ok(failed(
                    name,
                    &WebFailure::ProviderUnavailable("EgressPolicy"),
                ))
            }
        } else if name.contains(".ServerOptions.") {
            // The values as declared; `from_declared` is shared with the C ABI
            // so both backends store the same options (bnweb.md, "Server
            // options").
            // `require_arity` runs before `make_options`, so every argument is
            // present; `Null` only stands in for the impossible missing one and
            // is refused by `integer`/`boolean` as a type mismatch. An
            // `INTEGER` always fits `i64`; a wider value would read as 0,
            // which `validate` refuses like any value outside the bounds.
            let make_options = |offset: usize| -> Result<crate::web::ServerOptions, Diagnostic> {
                let declared = |index: usize| arguments.get(offset + index).unwrap_or(&Value::Null);
                let mut values = [0_i64; crate::web::SERVER_OPTION_INTEGERS];
                for (index, slot) in values.iter_mut().enumerate() {
                    *slot = i64::try_from(integer(declared(index), span)?.0).unwrap_or(0);
                }
                let trusted_proxy = boolean(declared(crate::web::SERVER_OPTION_INTEGERS), span)?;
                Ok(crate::web::ServerOptions::from_declared(
                    &values,
                    trusted_proxy,
                ))
            };
            if method == "New" {
                require_arity(name, arguments, 18, span)?;
                let options = make_options(0)?;
                if let Err(failure) = options.validate() {
                    return Ok(failed(name, &failure));
                }
                let object = core.allocate_object("BNWeb.ServerOptions", span)?;
                if let Value::Object { handle, .. } = object {
                    self.server_options.insert(handle, options);
                }
                Ok(object)
            } else {
                let Some(Value::Object { handle, .. }) = arguments.first() else {
                    return Err(type_mismatch(
                        "ServerOptions object",
                        "non-object value",
                        "ServerOptions receiver",
                        span,
                    ));
                };
                if method == "CONSTRUCTOR" {
                    // A native constructor cannot fail: the values are stored
                    // and checked where the options are used.
                    require_arity(name, arguments, 19, span)?;
                    let options = make_options(1)?;
                    self.server_options.insert(*handle, options);
                    Ok(Value::Null)
                } else {
                    Ok(failed(
                        name,
                        &WebFailure::ProviderUnavailable("ServerOptions"),
                    ))
                }
            }
        } else if name.contains(".TLSConfig.") {
            if method == "FromPEM" {
                require_arity(name, arguments, 2, span)?;
                let (Value::String(cert), Value::String(key)) = (&arguments[0], &arguments[1])
                else {
                    return Err(type_mismatch(
                        "STRING, STRING",
                        "non-STRING argument",
                        "TLSConfig.FromPEM",
                        span,
                    ));
                };
                let config = match crate::tls::server_config_from_pem(cert, key) {
                    Ok(config) => config,
                    Err(message) => {
                        return Ok(failed(name, &message));
                    }
                };
                let object = core.allocate_object("BNWeb.TLSConfig", span)?;
                if let Value::Object { handle, .. } = object {
                    self.tls_configs.insert(handle, std::sync::Arc::new(config));
                }
                return Ok(object);
            }
            let Some(Value::Object { handle, .. }) = arguments.first() else {
                return Err(type_mismatch(
                    "TLSConfig object",
                    "non-object value",
                    "TLSConfig receiver",
                    span,
                ));
            };
            if method == "CONSTRUCTOR" {
                require_arity(name, arguments, 3, span)?;
                let (Value::String(cert), Value::String(key)) = (&arguments[1], &arguments[2])
                else {
                    return Err(type_mismatch(
                        "STRING, STRING",
                        "non-STRING argument",
                        "TLSConfig constructor",
                        span,
                    ));
                };
                let config = match crate::tls::server_config_from_pem(cert, key) {
                    Ok(config) => config,
                    Err(message) => {
                        return Ok(failed(name, &message));
                    }
                };
                self.tls_configs
                    .insert(*handle, std::sync::Arc::new(config));
                return Ok(Value::Null);
            }
            if method == "FromPEM" {
                require_arity(name, arguments, 3, span)?;
                let (Value::String(cert), Value::String(key)) = (&arguments[1], &arguments[2])
                else {
                    return Err(type_mismatch(
                        "STRING, STRING",
                        "non-STRING argument",
                        "TLSConfig.FromPEM",
                        span,
                    ));
                };
                let config = match crate::tls::server_config_from_pem(cert, key) {
                    Ok(config) => config,
                    Err(message) => {
                        return Ok(failed(name, &message));
                    }
                };
                self.tls_configs
                    .insert(*handle, std::sync::Arc::new(config));
                return Ok(Value::Object {
                    handle: *handle,
                    class: "BNWeb.TLSConfig".into(),
                });
            }
            Ok(failed(
                name,
                &WebFailure::ProviderUnavailable("BNWeb.TLSConfig"),
            ))
        } else if name.contains(".HeaderValues.") || name.contains(".QueryValues.") {
            if method == "CONSTRUCTOR" {
                let Some(Value::Object { handle, .. }) = arguments.first() else {
                    return Err(type_mismatch(
                        "BNWeb values object",
                        "non-object value",
                        "values constructor",
                        span,
                    ));
                };
                self.values.insert(*handle, Vec::new());
                return Ok(Value::Null);
            }
            let Some(Value::Object { handle, .. }) = arguments.first() else {
                return Err(type_mismatch(
                    "BNWeb values object",
                    "non-object value",
                    "values method",
                    span,
                ));
            };
            let values = self.values.get(handle).ok_or_else(|| {
                runtime_error(
                    bn_diag::DiagId::STALE_HANDLE,
                    "BNWeb values handle is not live",
                    span,
                )
            })?;
            match method {
                "Count" => {
                    require_arity(name, arguments, 1, span)?;
                    integer_from_count(values.len(), span)
                }
                "Get" => {
                    require_arity(name, arguments, 2, span)?;
                    let index = integer(&arguments[1], span)?.0;
                    let Ok(index) = usize::try_from(index) else {
                        return Ok(failed(
                            name,
                            &WebFailure::IndexOutOfRange {
                                index,
                                count: values.len(),
                            },
                        ));
                    };
                    Ok(values.get(index).map_or_else(
                        || {
                            failed(
                                name,
                                &WebFailure::IndexOutOfRange {
                                    index: index as i128,
                                    count: values.len(),
                                },
                            )
                        },
                        |value| Value::String(shared_string(value.as_str())),
                    ))
                }
                _ => Ok(failed(name, &WebFailure::ProviderUnavailable("BNWeb"))),
            }
        } else {
            Err(runtime_error(
                bn_diag::DiagId::HOST_CAPABILITY_UNAVAILABLE,
                format!("web function '{name}' is not available"),
                span,
            ))
        }
    }
}
