// ---- CookieJar C ABI -----------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_cookie_jar_create(_ctx: *const bn_ctx) -> u64 {
    let handle = alloc_handle();
    let wrapper = table();
    let mut guard = wrapper.lock_table();
    guard
        .cookie_jars
        .insert(handle, crate::web_state::CookieJar::default());
    handle
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_cookie_jar_set(
   ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    val: *const c_char,
    domain: *const c_char,
    path: *const c_char,
    max_age_ms: i64,
) -> i32 {
    set_jar_cookie(
        ctx,
        handle,
        "CookieJar.Set",
        name,
        val,
        domain,
        path,
        max_age_ms,
        Ok(CookieOptions::default()),
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_cookie_jar_set_with_policy(
   ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    val: *const c_char,
    domain: *const c_char,
    path: *const c_char,
    max_age_ms: i64,
    secure: i32,
    http_only: i32,
    same_site: *const c_char,
) -> i32 {
    set_jar_cookie(
        ctx,
        handle,
        "CookieJar.SetWithPolicy",
        name,
        val,
        domain,
        path,
        max_age_ms,
        cookie_policy(secure, http_only, same_site),
    )
}

/// `CookieJar.Set` with the default policy or the one its arguments name.
fn set_jar_cookie(
    ctx: *const bn_ctx,
    handle: u64,
    operation: &str,
    name: *const c_char,
    val: *const c_char,
    domain: *const c_char,
    path: *const c_char,
    max_age_ms: i64,
    policy: Result<CookieOptions, WebFailure>,
) -> i32 {
    let (Some(name_str), Some(val_str)) = (string_text(name), string_text(val)) else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::InvalidArgument("invalid cookie name or val".into()),
        );
    };
    let domain_str = string_text(domain).unwrap_or_default();
    let path_str = string_text(path).unwrap_or_default();
    let options = match policy {
        Ok(opt) => opt,
        Err(err) => return record_failure(ctx, operation, &err),
    };
    let duration = match crate::web_state::cookie_max_age(max_age_ms.into()) {
        Ok(age) => age,
        Err(err) => return record_failure(ctx, operation, &err),
    };

    let wrapper = table();
    let mut guard = wrapper.lock_table();
    let Some(jar) = guard.cookie_jars.get_mut(&handle) else {
        return record_failure(ctx, operation, &WebFailure::Closed("cookie jar closed".into()));
    };
    match jar.set_with_options(
        &name_str,
        &val_str,
        &domain_str,
        &path_str,
        duration,
        options,
    ) {
        Ok(()) => BN_WEB_OK,
        Err(err) => record_failure(ctx, operation, &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_cookie_jar_get(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    domain: *const c_char,
    path: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    let (Some(name_str), Some(domain_str), Some(path_str)) =
        (string_text(name), string_text(domain), string_text(path))
    else {
        return record_failure(
            ctx,
            "CookieJar.Get",
            &WebFailure::InvalidArgument("invalid argument".into()),
        );
    };
    let wrapper = table();
    let mut guard = wrapper.lock_table();
    let Some(jar) = guard.cookie_jars.get_mut(&handle) else {
        return record_failure(
            ctx,
            "CookieJar.Get",
            &WebFailure::Closed("cookie jar closed".into()),
        );
    };
    if let Some(val) = jar.get(&name_str, &domain_str, &path_str) {
        write_string(out, &val)
    } else {
        record_failure(ctx, "CookieJar.Get", &WebFailure::CookieNotFound)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_cookie_jar_count(_ctx: *const bn_ctx, handle: u64) -> i64 {
    let wrapper = table();
    let guard = wrapper.lock_table();
    guard
        .cookie_jars
        .get(&handle)
        .map_or(0, |jar| i64::try_from(jar.len()).unwrap_or(i64::MAX))
}

// ---- SessionStore C ABI --------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_session_store_new(
    ctx: *const bn_ctx,
    capacity: i64,
    idle_ms: i64,
    out_handle: *mut u64,
) -> i32 {
    let idle_duration =
        std::time::Duration::from_millis(u64::try_from(idle_ms.max(1)).unwrap_or(1));
    match crate::web_state::SessionStore::new(i128::from(capacity), idle_duration) {
        Ok(store) => {
            let handle = alloc_handle();
            let wrapper = table();
            let mut guard = wrapper.lock_table();
            guard.session_stores.insert(handle, store);
            if !out_handle.is_null() {
                // SAFETY: checked non-null; the C ABI precondition of every export is that a non-null out-parameter points at a writable slot of its type.
                unsafe { *out_handle = handle };
            }
            BN_WEB_OK
        }
        Err(err) => record_failure(ctx, "SessionStore.New", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_session_store_create(
    ctx: *const bn_ctx,
    handle: u64,
    val: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    let Some(val_str) = string_text(val) else {
        return record_failure(
            ctx,
            "SessionStore.Create",
            &WebFailure::InvalidArgument("invalid val".into()),
        );
    };
    let wrapper = table();
    let mut guard = wrapper.lock_table();
    let Some(store) = guard.session_stores.get_mut(&handle) else {
        return record_failure(
            ctx,
            "SessionStore.Create",
            &WebFailure::Closed("session store closed".into()),
        );
    };
    match store.create(&val_str) {
        Ok(sid) => write_string(out, &sid),
        Err(err) => record_failure(ctx, "SessionStore.Create", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_session_store_get(
    ctx: *const bn_ctx,
    handle: u64,
    id: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    let Some(id_str) = string_text(id) else {
        return record_failure(
            ctx,
            "SessionStore.Get",
            &WebFailure::InvalidArgument("invalid id".into()),
        );
    };
    let wrapper = table();
    let mut guard = wrapper.lock_table();
    let Some(store) = guard.session_stores.get_mut(&handle) else {
        return record_failure(
            ctx,
            "SessionStore.Get",
            &WebFailure::Closed("session store closed".into()),
        );
    };
    if let Some(val) = store.get(&id_str) {
        write_string(out, &val)
    } else {
        record_failure(ctx, "SessionStore.Get", &WebFailure::SessionNotFound)
    }
}

// ---- Scraper C ABI -------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_scraper_create(_ctx: *const bn_ctx, html: *const c_char) -> u64 {
    let html_str = string_text(html).unwrap_or_default();
    let scraper = crate::web_state::Scraper::parse(&html_str)
        .unwrap_or_else(|_| crate::web_state::Scraper::empty());
    let handle = alloc_handle();
    let wrapper = table();
    let mut guard = wrapper.lock_table();
    guard.scrapers.insert(handle, scraper);
    handle
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_scraper_text(
    ctx: *const bn_ctx,
    handle: u64,
    selector: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    let Some(sel_str) = string_text(selector) else {
        return record_failure(
            ctx,
            "Scraper.Text",
            &WebFailure::InvalidArgument("invalid selector".into()),
        );
    };
    let wrapper = table();
    let guard = wrapper.lock_table();
    let Some(scraper) = guard.scrapers.get(&handle) else {
        return record_failure(ctx, "Scraper.Text", &WebFailure::Closed("scraper closed".into()));
    };
    match scraper.text(&sel_str) {
        Ok(text) => write_string(out, &text),
        Err(err) => record_failure(ctx, "Scraper.Text", &err),
    }
}

// ---- ACL C ABI -----------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_acl_create(_ctx: *const bn_ctx) -> u64 {
    let handle = alloc_handle();
    let wrapper = table();
    let mut guard = wrapper.lock_table();
    guard.acls.insert(handle, crate::web_state::Acl::default());
    handle
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_acl_allow(ctx: *const bn_ctx, handle: u64, net_str_ptr: *const c_char, prefix: i32) -> i32 {
    let Some(net_text) = string_text(net_str_ptr) else {
        return record_failure(
            ctx,
            "ACL.Allow",
            &WebFailure::InvalidArgument("invalid CIDR network".into()),
        );
    };
    let cidr_text = format!("{net_text}/{prefix}");
    let wrapper = table();
    let mut guard = wrapper.lock_table();
    let Some(acl) = guard.acls.get_mut(&handle) else {
        return record_failure(ctx, "ACL.Allow", &WebFailure::Closed("ACL closed".into()));
    };
    match acl.allow(&cidr_text) {
        Ok(()) => BN_WEB_OK,
        Err(err) => record_failure(ctx, "ACL.Allow", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_acl_deny(ctx: *const bn_ctx, handle: u64, net_str_ptr: *const c_char, prefix: i32) -> i32 {
    let Some(net_text) = string_text(net_str_ptr) else {
        return record_failure(
            ctx,
            "ACL.Deny",
            &WebFailure::InvalidArgument("invalid CIDR network".into()),
        );
    };
    let cidr_text = format!("{net_text}/{prefix}");
    let wrapper = table();
    let mut guard = wrapper.lock_table();
    let Some(acl) = guard.acls.get_mut(&handle) else {
        return record_failure(ctx, "ACL.Deny", &WebFailure::Closed("ACL closed".into()));
    };
    match acl.deny(&cidr_text) {
        Ok(()) => BN_WEB_OK,
        Err(err) => record_failure(ctx, "ACL.Deny", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_acl_check(_ctx: *const bn_ctx, handle: u64, addr_ptr: *const c_char, out: *mut i32) -> i32 {
    let allowed = string_text(addr_ptr)
        .and_then(|text| text.parse::<IpAddr>().ok())
        .is_some_and(|parsed| {
            table()
                .lock_table()
                .acls
                .get(&handle)
                .is_some_and(|acl| acl.check(parsed))
        });
    if !out.is_null() {
        // SAFETY: checked non-null; the C ABI precondition of every export is that a non-null out-parameter points at a writable slot of its type.
        unsafe { *out = i32::from(allowed) };
    }
    BN_WEB_OK
}

// ---- EgressPolicy C ABI --------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_egress_policy_new(
    ctx: *const bn_ctx,
    schemes: *const c_char,
    cidrs: *const c_char,
    ports: *const c_char,
    max_redirects: i64,
    deadline_ms: i64,
    out_handle: *mut u64,
) -> i32 {
    let schemes_str = string_text(schemes).unwrap_or_default();
    let cidrs_str = string_text(cidrs).unwrap_or_default();
    let ports_str = string_text(ports).unwrap_or_default();
    // A negative value is refused, not clamped (`EgressPolicy OR Error`).
    let (Ok(redirects), Ok(deadline)) =
        (usize::try_from(max_redirects), u64::try_from(deadline_ms))
    else {
        return record_failure(
            ctx,
            "EgressPolicy.New",
            &WebFailure::InvalidArgument(crate::web::EGRESS_POLICY_BOUNDS.into()),
        );
    };

    match crate::web::EgressPolicy::from_csv(
        &schemes_str,
        &cidrs_str,
        &ports_str,
        redirects,
        deadline,
    ) {
        Ok(policy) => {
            let handle = alloc_handle();
            let wrapper = table();
            let mut guard = wrapper.lock_table();
            guard.egress_policies.insert(handle, policy);
            if !out_handle.is_null() {
                // SAFETY: checked non-null; the C ABI precondition of every export is that a non-null out-parameter points at a writable slot of its type.
                unsafe { *out_handle = handle };
            }
            BN_WEB_OK
        }
        Err(err) => record_failure(ctx, "EgressPolicy.New", &WebFailure::InvalidArgument(err.into())),
    }
}

// ---- Client C ABI --------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_create(_ctx: *const bn_ctx) -> u64 {
    let handle = alloc_handle();
    table().lock_table().clients.insert(handle, 0);
    handle
}

/// `Client.New(logger)`: a client whose requests the logger records. It
/// cannot fail; the status keeps the `T OR Error` convention.
#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_new(_ctx: *const bn_ctx, logger: u64, out_handle: *mut u64) -> i32 {
    let handle = alloc_handle();
    table().lock_table().clients.insert(handle, logger);
    client_values::write_u64(out_handle, handle);
    BN_WEB_OK
}

fn header_blob(headers: &[(String, String)]) -> String {
    let mut blob = String::new();
    for (name, value) in headers {
        if name.contains(['\n', '\r', '\0']) || value.contains(['\n', '\r', '\0']) {
            continue;
        }
        blob.push_str(name);
        blob.push('\n');
        blob.push_str(value);
        blob.push('\n');
    }
    blob
}

fn log_client_access(logger: u64, method: &str, url: &str, access: &crate::web::ClientAccess) {
    if logger == 0 {
        return;
    }
    let Ok(method) = std::ffi::CString::new(method) else {
        return;
    };
    let Ok(url) = std::ffi::CString::new(url) else {
        return;
    };
    let Ok(headers) = std::ffi::CString::new(header_blob(&access.headers)) else {
        return;
    };
    // SAFETY: the context pointer is the program slot, valid for this call.
    let ctx = unsafe { bn_abi_program_context() };
    // SAFETY: the three pointers address the CString buffers above, which outlive this call.
    // `logger` is the handle `Client.New` stored.
    unsafe {
        bn_rt_log_client_access(
            ctx,
            logger,
            method.as_ptr(),
            url.as_ptr(),
            access.status,
            access.bytes,
            access.duration_ms,
            headers.as_ptr(),
        );
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_request(
   ctx: *const bn_ctx,
    handle: u64,
    method: *const c_char,
    url: *const c_char,
    body: *const c_char,
    out_resp_handle: *mut u64,
) -> i32 {
    client_request(
        ctx,
        "Client.Request",
        handle,
        method,
        url,
        body,
        0,
        out_resp_handle,
    )
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_request_with_policy(
   ctx: *const bn_ctx,
    handle: u64,
    method: *const c_char,
    url: *const c_char,
    body: *const c_char,
    policy_handle: u64,
    out_resp_handle: *mut u64,
) -> i32 {
    client_request(
        ctx,
        "Client.RequestWithPolicy",
        handle,
        method,
        url,
        body,
        policy_handle,
        out_resp_handle,
    )
}

/// `Client.Request` and `Client.RequestWithPolicy`: `operation` names the
/// member the program called, in its `Error`.
fn client_request(
    ctx: *const bn_ctx,
    operation: &str,
    handle: u64,
    method: *const c_char,
    url: *const c_char,
    body: *const c_char,
    policy_handle: u64,
    out_resp_handle: *mut u64,
) -> i32 {
    let (Some(method_str), Some(url_str)) = (string_text(method), string_text(url)) else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::InvalidArgument("invalid method or url".into()),
        );
    };
    let body_str = string_text(body).unwrap_or_default();
    let wrapper = table();
    let (policy, logger) = {
        let guard = wrapper.lock_table();
        let logger = guard.clients.get(&handle).copied().unwrap_or(0);
        // A policy the program named but released is refused, never dropped:
        // dropping it would connect to any destination.
        let policy = match policy_handle {
            0 => None,
            handle => match guard.egress_policies.get(&handle) {
                Some(policy) => Some(policy.clone()),
                None => {
                    return record_failure(
                        ctx,
                        operation,
                        &WebFailure::InvalidArgument(
                            crate::catalog::text("client.policy_not_live").into(),
                        ),
                    );
                }
            },
        };
        (policy, logger)
    };
    let outcome = crate::web::client::request(&method_str, &url_str, &body_str, policy.as_ref());
    if let Some(access) = &outcome.access {
        log_client_access(logger, &method_str, &url_str, access);
    }
    match outcome.result {
        Ok(response) => {
            let resp_handle = alloc_handle();
            wrapper.lock_table().responses.insert(resp_handle, response);
            if !out_resp_handle.is_null() {
                // SAFETY: checked non-null; the C ABI precondition of every export is that a non-null out-parameter points at a writable slot of its type.
                unsafe { *out_resp_handle = resp_handle };
            }
            BN_WEB_OK
        }
        Err(failure) => record_failure(ctx, operation, &failure),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_close(_ctx: *const bn_ctx, handle: u64) -> i32 {
    if let Some(logger) = table().lock_table().clients.values.get_mut(&handle) {
        *logger = 0;
    }
    BN_WEB_OK
}
