// ---- CookieJar C ABI -----------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_cookie_jar_create(ctx: *const bn_ctx) -> u64 {
    std::panic::catch_unwind(|| {
        arc_register(
            ctx,
            COOKIE_JAR_ARC_CLASS,
            crate::web_state::CookieJar::default(),
            bn_web_cookie_jar_destroy,
        )
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_cookie_jar_set(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    val: *const c_char,
    domain: *const c_char,
    path: *const c_char,
    max_age_ms: i32,
) -> i32 {
    guarded(|| {
        set_jar_cookie(
            ctx,
            handle,
            "CookieJar.Set",
            name,
            val,
            domain,
            path,
            i64::from(max_age_ms),
            Ok(CookieOptions::default()),
        )
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_cookie_jar_set_with_policy(
    ctx: *const bn_ctx,
    handle: u64,
    name: *const c_char,
    val: *const c_char,
    domain: *const c_char,
    path: *const c_char,
    max_age_ms: i32,
    secure: i32,
    http_only: i32,
    same_site: *const c_char,
) -> i32 {
    guarded(|| {
        set_jar_cookie(
            ctx,
            handle,
            "CookieJar.SetWithPolicy",
            name,
            val,
            domain,
            path,
            i64::from(max_age_ms),
            cookie_policy(ctx, secure, http_only, same_site),
        )
    })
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
    let (Some(name_str), Some(val_str)) = (string_text(ctx, name), string_text(ctx, val)) else {
        return record_failure(
            ctx,
            operation,
            &WebFailure::InvalidArgument("invalid cookie name or val".into()),
        );
    };
    let domain_str = string_text(ctx, domain).unwrap_or_default();
    let path_str = string_text(ctx, path).unwrap_or_default();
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
    guarded(|| {
        let (Some(name_str), Some(domain_str), Some(path_str)) = (
            string_text(ctx, name),
            string_text(ctx, domain),
            string_text(ctx, path),
        ) else {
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
            write_string(ctx, out, &val)
        } else {
            record_failure(ctx, "CookieJar.Get", &WebFailure::CookieNotFound)
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_cookie_jar_count(ctx: *const bn_ctx, handle: u64) -> i32 {
    std::panic::catch_unwind(|| {
        with_arc::<crate::web_state::CookieJar, _>(ctx, handle, COOKIE_JAR_ARC_CLASS, |jar| {
            i32::try_from(jar.len()).unwrap_or(i32::MAX)
        })
        .unwrap_or(0)
    })
    .unwrap_or(0)
}

// ---- SessionStore C ABI --------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_session_store_new(
    ctx: *const bn_ctx,
    capacity: i32,
    idle_ms: i32,
    out_handle: *mut u64,
) -> i32 {
    guarded(|| {
        let idle_duration =
            std::time::Duration::from_millis(u64::try_from(i64::from(idle_ms).max(1)).unwrap_or(1));
        match crate::web_state::SessionStore::new(i128::from(capacity), idle_duration) {
            Ok(store) => {
                let handle = arc_register(
                    ctx,
                    SESSION_STORE_ARC_CLASS,
                    store,
                    bn_web_session_store_destroy,
                );
                write_handle(ctx, out_handle, handle)
            }
            Err(err) => record_failure(ctx, "SessionStore.New", &err),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_session_store_create(
    ctx: *const bn_ctx,
    handle: u64,
    val: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    guarded(|| {
        let Some(val_str) = string_text(ctx, val) else {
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
            Ok(sid) => write_string(ctx, out, &sid),
            Err(err) => record_failure(ctx, "SessionStore.Create", &err),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_session_store_get(
    ctx: *const bn_ctx,
    handle: u64,
    id: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    guarded(|| {
        let Some(id_str) = string_text(ctx, id) else {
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
            write_string(ctx, out, &val)
        } else {
            record_failure(ctx, "SessionStore.Get", &WebFailure::SessionNotFound)
        }
    })
}

// ---- Scraper C ABI -------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_scraper_create(ctx: *const bn_ctx, html: *const c_char) -> u64 {
    std::panic::catch_unwind(|| {
        let html_str = string_text(ctx, html).unwrap_or_default();
        let scraper = crate::web_state::Scraper::parse(&html_str)
            .unwrap_or_else(|_| crate::web_state::Scraper::empty());
        arc_register(ctx, SCRAPER_ARC_CLASS, scraper, bn_web_scraper_destroy)
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_scraper_text(
    ctx: *const bn_ctx,
    handle: u64,
    selector: *const c_char,
    out: *mut *mut c_char,
) -> i32 {
    guarded(|| {
        let Some(sel_str) = string_text(ctx, selector) else {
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
            return record_failure(
                ctx,
                "Scraper.Text",
                &WebFailure::Closed("scraper closed".into()),
            );
        };
        match res {
            Ok(text) => write_string(ctx, out, &text),
            Err(err) => record_failure(ctx, "Scraper.Text", &err),
        }
    })
}

// ---- Client C ABI --------------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_create(ctx: *const bn_ctx) -> u64 {
    std::panic::catch_unwind(|| {
        arc_register(
            ctx,
            CLIENT_ARC_CLASS,
            super::ClientEntry::default(),
            bn_web_client_destroy,
        )
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_new(
    ctx: *const bn_ctx,
    logger: u64,
    out_handle: *mut u64,
) -> i32 {
    guarded(|| {
        let entry = super::ClientEntry {
            logger,
            closed: false,
        };
        let handle = arc_register(ctx, CLIENT_ARC_CLASS, entry, bn_web_client_destroy);
        write_handle(ctx, out_handle, handle)
    })
}

/// Sink writing straight to stdout/filesystem for the server's background
/// thread (no active call context; the server has already checked capabilities
/// when configured).
struct DirectSink;

impl bn_core_log::LogSink for DirectSink {
    fn timestamp(&self) -> String {
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .unwrap_or(0);
        format_rfc3339(ms)
    }

    fn console(&self, line: &str) -> std::io::Result<()> {
        use std::io::Write as _;
        let mut out = std::io::stdout().lock();
        out.write_all(line.as_bytes())?;
        out.write_all(b"\n")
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
    host: bn_host_v1,
    host_context: *mut c_void,
}

struct HostLogFile {
    host: bn_host_v1,
    host_context: *mut c_void,
    file: u64,
}

impl std::io::Write for HostLogFile {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        let Ok(length) = i64::try_from(buffer.len()) else {
            return Err(std::io::Error::from(std::io::ErrorKind::InvalidInput));
        };
        let status = (self.host.file_write)(self.host_context, self.file, buffer.as_ptr(), length);
        if status == BN_OK {
            Ok(buffer.len())
        } else {
            Err(bn_provider_abi::abi_types::io_error_from_host_status(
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
        if status != BN_OK {
            return Err(bn_provider_abi::abi_types::io_error_from_host_status(
                status,
                std::io::ErrorKind::BrokenPipe,
            ));
        }
        let nl = b"\n";
        let status = (self.host.console_write)(self.host_context, nl.as_ptr(), 1);
        if status != BN_OK {
            return Err(bn_provider_abi::abi_types::io_error_from_host_status(
                status,
                std::io::ErrorKind::BrokenPipe,
            ));
        }
        Ok(())
    }

    fn flush_console(&self) -> std::io::Result<()> {
        let status = (self.host.console_flush)(self.host_context);
        if status == BN_OK {
            Ok(())
        } else {
            Err(bn_provider_abi::abi_types::io_error_from_host_status(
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
        if status != BN_OK {
            return Err(bn_provider_abi::abi_types::io_error_from_host_status(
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
    let Some((host, host_context)) = with_ctx(ctx, |c| {
        let c = c?;
        if c.host.is_null() {
            return None;
        }
        // SAFETY: `c.host` is non-null and valid for this call.
        Some((unsafe { *c.host }, c.host_context))
    }) else {
        return;
    };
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
    let _ = with_arc::<bn_core_log::Logger, _>(ctx, logger, LOG_LOGGER_ARC_CLASS, |log| {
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
    guarded(|| {
        let (Some(method_str), Some(url_str)) = (string_text(ctx, method), string_text(ctx, url))
        else {
            return record_failure(
                ctx,
                "Client.Request",
                &WebFailure::InvalidArgument("invalid method or url".into()),
            );
        };
        let body_str = string_text(ctx, body).unwrap_or_default();
        let logger = match super::active_client_logger(ctx, handle) {
            Ok(logger) => logger,
            Err(failure) => return record_failure(ctx, "Client.Request", &failure),
        };
        let outcome = crate::web::client::request(&method_str, &url_str, &body_str, None);
        if let Some(access) = &outcome.access {
            log_client_access(ctx, logger, &method_str, &url_str, access);
        }
        match outcome.result {
            Ok(response) => {
                let resp_handle = arc_register(
                    ctx,
                    RESPONSE_ARC_CLASS,
                    response,
                    bn_web_response_destroy,
                );
                write_handle(ctx, out_resp_handle, resp_handle)
            }
            Err(failure) => record_failure(ctx, "Client.Request", &failure),
        }
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_close(ctx: *const bn_ctx, handle: u64) -> i32 {
    guarded(|| {
        let _ = with_arc::<super::ClientEntry, _>(ctx, handle, CLIENT_ARC_CLASS, |entry| {
            entry.closed = true;
            entry.logger = 0;
        });
        BN_WEB_OK
    })
}
