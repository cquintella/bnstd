//! Preserve the original users API authentication/session assertions after source extraction.

mod support;
use support::{Served, http_exchange};

/// `examples/bnweb/users_api.bn` over real HTTP:
/// `POST /auth` checks the form and keeps the user in a server
/// session, rotating its id; `GET /users?id=` and `GET /users/:id` need it;
/// `POST /logout` ends it, and the old id is refused afterwards.
#[test]
fn bnweb_users_api_example_authenticates_and_serves_users() {
    let Some(served) = Served::start("examples/bnweb/users_api.bn", &[]) else {
        return;
    };
    let port = served.port;
    let form_post = |target: &str, form: &str, cookie: &str| {
        format!(
            "POST {target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n{cookie}\
             Content-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n{form}",
            form.len()
        )
    };
    let get = |target: &str, cookie: &str| {
        format!("GET {target} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n{cookie}\r\n")
    };
    let rejected = http_exchange(port, &form_post("/auth", "user=ana&password=wrong", ""));
    let accepted = http_exchange(port, &form_post("/auth", "user=ana&password=bn-secret", ""));
    let sid = accepted
        .1
        .iter()
        .find_map(|cookie| cookie.strip_prefix("sid="))
        .and_then(|cookie| cookie.split(';').next())
        .unwrap_or_default()
        .to_owned();
    let session = format!("Cookie: sid={sid}\r\n");
    let anonymous = http_exchange(port, &get("/users?id=00102", ""));
    let by_query = http_exchange(port, &get("/users?id=00102", &session));
    let by_path = http_exchange(port, &get("/users/00103", &session));
    let missing = http_exchange(port, &get("/users/00999", &session));
    let forged = http_exchange(port, &get("/users/00102", "Cookie: sid=s0123\r\n"));
    let logout = http_exchange(port, &form_post("/logout", "", &session));
    let replayed = http_exchange(port, &get("/users/00102", &session));
    let (code, _) = served.stop();
    assert_eq!(code, 0);
    assert!(rejected.0.starts_with("HTTP/1.1 401"), "{rejected:?}");
    assert!(
        rejected.1.is_empty(),
        "no session for a failed login: {rejected:?}"
    );
    assert!(accepted.0.starts_with("HTTP/1.1 200"), "{accepted:?}");
    assert_eq!(accepted.2, "authenticated");
    assert_eq!(sid.len(), 33, "{accepted:?}");
    assert!(
        accepted.1[0].ends_with("; Path=/; HttpOnly; SameSite=Lax"),
        "{accepted:?}"
    );
    assert!(anonymous.0.starts_with("HTTP/1.1 401"), "{anonymous:?}");
    assert!(
        anonymous.1.is_empty(),
        "reading creates no session: {anonymous:?}"
    );
    assert_eq!(by_query.2, r#"{"id":"00102","name":"Ana"}"#);
    assert_eq!(by_path.2, r#"{"id":"00103","name":"Carla"}"#);
    assert!(missing.0.starts_with("HTTP/1.1 404"), "{missing:?}");
    assert!(forged.0.starts_with("HTTP/1.1 401"), "{forged:?}");
    assert_eq!(
        logout.1,
        ["sid=; Path=/; Max-Age=0; HttpOnly; SameSite=Lax"],
        "{logout:?}"
    );
    assert!(replayed.0.starts_with("HTTP/1.1 401"), "{replayed:?}");
}
