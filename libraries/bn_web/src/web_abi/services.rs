// ---- CookieJar C ABI -----------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_cookie_jar_create(ctx: *const bn_ctx) -> u64 {
    arc_register(
        ctx,
        COOKIE_JAR_ARC_CLASS,
        crate::web_state::CookieJar::default(),
        bn_rt_web_cookie_jar_destroy,
    )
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

    let Some(res) = with_arc::<crate::web_state::CookieJar, _>(
        ctx,
        handle,
        COOKIE_JAR_ARC_CLASS,
        |jar| {
            jar.set_with_options(
                &name_str,
                &val_str,
                &domain_str,
                &path_str,
                duration,
                options,
            )
        },
    ) else {
        return record_failure(ctx, operation, &WebFailure::Closed("cookie jar closed".into()));
    };
    match res {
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
    let Some(val) = with_arc::<crate::web_state::CookieJar, _>(
        ctx,
        handle,
        COOKIE_JAR_ARC_CLASS,
        |jar| jar.get(&name_str, &domain_str, &path_str),
    ) else {
        return record_failure(
            ctx,
            "CookieJar.Get",
            &WebFailure::Closed("cookie jar closed".into()),
        );
    };
    if let Some(val) = val {
        write_string(out, &val)
    } else {
        record_failure(ctx, "CookieJar.Get", &WebFailure::CookieNotFound)
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_cookie_jar_count(ctx: *const bn_ctx, handle: u64) -> i64 {
    with_arc::<crate::web_state::CookieJar, _>(ctx, handle, COOKIE_JAR_ARC_CLASS, |jar| {
        i64::try_from(jar.len()).unwrap_or(i64::MAX)
    })
    .unwrap_or(0)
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
            let handle = arc_register(
                ctx,
                SESSION_STORE_ARC_CLASS,
                store,
                bn_rt_web_session_store_destroy,
            );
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
    let Some(res) = with_arc::<crate::web_state::SessionStore, _>(
        ctx,
        handle,
        SESSION_STORE_ARC_CLASS,
        |store| store.create(&val_str),
    ) else {
        return record_failure(
            ctx,
            "SessionStore.Create",
            &WebFailure::Closed("session store closed".into()),
        );
    };
    match res {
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
    let Some(val) = with_arc::<crate::web_state::SessionStore, _>(
        ctx,
        handle,
        SESSION_STORE_ARC_CLASS,
        |store| store.get(&id_str),
    ) else {
        return record_failure(
            ctx,
            "SessionStore.Get",
            &WebFailure::Closed("session store closed".into()),
        );
    };
    if let Some(val) = val {
        write_string(out, &val)
    } else {
        record_failure(ctx, "SessionStore.Get", &WebFailure::SessionNotFound)
    }
}

// ---- Scraper C ABI -------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_scraper_create(ctx: *const bn_ctx, html: *const c_char) -> u64 {
    let html_str = string_text(html).unwrap_or_default();
    let scraper = crate::web_state::Scraper::parse(&html_str)
        .unwrap_or_else(|_| crate::web_state::Scraper::empty());
    arc_register(ctx, SCRAPER_ARC_CLASS, scraper, bn_rt_web_scraper_destroy)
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
    let Some(res) = with_arc::<crate::web_state::Scraper, _>(
        ctx,
        handle,
        SCRAPER_ARC_CLASS,
        |scraper| scraper.text(&sel_str),
    ) else {
        return record_failure(ctx, "Scraper.Text", &WebFailure::Closed("scraper closed".into()));
    };
    match res {
        Ok(text) => write_string(out, &text),
        Err(err) => record_failure(ctx, "Scraper.Text", &err),
    }
}

// ---- ACL C ABI -----------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_acl_create(ctx: *const bn_ctx) -> u64 {
    arc_register(
        ctx,
        ACL_ARC_CLASS,
        crate::web_state::Acl::default(),
        bn_rt_web_acl_destroy,
    )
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
    let Some(res) = with_arc::<crate::web_state::Acl, _>(ctx, handle, ACL_ARC_CLASS, |acl| {
        acl.allow(&cidr_text)
    }) else {
        return record_failure(ctx, "ACL.Allow", &WebFailure::Closed("ACL closed".into()));
    };
    match res {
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
    let Some(res) = with_arc::<crate::web_state::Acl, _>(ctx, handle, ACL_ARC_CLASS, |acl| {
        acl.deny(&cidr_text)
    }) else {
        return record_failure(ctx, "ACL.Deny", &WebFailure::Closed("ACL closed".into()));
    };
    match res {
        Ok(()) => BN_WEB_OK,
        Err(err) => record_failure(ctx, "ACL.Deny", &err),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_acl_check(ctx: *const bn_ctx, handle: u64, addr_ptr: *const c_char, out: *mut i32) -> i32 {
    let allowed = string_text(addr_ptr)
        .and_then(|text| text.parse::<IpAddr>().ok())
        .is_some_and(|parsed| {
            with_arc::<crate::web_state::Acl, _>(ctx, handle, ACL_ARC_CLASS, |acl| {
                acl.check(parsed)
            })
            .unwrap_or(false)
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
            let handle = arc_register(
                ctx,
                EGRESS_POLICY_ARC_CLASS,
                policy,
                bn_rt_web_egress_policy_destroy,
            );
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
pub extern "C" fn bn_web_client_create(ctx: *const bn_ctx) -> u64 {
    arc_register(ctx, CLIENT_ARC_CLASS, 0_u64, bn_rt_web_client_destroy)
}

/// `Client.New(logger)`: a client whose requests the logger records. It
/// cannot fail; the status keeps the `T OR Error` convention.
#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_new(ctx: *const bn_ctx, logger: u64, out_handle: *mut u64) -> i32 {
    let handle = arc_register(ctx, CLIENT_ARC_CLASS, logger, bn_rt_web_client_destroy);
    client_values::write_u64(out_handle, handle);
    BN_WEB_OK
}

struct DirectSink;

impl bn_core_log::LogSink for DirectSink {
    fn timestamp(&self) -> String {
        let millis = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .unwrap_or(0);
        format_rfc3339(millis)
    }

    fn console(&self, line: &str) -> std::io::Result<()> {
        use std::io::Write as _;
        let mut stdout = std::io::stdout().lock();
        stdout.write_all(line.as_bytes())?;
        stdout.write_all(b"\n")
    }

    fn flush_console(&self) -> std::io::Result<()> {
        use std::io::Write as _;
        std::io::stdout().lock().flush()
    }

    fn open_append(&self, path: &std::path::Path) -> std::io::Result<Box<dyn std::io::Write>> {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        Ok(Box::new(file))
    }
}

pub(crate) fn attach_server_logger(
    ctx: *const bn_ctx,
    logger_handle: u64,
    server: &mut crate::web::ServerState,
) {
    if let Some(logger) = with_arc::<bn_core_log::Logger, _>(
        ctx,
        logger_handle,
        LOG_LOGGER_ARC_CLASS,
        |log| log.clone(),
    ) {
        let sink = Arc::new(DirectSink);
        server.set_logger(Arc::new(Mutex::new(logger)), sink);
    }
}

struct HostLogSink {
    host: bn_abi::bn_host_v1,
    host_context: *mut c_void,
}

struct HostLogFile {
    host: bn_abi::bn_host_v1,
    host_context: *mut c_void,
    file: u64,
}

impl std::io::Write for HostLogFile {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        let Ok(length) = i64::try_from(buffer.len()) else {
            return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput));
        };
        let status = (self.host.file_write)(self.host_context, self.file, buffer.as_ptr(), length);
        if status == bn_abi::BN_OK {
            Ok(buffer.len())
        } else {
            Err(bn_abi::io_error_from_host_status(
                status,
                std::io::ErrorKind::BrokenPipe,
            ))
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Drop for HostLogFile {
    fn drop(&mut self) {
        let _ = (self.host.file_close)(self.host_context, self.file);
    }
}

fn format_rfc3339(epoch_ms: i64) -> String {
    let secs = epoch_ms.div_euclid(1000);
    let millis = epoch_ms.rem_euclid(1000);
    let days = secs.div_euclid(86_400);
    let day_secs = secs.rem_euclid(86_400);
    let hour = day_secs / 3600;
    let minute = (day_secs % 3600) / 60;
    let second = day_secs % 60;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z")
}

impl bn_core_log::LogSink for HostLogSink {
    fn timestamp(&self) -> String {
        format_rfc3339((self.host.timestamp_ms)(self.host_context))
    }

    fn console(&self, line: &str) -> std::io::Result<()> {
        let bytes = line.as_bytes();
        let Ok(len) = i64::try_from(bytes.len()) else {
            return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput));
        };
        let status = (self.host.console_write)(self.host_context, bytes.as_ptr(), len);
        if status != bn_abi::BN_OK {
            return Err(bn_abi::io_error_from_host_status(
                status,
                std::io::ErrorKind::BrokenPipe,
            ));
        }
        let nl = b"\n";
        let status = (self.host.console_write)(self.host_context, nl.as_ptr(), 1);
        if status != bn_abi::BN_OK {
            return Err(bn_abi::io_error_from_host_status(
                status,
                std::io::ErrorKind::BrokenPipe,
            ));
        }
        Ok(())
    }

    fn flush_console(&self) -> std::io::Result<()> {
        let status = (self.host.console_flush)(self.host_context);
        if status == bn_abi::BN_OK {
            Ok(())
        } else {
            Err(bn_abi::io_error_from_host_status(
                status,
                std::io::ErrorKind::BrokenPipe,
            ))
        }
    }

    fn open_append(&self, path: &std::path::Path) -> std::io::Result<Box<dyn std::io::Write>> {
        let Some(text) = path.to_str() else {
            return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput));
        };
        let Ok(path_c) = std::ffi::CString::new(text) else {
            return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput));
        };
        let mut file = 0_u64;
        let status = (self.host.file_open_append)(self.host_context, path_c.as_ptr(), &raw mut file);
        if status != bn_abi::BN_OK {
            return Err(bn_abi::io_error_from_host_status(
                status,
                std::io::ErrorKind::PermissionDenied,
            ));
        }
        Ok(Box::new(HostLogFile {
            host: self.host,
            host_context: self.host_context,
            file,
        }))
    }
}

pub(crate) fn log_client_access(
    ctx: *const bn_ctx,
    logger: u64,
    method: &str,
    url: &str,
    access: &crate::web::ClientAccess,
) {
    if logger == 0 {
        return;
    }
    let ctx = effective_ctx(ctx);
    if ctx.is_null() {
        return;
    }
    // SAFETY: `ctx` is non-null and valid for the active call.
    let host_ptr = unsafe { (*ctx).host };
    if host_ptr.is_null() {
        return;
    }
    // SAFETY: `host_ptr` points at a live `bn_host_v1`.
    let host = unsafe { *host_ptr };
    // SAFETY: `ctx` is non-null and valid.
    let host_context = unsafe { (*ctx).host_context };
    let sink = HostLogSink { host, host_context };
    let header_refs: Vec<(&str, &str)> = access
        .headers
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let fields = bn_core_log::http_client_access(
        method,
        url,
        access.status,
        access.bytes,
        access.duration_ms,
        &header_refs,
    );
    let _ = with_arc::<bn_core_log::Logger, _>(ctx, logger, c"BNLog.Logger", |log| {
        let _ = log.write_access(&sink, &fields);
    });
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
    ensure_socket_quota_hooks();
    let (Some(method_str), Some(url_str)) = (string_text(method), string_text(url)) else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::InvalidArgument("invalid method or url".into()),
        );
    };
    let body_str = string_text(body).unwrap_or_default();
    let logger = with_arc::<u64, _>(ctx, handle, CLIENT_ARC_CLASS, |id| *id).unwrap_or(0);
    // A policy the program named but released is refused, never dropped:
    // dropping it would connect to any destination.
    let policy = match policy_handle {
        0 => None,
        policy_id => match with_arc::<crate::web::EgressPolicy, _>(
            ctx,
            policy_id,
            EGRESS_POLICY_ARC_CLASS,
            |p| p.clone(),
        ) {
            Some(policy) => Some(policy),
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
    let outcome = crate::web::client::request(&method_str, &url_str, &body_str, policy.as_ref());
    if let Some(access) = &outcome.access {
        log_client_access(ctx, logger, &method_str, &url_str, access);
    }
    match outcome.result {
        Ok(response) => {
            let resp_handle = arc_register(
                ctx,
                RESPONSE_ARC_CLASS,
                response,
                bn_rt_web_response_destroy,
            );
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
pub extern "C" fn bn_web_client_close(ctx: *const bn_ctx, handle: u64) -> i32 {
    let _ = with_arc::<u64, _>(ctx, handle, CLIENT_ARC_CLASS, |logger| {
        *logger = 0;
    });
    BN_WEB_OK
}

// ---- Process Socket Quota Hook ------------------------------------------

// SAFETY: matches the `bn_rt_net_socket_*` exports in the linked `bn_rt` archive.
unsafe extern "C" {
    fn bn_rt_net_socket_acquire(max_sockets: usize) -> i32;
    fn bn_rt_net_socket_release();
    fn bn_rt_net_socket_active_count() -> usize;
}

fn socket_quota_acquire(max: usize) -> bool {
    // SAFETY: pure atomic quota call into the linked `bn_rt` archive.
    unsafe { bn_rt_net_socket_acquire(max) != 0 }
}

fn socket_quota_release() {
    // SAFETY: pairs with `socket_quota_acquire` on the linked `bn_rt` archive.
    unsafe { bn_rt_net_socket_release() };
}

fn socket_quota_count() -> usize {
    // SAFETY: pure atomic load in the linked `bn_rt` archive.
    unsafe { bn_rt_net_socket_active_count() }
}

/// Routes `bn_web`'s `bn_core_net::SocketPermit` accounting through the single
/// linked `bn_rt` archive so `HOST.Net` and `BNWeb` share one process socket quota.
pub(crate) fn ensure_socket_quota_hooks() {
    static HOOKS_REGISTERED: std::sync::Once = std::sync::Once::new();
    HOOKS_REGISTERED.call_once(|| {
        bn_core_net::set_quota_hooks(
            socket_quota_acquire,
            socket_quota_release,
            socket_quota_count,
        );
    });
}
