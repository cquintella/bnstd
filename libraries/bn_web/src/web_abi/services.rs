// ---- CookieJar C ABI -----------------------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_cookie_jar_create(ctx: *const bn_ctx) -> u64 {
    std::panic::catch_unwind(|| {
        arc_register(
            ctx,
            COOKIE_JAR_ARC_CLASS,
            Arc::new(Mutex::new(crate::web_state::CookieJar::default())),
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

    let Some(res) = with_cookie_jar(ctx, handle, |jar| {
        jar.set_with_options(
            &name_str,
            &val_str,
            &domain_str,
            &path_str,
            duration,
            options,
        )
    }) else {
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
        let Some(val) =
            with_cookie_jar(ctx, handle, |jar| jar.get(&name_str, &domain_str, &path_str))
        else {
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
        with_cookie_jar(ctx, handle, |jar| i32::try_from(jar.len()).unwrap_or(i32::MAX))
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
        let parsed = match string_text(ctx, html) {
            Some(html_str) => crate::web_state::Scraper::parse(&html_str),
            None => Err(WebFailure::InvalidArgument(txt::MSG_INVALID_HTML.into())),
        };
        arc_register(ctx, SCRAPER_ARC_CLASS, parsed, bn_web_scraper_destroy)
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
        let Some(res) = with_arc::<Result<crate::web_state::Scraper, WebFailure>, _>(
            ctx,
            handle,
            SCRAPER_ARC_CLASS,
            |parsed| match parsed {
                Ok(scraper) => scraper.text(&sel_str),
                Err(err) => Err(err.clone()),
            },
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
        super::with_ctx(ctx, |ctx| ctx.map(crate::host_facts::learn));
        arc_register(
            ctx,
            CLIENT_ARC_CLASS,
            super::ClientEntry::default(),
            bn_web_client_destroy,
        )
    })
    .unwrap_or(0)
}

// ---- AccessRecord & Logger Slot C ABI ------------------------------------

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_access_record_create(ctx: *const bn_ctx) -> u64 {
    std::panic::catch_unwind(|| {
        arc_register(
            ctx,
            ACCESS_RECORD_ARC_CLASS,
            crate::web::AccessLogRecord::default(),
            bn_web_access_record_destroy,
        )
    })
    .unwrap_or(0)
}

fn access_record_field(
    ctx: *const bn_ctx,
    handle: u64,
    extract: impl FnOnce(&crate::web::AccessLogRecord) -> &str,
) -> *mut c_char {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let value = with_arc::<crate::web::AccessLogRecord, _>(
            ctx,
            handle,
            ACCESS_RECORD_ARC_CLASS,
            |rec| extract(rec).to_owned(),
        )
        .unwrap_or_default();
        c_string(ctx, &value)
    }))
    .unwrap_or(std::ptr::null_mut())
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_access_record_remote(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    access_record_field(ctx, handle, |r| &r.remote)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_access_record_method(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    access_record_field(ctx, handle, |r| &r.method)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_access_record_path(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    access_record_field(ctx, handle, |r| &r.path)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_access_record_protocol(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    access_record_field(ctx, handle, |r| &r.protocol)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_access_record_status(ctx: *const bn_ctx, handle: u64) -> i32 {
    std::panic::catch_unwind(|| {
        with_arc::<crate::web::AccessLogRecord, _>(ctx, handle, ACCESS_RECORD_ARC_CLASS, |r| {
            i32::try_from(r.status).unwrap_or(i32::MAX)
        })
        .unwrap_or(0)
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_access_record_bytes(ctx: *const bn_ctx, handle: u64) -> i32 {
    std::panic::catch_unwind(|| {
        with_arc::<crate::web::AccessLogRecord, _>(ctx, handle, ACCESS_RECORD_ARC_CLASS, |r| {
            i32::try_from(r.bytes).unwrap_or(i32::MAX)
        })
        .unwrap_or(0)
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_access_record_referrer(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    access_record_field(ctx, handle, |r| &r.referrer)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_access_record_agent(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    access_record_field(ctx, handle, |r| &r.agent)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_access_record_duration_ms(ctx: *const bn_ctx, handle: u64) -> i32 {
    std::panic::catch_unwind(|| {
        with_arc::<crate::web::AccessLogRecord, _>(ctx, handle, ACCESS_RECORD_ARC_CLASS, |r| {
            i32::try_from(r.duration_ms).unwrap_or(i32::MAX)
        })
        .unwrap_or(0)
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_access_record_request_id(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    access_record_field(ctx, handle, |r| &r.request_id)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_access_record_headers(ctx: *const bn_ctx, handle: u64) -> *mut c_char {
    access_record_field(ctx, handle, |r| &r.headers)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_attach_logger_slot(
    ctx: *const bn_ctx,
    handle: u64,
    slot: i32,
) {
    let _ = std::panic::catch_unwind(|| {
        let _ = with_arc::<super::ClientEntry, _>(ctx, handle, CLIENT_ARC_CLASS, |entry| {
            entry.access_logs.attach_slot(slot);
        });
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_logger_slot(ctx: *const bn_ctx, handle: u64) -> i32 {
    std::panic::catch_unwind(|| {
        with_arc::<super::ClientEntry, _>(ctx, handle, CLIENT_ARC_CLASS, |entry| {
            entry.access_logs.slot()
        })
        .unwrap_or(-1)
    })
    .unwrap_or(-1)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_has_access_log(ctx: *const bn_ctx, handle: u64) -> i32 {
    std::panic::catch_unwind(|| {
        let has = with_arc::<super::ClientEntry, _>(ctx, handle, CLIENT_ARC_CLASS, |entry| {
            entry.access_logs.has_records()
        })
        .unwrap_or(false);
        i32::from(has)
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_client_take_access_log(
    ctx: *const bn_ctx,
    handle: u64,
    out_record: *mut u64,
) -> i32 {
    guarded(|| {
        let popped = with_arc::<super::ClientEntry, _>(ctx, handle, CLIENT_ARC_CLASS, |entry| {
            entry.access_logs.pop()
        })
        .flatten();
        let Some(record) = popped else {
            return record_failure(
                ctx,
                "Client.TakeAccessLog",
                &WebFailure::NotFound(txt::MSG_NO_ACCESS_RECORD.into()),
            );
        };
        let rec_handle = arc_register(
            ctx,
            ACCESS_RECORD_ARC_CLASS,
            record,
            bn_web_access_record_destroy,
        );
        write_handle(ctx, out_record, rec_handle)
    })
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_attach_logger_slot(
    ctx: *const bn_ctx,
    handle: u64,
    slot: i32,
) {
    let _ = std::panic::catch_unwind(|| {
        let _ = with_arc::<ServerEntry, _>(ctx, handle, SERVER_ARC_CLASS, |entry| {
            if let Ok(mut state) = entry.state.lock() {
                state.attach_logger_slot(slot);
            }
        });
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_logger_slot(ctx: *const bn_ctx, handle: u64) -> i32 {
    std::panic::catch_unwind(|| {
        with_arc::<ServerEntry, _>(ctx, handle, SERVER_ARC_CLASS, |entry| {
            entry
                .state
                .lock()
                .map_or(-1, |state| state.logger_slot())
        })
        .unwrap_or(-1)
    })
    .unwrap_or(-1)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_has_access_log(ctx: *const bn_ctx, handle: u64) -> i32 {
    std::panic::catch_unwind(|| {
        let has = with_arc::<ServerEntry, _>(ctx, handle, SERVER_ARC_CLASS, |entry| {
            entry
                .state
                .lock()
                .is_ok_and(|state| state.has_access_log())
        })
        .unwrap_or(false);
        i32::from(has)
    })
    .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "C" fn bn_web_server_take_access_log(
    ctx: *const bn_ctx,
    handle: u64,
    out_record: *mut u64,
) -> i32 {
    guarded(|| {
        let popped = with_arc::<ServerEntry, _>(ctx, handle, SERVER_ARC_CLASS, |entry| {
            entry
                .state
                .lock()
                .ok()
                .and_then(|mut state| state.take_access_log())
        })
        .flatten();
        let Some(record) = popped else {
            return record_failure(
                ctx,
                "Server.TakeAccessLog",
                &WebFailure::NotFound(txt::MSG_NO_ACCESS_RECORD.into()),
            );
        };
        let rec_handle = arc_register(
            ctx,
            ACCESS_RECORD_ARC_CLASS,
            record,
            bn_web_access_record_destroy,
        );
        write_handle(ctx, out_record, rec_handle)
    })
}

pub(crate) fn log_client_access(
    ctx: *const bn_ctx,
    client_handle: u64,
    method: &str,
    url: &str,
    access: &crate::web::ClientAccess,
) {
    let (remote, path) = crate::web::sanitized_url_parts(url);
    let record = crate::web::AccessLogRecord {
        remote,
        method: method.to_owned(),
        path,
        protocol: "HTTP/1.1".to_owned(),
        status: access.status,
        bytes: access.bytes,
        duration_ms: access.duration_ms,
        headers: crate::web::logged_headers(&access.headers),
        ..crate::web::AccessLogRecord::default()
    };
    let _ = with_arc::<super::ClientEntry, _>(ctx, client_handle, CLIENT_ARC_CLASS, |entry| {
        entry.access_logs.push(record);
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
        if let Err(failure) = super::active_client(ctx, handle) {
            return record_failure(ctx, "Client.Request", &failure);
        }
        let outcome = crate::web::client::request(&method_str, &url_str, &body_str, None);
        if let Some(access) = &outcome.access {
            log_client_access(ctx, handle, &method_str, &url_str, access);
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
            entry.access_logs.attach_slot(-1);
        });
        BN_WEB_OK
    })
}
