# BNWeb Standard Library 0.3

## Status

Accepted 0.3 functional scope. Phase 0 freezes exact typed signatures,
ownership, errors, limits, and lifecycle before implementation.

`BNWeb` is an explicitly imported external standard module:

```basic
IMPORT HOST.Net AS Net
IMPORT BNLog AS Log
IMPORT BNWeb AS Web
```

Every resolver and socket operation is supplied by the resolved `HOST.Net`
provider. Under `host.net.mode = "deny"` every member of `Client` that sends a
request and every `Server.Start*` is `Web.UNAVAILABLE` and opens no socket.
`BNWeb` owns HTTP policy and typed request/response values, not a
second network capability. Its logging integration uses an explicitly supplied
`BNLog` logger and never creates a hidden global logger.

## Protocol scope

0.3 requires HTTP/1.1, HTTP/2, TLS, and ALPN. Client and server adapters share
one request, response, routing, filtering, provenance, limit, and logging
pipeline. QUIC and HTTP/3 are deferred to 0.4 and are absent from the 0.3
dependency and conformance graphs.

## URL boundary

BNWeb does not sanitize a malformed URL into a different valid URL. The fixed
boundary is:

```text
parse -> validate -> canonicalize -> route match -> ordered filters -> handler
```

Invalid or ambiguous input is rejected, normally with `400 Bad Request` on the
server or a typed client error. The original string is never executed as a
route or filesystem path.

For inbound request targets, BNWeb:

- enforces the raw target and component limits before allocation;
- rejects NUL, ASCII control characters, raw backslashes, malformed percent
  escapes, and text that is not valid UTF-8 after decoding;
- splits path and query before decoding;
- percent-decodes each component exactly once;
- rejects encoded path separators (`%2F` and `%5C`, case-insensitive) and
  decoded `.` or `..` path segments;
- preserves repeated slashes and treats a trailing slash as significant;
- excludes the query from route matching;
- preserves duplicate query fields in source order;
- leaves `+` as plus in a generic URL query; form decoding is a separate
  content-type operation.

For absolute client URLs, BNWeb accepts only `http` and `https`, requires a
valid authority, rejects user information, canonicalizes scheme/host/default
port through the approved URL implementation, and never sends a fragment.
SSRF policy is applied after every resolution and redirect, for every returned
IPv4/IPv6 address.

## Routes

Routes are registered explicitly for an HTTP method and path pattern. 0.3
patterns contain literal segments and `:name` parameter segments only. Route
selection is ordered and deterministic: when two patterns match the same method
and path, literal specificity (more literal segments) precedes registration
order, and registration order breaks ties.

`Server.Route(method, pattern, handler)` registers a route. A method or a pattern
outside these rules is `Web.INVALID_ARGUMENT`; on a server that stopped the call
is `Web.CLOSED`.

Parameter names are unique within a pattern. Matching uses the canonical
decoded path produced by the URL boundary. Query fields never select a route.
No match produces `404`; a path match with an unregistered method produces `405`
and an `Allow` header listing permitted methods in sorted order. An incoming `HEAD`
request matches an explicit `HEAD` route first or falls back to a matching `GET`
route; the reply has the status and headers of that route, the length of the body
it leaves out and no body. An explicit `HEAD` route that writes no body tells no
length. An incoming `OPTIONS` request matches an explicit `OPTIONS` route first
or automatically returns `204 No Content` with the `Allow` header containing all
methods registered for that path pattern.
Regex routes, implicit controller discovery, and generic middleware/plugins are
outside 0.3.

## Filters

Filters are ordered, typed request-policy steps. They run after URL
canonicalization and route selection but before the handler. A filter may:

- continue without changing the canonical route identity;
- add bounded typed context for later filters and the handler;
- reject with an explicit response;
- stop, which fails the request.

A filter that commits the response ends the request: no later filter runs, nor
the handler. When a filter or the handler stops, nothing after it runs, the
answer is `500` with none of the text, headers or cookies written so far, and
`Server.FailedRequests` counts it; a response already committed is sent as it
is, and counts too. `Server.Dispatch` and the network follow the same rules.

`Server.AddFilter(filter)` adds a filter after those the server has. A server
takes 64; one more is `Web.LIMIT`.

Filters do not rewrite malformed URLs, re-run route matching, execute hidden
network requests, or mutate committed responses. Built-in policy covers
request/URL limits, trusted-proxy provenance, and rate/overload decisions.
Application filters use ordinary typed function values; there is no second
plugin or middleware activation model.

## Request and response

Requests expose typed method, canonical URL components, headers, peer/effective
origin, route parameters, query values, cookies, and bounded body consumption.
Responses expose explicit status, headers, bounded body writes, commit state,
and close behavior. A response starts with status 200, under `Server.Dispatch`
and over the network alike (BDFL decision, 2026-12-24). Header names/values
reject protocol-invalid controls; a committed response cannot be reset or
silently replaced.

| Member | Result |
| --- | --- |
| `Request.Method() AS STRING` | The method as the client wrote it |
| `Request.Target() AS STRING` | The canonical path of the request, the one its route is chosen by, without the query |
| `Response.Write(body AS STRING) AS VOID OR Error` | Adds `body` after what was written. `BODY_TOO_LARGE` past 8 MiB in all, with nothing added; `RESPONSE_COMMITTED` after the response was committed |
| `Response.IsCommitted() AS BOOLEAN` | Whether the response takes no more changes: after `Commit`, or when the server sent it |

### Route parameters, query values and cookies (0.6.5)

Decided (BDFL decision, 2026-10-10): a route `GET /users/:id` matches
`/users/00102`; the handler reads `request.Param("id")`, `"00102"`. A query
field never selects a route: `GET /users` serves `/users?id=00102`, and
`request.Query("id")` returns its values.

| Member | Result |
| --- | --- |
| `Request.Param(name AS STRING) AS STRING OR Error` | The `:name` segment of the matched pattern; `NOT_FOUND` when the pattern has no such parameter |
| `Request.Cookie(name AS STRING) AS STRING OR Error` | The value of the cookie `name` the client sent ([RFC 6265](https://www.rfc-editor.org/rfc/rfc6265) §5.4: `name=value` pairs separated by `;` in every `Cookie` header, a quoted value without its quotes, the first pair with that name); `NOT_FOUND` when absent |
| `Response.SetCookie(name AS STRING, value AS STRING, domain AS STRING, path AS STRING, maxAgeMs AS INTEGER) AS VOID OR Error` | Adds a `Set-Cookie` header with the default policy: `Secure`, `HttpOnly`, `SameSite=Lax` |
| `Response.SetCookieWithPolicy(name AS STRING, value AS STRING, domain AS STRING, path AS STRING, maxAgeMs AS INTEGER, secure AS BOOLEAN, httpOnly AS BOOLEAN, sameSite AS STRING) AS VOID OR Error` | The same with an explicit policy, as `CookieJar.SetWithPolicy` |
| `Response.ClearCookie(name AS STRING, domain AS STRING, path AS STRING) AS VOID OR Error` | Expires the cookie (`Max-Age=0`) |

An empty `domain` is a host-only cookie; `maxAgeMs` `0` is a session cookie
(no `Max-Age`), a negative one is `INVALID_ARGUMENT`; `Max-Age` is written in
whole seconds (rounded down). `sameSite` is
`"Strict"`, `"Lax"` or `"None"`, and `"None"` needs `secure`
(`INVALID_ARGUMENT` otherwise). A `Secure` cookie is set only on a response
to a request that arrived over TLS: on cleartext HTTP it is
`INVALID_ARGUMENT`, so a program served over `http://` passes `secure` as
`FALSE` explicitly. `ClearCookie` marks the cookie `Secure` only over TLS.
Cookie names and values are bounded and reject protocol-invalid characters
(`INVALID_ARGUMENT`).

#### The client behind a proxy

Decided (BDFL decision, 2026-12-24). `Request.PeerAddress()` is the address of
the connection. `Request.EffectiveClientAddress()` is the client the server
counts in its rate limit:

* without `trustedProxy`, the address of the connection; what a header says
  plays no part;
* with `trustedProxy`, the last value of `X-Forwarded-For`, all its lines read
  as one list: the one the proxy wrote. The values before it come from the
  client, which can write anything. When the last value is not an address as
  `Net.Address.Parse` reads one, or the header is absent, it is the address of
  the connection, never an earlier value.

`trustedProxy` trusts one proxy. Behind several, the one next to the server
replaces the header with the client it knows; otherwise every client is the
proxy before it, and shares its rate limit.

#### What the server writes in a reply

Decided (BDFL decision, 2026-12-24). The server says where a reply ends and what
becomes of its connection, so these are `INVALID_ARGUMENT` and change nothing:

* `Response.SetHeader` of `Content-Length`, `Transfer-Encoding`, `Connection`,
  `Keep-Alive`, `Proxy-Connection` or `Upgrade`, in any case. The server writes
  the length of the body the program wrote. The others belong to the connection,
  and HTTP/2 has none of them
  ([RFC 9113](https://www.rfc-editor.org/rfc/rfc9113) §8.2.2);
* `Response.SetStatus` outside 200..599. A 1xx status announces the reply still
  to come ([RFC 9110](https://www.rfc-editor.org/rfc/rfc9110) §15.2), and a
  handler gives the final one.

Duplicate headers are preserved in arrival order and accessed via `Request.Header(name)`
returning `HeaderValues OR Error` (`Count() AS INTEGER`, `Get(index AS INTEGER) AS STRING OR Error`).
Request bodies are read with an explicit maximum via `Request.Body(maximum AS INTEGER) AS STRING OR Error`
(up to the 8 MiB protocol ceiling); incoming payloads that exceed 8 MiB at the transport boundary
are rejected with status `413 Payload Too Large`. No handler receives an unbounded body.

## Server lifecycle

BN handlers are synchronous and, without `Server.UseQueue` (below), run
serially. An internal bounded
`HOST.Net` runtime may perform concurrent transport I/O, but it does not add
`ASYNC`/`AWAIT` syntax or concurrent handler execution. The explicit `Server.Dispatch`
operation invokes BN filters and route handlers; HTTP transport adapters use
the approved Rust callback bridge at its verified boundary.
Start, dispatch, overload, graceful
stop, cleanup, and idempotent close have explicit time and queue bounds.

`Server.Stop` and `Server.Close` accept nothing more and let the handlers that
run finish within the timeout: each client receives its whole answer before the
call returns, and its connection then closes. A request still waiting for its
turn or for its body answers `503`. A connection that asked for nothing yet
closes at once. At the timeout the connections left are cut and the call is
`Web.TIMEOUT`.

A connection that waits holds no thread: silent clients do not keep the server
from the others. One whose first request is not complete `headerReadMs` after it
opened, or after its TLS handshake, is closed without an answer, whatever it sent
until then. After an answer was sent whole, a connection that sends nothing for
`idleKeepAliveMs` is closed; from the first byte of the next request,
`headerReadMs` counts again.
HTTP/2 carries requests together: a client that does not answer a ping within
`idleKeepAliveMs` is closed instead.

A server with `activeConnections` connections open takes the next one and closes
the one that waits longest for its client: the client last sent or took a byte
before those of the others (BDFL decision, 2026-12-24). A connection with a
request that arrived whole and is not answered yet is never closed for this; when
every one has such a request, the new connection is refused. There is no limit
per client: that is for the firewall.

### What a server counts

The counters start at zero with the server and never go down, except the three
that say "now". A request counts the same over the network and by
`Server.Dispatch`.

| Member | Result |
| --- | --- |
| `Server.IsReady() AS BOOLEAN` | Whether the server accepts requests: from its start until `Stop` or `Close` |
| `Server.ActiveConnections() AS INTEGER` | The connections open now |
| `Server.PendingRequests() AS INTEGER` | The requests whose handler waits for its turn or runs now, on a server without `UseQueue`; those of a queue are the queue's |
| `Server.ActiveRequests() AS INTEGER` | The accepted requests whose answer is not made yet, now |
| `Server.AcceptedRequests() AS INTEGER` | The requests that arrived whole, within every limit, on a server with room for more work. One without a route counts |
| `Server.CompletedRequests() AS INTEGER` | The accepted requests whose answer was made, whatever its status |
| `Server.RejectedRequests() AS INTEGER` | The requests refused by the rate limit, or because `pendingWork` was reached |
| `Server.RateLimitedRequests() AS INTEGER` | Those of them the rate limit refused |
| `Server.TimedOutRequests() AS INTEGER` | The requests and connections that ran past a time limit |
| `Server.TotalRequestDurationMs() AS INTEGER` | The time the completed requests took, each from its acceptance to its answer: the wait for its turn, the filters and the handler |
| `Server.AverageRequestDurationMs() AS INTEGER` | That total divided by `CompletedRequests`, rounded down; `0` before the first |
| `Server.MaxRequestDurationMs() AS INTEGER` | The longest of them |

A server holds at most 128 MiB of answer bodies its clients did not take yet (BDFL
decision, 2026-12-25). An answer that passes the limit closes a connection with
more than one answer waiting: the one whose client went longest without taking a
part of them, and then the next, until the rest fits. Only HTTP/2 has several
answers on one connection. A connection with a single one is never closed for
this, so the total may pass the limit by one answer per connection.

### Static directories

`Server.Static(prefix, directory)` serves the files of `directory` under
`prefix`. The file policy is asked when the directory is mounted: one that
`HOST.FileSystem` does not let the program read is `Web.UNAVAILABLE`, with a
message that names the directory and the policy, and nothing is mounted, so a
wrong deployment shows when it starts and not at a request (BDFL decision,
2026-12-24). A directory that does not exist, or a path that is not a
directory, is `Web.INVALID_ARGUMENT`.

### Server options (0.6.15)

Decided (BDFL decision, 2026-11-12): `Web.ServerOptions` carries the
eighteen limits a server runs with (connections, backlog, pending work,
workers, header, target and body sizes, the read, keep-alive, total and
drain times, the rate limit and the proxy trust). `Server.Start` and
`Server.StartTLS` use the defaults of the build.

* `NEW Web.ServerOptions(...)` stores the values it is given and cannot
  fail: a constructor declares no `OR Error`, so it does not check them.
* `Web.ServerOptions.New(...)` checks the values and returns an `Error`
  with `Code = Web.INVALID_ARGUMENT` when one is zero, negative or above
  the bound of the build.
* `Server.StartWithOptions` and `Server.StartTLSWithOptions` check the
  options they receive the same way before they bind, and return the same
  `Error` without starting.

A program with options outside the bounds therefore goes on, with an
`Error` value it can test; it is not stopped.

```basic
IMPORT BNWeb AS Web

FUNCTION Start() AS VOID
    LET options AS Web.ServerOptions OR Error = Web.ServerOptions.New(0, 128, 64, 4, 8192, 64, 2048, 1048576, 5000, 5000, 5000, 5000, 60000, 1000, 10, 10, 1024, FALSE)
    IF options IS Error THEN
        PRINT options.Code = Web.INVALID_ARGUMENT
    END IF
END FUNCTION
```

#### What the server refuses before it reads a body

* The rate limit counts the requests of one client: the
  `EffectiveClientAddress` of its requests. The path plays no part, and a
  request for a static file or for a path without a route counts as any other.
  Past `rateLimitBurst`, and until the refill, every request answers `429` with
  `Retry-After`. `Server.Start` and `Server.StartTLS` allow a client 200
  requests at once and 100 more per second (BDFL decision, 2026-12-24).
* A request whose `Content-Length` is above `maxBodyBytes` answers `413` at
  once. A body of unknown length answers `413` at the part that passes the
  limit; the rest is not read.

`Server.Dispatch` answers a request as the network does: the same rate limit, by
the client of the request, the same static directories, `404`, `405` and
`OPTIONS`, and the same limits. It is an `Error`, and nothing is answered, only
when the server is not running.

### Input limits (0.7.7)

Decided (BDFL decision, 2026-12-24): besides the size limits above, three
limits hold while an input is read, before the rest of it is read or stored.
A host may lower each one and never raise it.

| Limit | Value | Applies to | Past it |
| --- | ---: | --- | --- |
| Request bodies in flight | 128 MiB per server | The bytes of every request body the server holds, counted as they arrive and until the request ends | The request answers `503` |
| Items | 1,000 per input | The fields of a query string (`Request.Query`); the pairs of the `Cookie` headers of a request (`Request.Cookie`); the entries of a `Query`, of a `Fields`, and of a `Form`, its fields and files together | `Web.LIMIT` |
| Nesting | 128 levels | The elements of an HTML document (`Scraper`) | `Web.LIMIT` |

A query string or a `Cookie` header past 1,000 items is refused whole,
whatever name is asked for. On a server with sessions, a request with more
than 1,000 cookies answers `431`, since its session cannot be looked up.
`Add`, `AddField` and `AddFile` refuse the entry past the limit and keep the
others.

An HTML element nests from its start tag to its end tag. Elements without an
end tag (`br`, `img`, `<path/>`) and those whose end tag HTML makes optional
(`p`, `li`, `td`, `option` and the like) add no level, and neither does the
text of a comment, `script`, `style`, `textarea` or `title`.

### Parallel handlers and server sessions (0.6.5)

Decided (BDFL decision, 2026-10-10): a server runs its handlers in
parallel on a `BNDispatch` queue the program owns:

```basic
IMPORT BNDispatch AS Dispatch
LET queue AS Dispatch.Queue OR Error = Dispatch.Queue.Concurrent(8)
server.UseQueue(queue)
server.UseSessions(1024, 900000)
LET started AS VOID OR Error = server.Start(endpoint)
```

| Member | Result |
| --- | --- |
| `Server.UseQueue(queue AS Dispatch.Queue) AS VOID OR Error` | Every request's filters and handler run as one task of `queue`: at most its workers at once |
| `Server.UseSessions(capacity AS INTEGER, idleMs AS INTEGER) AS VOID OR Error` | The server keeps at most `capacity` sessions, each forgotten after `idleMs` without a request |
| `Request.Session() AS Session OR Error` | The session of this client: the one its `sid` cookie names, or a new one |
| `Session.Id() AS STRING OR Error` | The session identifier; `UNAVAILABLE` for a `Session` built with `NEW` or when the system has no entropy for a new one (BDFL decision, 2026-12-24) |
| `Session.Get(key AS STRING) AS STRING OR Error` | The value stored under `key`; `NOT_FOUND` when absent |
| `Session.Set(key AS STRING, value AS STRING) AS VOID OR Error` | Stores `value` under `key` |
| `Session.Remove(key AS STRING) AS VOID OR Error` | Removes `key`; `NOT_FOUND` when absent |
| `Session.Rotate() AS VOID OR Error` | Gives the session a new identifier, keeping its values (call it on login) |
| `Session.End() AS VOID OR Error` | Forgets the session (call it on logout) |

`UseQueue` and `UseSessions` are called before a `Start` member; on a
started server they are `INVALID_ARGUMENT`. A handler task runs in an
isolated copy of the program, as an `ASYNC` worker does (0.7.md, "Isolation
and conformance"): handlers share no BN variable or object, and the
sessions are the state they share. Without `UseQueue`, handlers run
one at a time, each in such a copy as well. A queue with 1024 pending
tasks answers `503`; `Stop` stops accepting, then waits within its timeout
for the running tasks. Closing the queue while the server runs fails the
waiting requests with `503`.

Sessions are kept by the server and shared by every task. `Session()`
without `UseSessions` is `UNAVAILABLE`. The server writes the session
cookie itself after the handler: `sid`, `Path=/`, `HttpOnly`,
`SameSite=Lax`, and `Secure` when the request arrived over TLS. A new or
rotated session sets the cookie; `End` clears it. Identifiers come from the
system's entropy (128 bits). Bounds: a key has 1 to 128 bytes, a value at
most 4,096, a session at most 64 keys (`LIMIT` past them); a full server
forgets the session idle the longest before creating a new one.

`Id`, `Set` and `Rotate` create the session when the request has none;
`Get` and `Remove` never do, so a visitor who only reads gets no cookie.
`capacity` is 1 to 10,000 and `idleMs` 1 to 1,800,000 (30 minutes);
outside them `UseSessions` is `INVALID_ARGUMENT`. A `Session` built with
`NEW` reaches no server: its members are `UNAVAILABLE`. The in-process
`Server.Dispatch` runs the handler in the caller, never on the queue, and
keeps sessions as the network server does.

## Client and security policy

`Client.New(logger AS Log.Logger)` keeps that logger for the client
(BDFL decision, 2026-10-17). Each `Client.Request` and high-level client
transfer writes one access record through it with `Logger.Access`, in the
logger's format ([bnlog.md](bnlog.md)). The record
carries the method, the path of the URL the call names with the query
removed, the protocol `HTTP/1.1`, the status, and the response body size.
A transport failure records status `0`, which an Apache line shows as `-`.

A record also carries the [access data](bnlog.md#access-data) a syslog logger
writes when it has an enterprise number (BDFL decision, 2026-12-24):

- the duration in milliseconds, rounded up, of the exchange for a client and
  of the request for a server;
- for a server, the `X-Request-ID` its response carries;
- for a client, the first 32 response headers that are not sensitive, with the
  name in lower case and each control character replaced by `?`.

A header is sensitive when its name contains, in any case, `auth`, `cookie`,
`credential`, `key`, `password`, `secret`, `session`, `signature` or `token`,
or when it carries a URL: `Content-Location`, `Link`, `Location`, `Referer`
and `Refresh`. The query, the body, userinfo, and TLS private
material are not written. `NEW Client()` has no logger and writes nothing.

The 0.3 client has bounded cleartext connect/read/write/total timeouts,
response bodies, decompression policy, cookie jars, and connection reuse.
HTTPS servers never silently downgrade and retain the accepted
certificate/SNI/ALPN policy.

**Network admission and transport bounds** (BDFL decision, 2026-12-12;
2026-12-22). The operating system firewall owns network ingress and egress
admission; `BNWeb` does not expose application-level ingress/egress admission
policies (`EgressPolicy`, `ACL`, `Client.UsePolicy`, `Client.RequestWithPolicy`,
`Web.EGRESS_DENIED` are removed). `Client.Request` and high-level transfers
retain independent HTTP, TLS, timeout, redirect, and resource-bound rules:
at most 10 redirects, a 120000 ms total deadline, no silent HTTPS-to-HTTP
downgrade, and no automatic cross-host `Authorization` forwarding. Exceeding
the redirect limit returns `Web.TOO_MANY_REDIRECTS`.

#### Redirects a client follows

Decided (BDFL decision, 2026-12-24): a client follows 301, 302, 303, 307 and 308
as [RFC 9110](https://www.rfc-editor.org/rfc/rfc9110) §10.2.2 and §15.4 say.

* `Location` is a URL reference, resolved against the address that answered
  ([RFC 3986](https://www.rfc-editor.org/rfc/rfc3986) §5): `//host/path` names
  another host, `.` and `..` segments are resolved, and the scheme is read in any
  case. A fragment is left out. A scheme other than `http` and `https`, or user
  information, is an `Error`, and nothing more is sent.
* The next request has the method and the body of the first one, except:

| Status | Method of the request | Next request |
| --- | --- | --- |
| 301, 302 | `POST` | `GET` without a body |
| 303 | any but `GET` and `HEAD` | `GET` without a body |

A request that loses its body loses the headers that describe it too:
`Content-Type`, `Content-Length`, `Content-Encoding`, `Content-Language` and
`Content-Location`.

**HTTPS client trust roots** (BDFL decision, 2026-11-06). An HTTPS request
verifies the server's certificate chain against these roots, and against
nothing else:

1. The operating system's trust store, always: the keychain trust settings
   on macOS, the current user's `ROOT` certificate store on Windows, and the
   system CA bundle files and directories on other systems.
2. Added to it, at most one extra PEM file, chosen in this order:
   - the file named by the environment variable `BN_CA_FILE`, when it is
     set;
   - otherwise `bn-cacert.pem`, then `bn-ca.pem`, in the program's
     directory: the directory of the entry `.bn` file under `bni`, the
     directory of the executable a `bnc` build produced.

`SSL_CERT_FILE` and `SSL_CERT_DIR` do not change the roots. The request
fails with `Web.HTTP_FAILED` when `BN_CA_FILE` names a file that cannot be
read, when the chosen extra file holds no valid certificate, or when no
usable root remains; an extra file is never skipped. No mode accepts a
certificate that these roots do not vouch for. The roots are read once per
process, at the first HTTPS request that reads them successfully. The wait for that read is part of
the request: past the total deadline it returns `Web.TIMEOUT`, and the read
goes on for the requests that follow.

HTTPS servers receive certificates through the explicit external `TLSConfig`
type. `TLSConfig.FromPEM(certificatePem, privateKeyPem)` accepts bounded PEM
strings, and `Server.StartTLS(endpoint, config)` starts the synchronous handler
pipeline over Rustls with HTTP/1.1 and HTTP/2 ALPN. Private key material is
provider-owned for the configuration lifetime and excluded from logs.

The two texts (BDFL decision, 2026-12-24):

* `certificatePem` holds the certificate of the server first, then the
  intermediate ones, as in the `fullchain.pem` of a certificate authority. All of
  them go to the client, in that order.
* `privateKeyPem` holds the key of the first certificate, without a passphrase:
  `PRIVATE KEY` (PKCS#8), `EC PRIVATE KEY` (SEC 1) or `RSA PRIVATE KEY` (PKCS#1).
* A text without the block it should hold, an encrypted key, and a key that is
  not the one of the first certificate are refused with `Web.TLS_FAILED`. The
  message says which, and never repeats the text of a key.

## State, audit, and static parsing

0.3 includes isolated cookie jars, bounded in-memory sessions,
static non-executing HTML parsing, and access/error records through `BNLog`.
Geolocation is not part of the 0.3 support claim and no MMDB dataset is bundled
or downloaded. Scripts, event handlers, subresources,
and browser automation never execute. Bodies, authorization, cookies, session
identifiers, query values, and TLS private material are not logged by default.

The public state surface is explicit: `CookieJar` provides bounded set/get/
delete operations; `SessionStore` provides bounded create/get/set/delete with
idle expiry; `Scraper.Parse` and `Text(selector)` perform static extraction.
These types hold no hidden network or filesystem capability.

`SessionStore.New(capacity, idleMs)` answers `INVALID_ARGUMENT` for a capacity
outside 1 to 10,000 or an idle time outside 1 to 1,800,000 ms. `NEW
Web.SessionStore(capacity, idleMs)` declares no `OR Error`, so it stores the
failure and every member of that store reports it (BDFL decision, 2026-12-24).

`SessionStore.Create(value AS STRING) AS STRING OR Error` stores `value` and gives
its new identifier. A full store first forgets the session used longest ago.

Templates, WebSocket, ORM, OAuth, persistent/distributed sessions, browser
automation, and HTTP/3 are outside 0.3.

## Verification boundary

Conformance uses local clients, servers, DNS/resolver doubles, and certificate
fixtures. Tests cover canonicalization, ambiguous URL rejection, routes,
filters, response commit, HTTP/1.1/2 parity, TLS, limits, timeouts,
sessions, logging, static non-execution, stop, and cleanup without a public
Internet dependency.

### Client transfer, verbs, and reply data

High-level HTTP transfers return `ClientReply OR Error` (BDFL decision, 2026-10-28).
The client separates textual representations from binary payloads: text is UTF-8 `STRING`,
while binary bodies are `BNCrypto.Bytes`.

`ClientReply` methods:
- `ClientReply.Status() AS INTEGER`: the HTTP response status code (100..599).
- `ClientReply.HttpVersion() AS STRING`: protocol version (`"HTTP/1.1"`, `"HTTP/2"`, or `"HTTP/3"`).
- `ClientReply.BodySize() AS INTEGER`: raw wire body size in bytes before decompression.
- `ClientReply.TotalMs() AS INTEGER`: total exchange duration in milliseconds.
- `ClientReply.ConnectMs() AS INTEGER`: time spent establishing the transport connection.
- `ClientReply.Header(name AS STRING) AS STRING OR Error`: first value of response header, or `Web.NOT_FOUND`.
- `ClientReply.HeaderCount() AS INTEGER`: total count of response header entries.
- `ClientReply.HeaderName(index AS INTEGER) AS STRING OR Error`: name of header at index.
- `ClientReply.HeaderValue(index AS INTEGER) AS STRING OR Error`: value of header at index.
- A reply header value with bytes outside ASCII ([RFC 9110](https://www.rfc-editor.org/rfc/rfc9110) §5.5, `obs-text`) is never dropped: it is read as UTF-8 when it is valid UTF-8, otherwise as ISO-8859-1. The same text is what the client follows in `Location`, percent-encoding every byte of its UTF-8 form outside ASCII, and what a `CookieJar` stores from `Set-Cookie` and sends back in UTF-8.
- `ClientReply.BodyText(maximum AS INTEGER) AS STRING OR Error`: decodes body as strict UTF-8 string up to `maximum` bytes; returns `Web.INVALID_ARGUMENT` if invalid UTF-8 or `Web.LIMIT` if oversized.
- `ClientReply.BodyBytes(maximum AS INTEGER) AS Crypto.Bytes OR Error`: returns binary payload as `Crypto.Bytes` up to `maximum` bytes.
- `ClientReply.BodyDecodedText(maximum AS INTEGER) AS STRING OR Error`: decompresses gzip/deflate body and decodes as UTF-8 up to `maximum` bytes.
- `ClientReply.BodyDecodedBytes(maximum AS INTEGER) AS Crypto.Bytes OR Error`: decompresses gzip/deflate body and returns as `Crypto.Bytes` up to `maximum` bytes.
- `ClientReply.PeerAddress() AS Net.Address OR Error`: remote socket address.

Request structures:
- `Headers.New() AS Headers OR Error`, `.Add(name, value)`, `.Set(name, value)`, `.Count()`, `.Get(name)`: collection of request headers.
- `Query.New() AS Query OR Error`, `.Add(name, value)`, `.Encode()`: query string builder with percent-encoding (`%20` for space).
- `Fields.New() AS Fields OR Error`, `.Add(name, value)`, `.Encode()`: form field encoder (`application/x-www-form-urlencoded`, `+` for space).
- `Form.New() AS Form OR Error`, `.AddField(name, value)`, `.AddFile(name, path, contentType)`: multipart form builder.

Configuration:
- `TLSClientConfig.SystemTrust() AS TLSClientConfig OR Error`: verifies against operating system roots.
- `TLSClientConfig.Unverified() AS TLSClientConfig OR Error`: disables TLS certificate verification.
- `TLSClientConfig.WithPin(digest AS Crypto.Bytes) AS TLSClientConfig OR Error`: accepts only a server whose public key has this SHA-256: the digest (32 bytes) of the certificate's `SubjectPublicKeyInfo` in DER, not of the whole certificate. The server must prove that it has that key, under `Unverified()` too. Any other server is `Web.TLS_FAILED`.
- `TLSClientConfig.AddPin(digest AS Crypto.Bytes) AS TLSClientConfig OR Error`: adds alternative pin.
- `Proxy.Http(url AS STRING) AS Proxy OR Error`: HTTP proxy. The URL is `http://`, port 8080 when it names none; any other scheme is `Web.INVALID_URL`, since the connection to the proxy is not encrypted. An `http://` request is sent to the proxy with its whole URL. An `https://` request goes through a tunnel (`CONNECT`, [RFC 9110](https://www.rfc-editor.org/rfc/rfc9110) §9.3.6) with TLS to the server inside it, so the proxy sees only the host and the port; a tunnel the proxy refuses is `Web.HTTP_STATUS`.
- `Proxy.HttpBasic(url AS STRING, user AS STRING, password AS STRING) AS Proxy OR Error`: the same, with the credentials (Basic) sent to the proxy and never to the server.
- `RetryPolicy.None() AS RetryPolicy`: default no retry.
- `RetryPolicy.OnTransport(attempts AS INTEGER, delayMs AS INTEGER) AS RetryPolicy OR Error`: sends an idempotent request (`GET`, `HEAD`, `OPTIONS`, `TRACE`, `PUT`, `DELETE`) again after a transport failure (`TIMEOUT`, `CONNECTION_FAILED`, `HTTP_FAILED`), `attempts` sends in all. Each send has the whole time-out of the request. Any other method is sent once. `attempts` is 1 to 8 and `delayMs` 0 to 60,000; outside them the call is `Web.INVALID_ARGUMENT`.
- Address families: `Web.ADDRESS_ANY` (0), `Web.ADDRESS_IPV4` (1), `Web.ADDRESS_IPV6` (2).

Every client member that sends a request, `Client.Request` included, goes by the
proxy, cookies, TLS configuration, retry policy and address family its client
was given.

Client transfer methods:
- `Client.NewUnverified(logger AS Log.Logger) AS Client OR Error`
- `Client.UseProxy(proxy AS Proxy) AS VOID OR Error`
- `Client.UseCookies(jar AS CookieJar) AS VOID OR Error`
- `Client.UseTLS(config AS TLSClientConfig) AS VOID OR Error`
- `Client.UseRetry(retry AS RetryPolicy) AS VOID OR Error`
- `Client.UseAddresses(family AS INTEGER) AS VOID OR Error`
- HTTP verbs: `Get`, `GetDecoded`, `GetQuery`, `Head`, `Delete`, `Options`, `Post`, `PostBytes`, `PostFields`, `PostForm`, `PostJson`, `Put`, `PutBytes`, `PutFile`, `Patch`, `PatchBytes`, `RequestMethod`, `Download`, `DownloadReplace`, `DownloadResume`, `DownloadDecoded`, and their `*WithHeaders` variants taking `headers AS Headers` before `maximum`.
- `DownloadResume` asks for the bytes after those of the local file. A `206` is
  joined to the file only when its one `Content-Range` starts at the local size,
  is as long as the body and reaches the end of the file, if the server gives its
  size; otherwise the call is `Web.HTTP_FAILED`. A `200` replaces the file. On
  any `Error` the local file stays as it was. The client keeps no validator of
  the local file: a program that has one sends `If-Range` by
  `DownloadResumeWithHeaders`.
- **Decoded transfers (`GetDecoded`, `DownloadDecoded`, and `*WithHeaders` variants)** (BDFL decision, 2026-12-22; 2026-12-23): send `Accept-Encoding: gzip, deflate` unless the caller supplied `Accept-Encoding`; decode `gzip` and `deflate` responses while enforcing `maximum` on the decoded byte count (`Web.BODY_TOO_LARGE` on overflow); pass through `identity` or unencoded responses unchanged; reject unknown `Content-Encoding` tokens with `Web.UNSUPPORTED_ENCODING`. For `GetDecoded*`, the returned `ClientReply` holds the decoded body (`BodyText`/`BodyBytes` return the decoded payload directly) and `BodySize` reports the decoded byte length. For `DownloadDecoded*`, the decoded bytes are written to the destination file.

#### Cookies a client receives (0.7.7)

A `CookieJar` given to `Client.UseCookies` stores the `Set-Cookie` headers of
each reply, redirects included, by the rules of
[RFC 6265](https://www.rfc-editor.org/rfc/rfc6265) §5. A cookie that breaks one
is ignored; the request goes on.

| Attribute | Rule |
| --- | --- |
| `Domain` absent | The cookie goes back to that host only, not to its subdomains |
| `Domain` the reply's own host | The cookie goes to that host and its subdomains. To that host only when it is an IP address or a single label (`localhost`) |
| `Domain` a parent of the reply's host | The cookie goes to that domain and its subdomains. Refused when the parent has a single label (`com`) or the host is an IP address |
| `Domain` anything else | Refused |
| `Path` absent or not starting with `/` | The directory of the request: `/shop/cart` gives `/shop`, `/login` gives `/` |
| `Max-Age` | Seconds; zero or negative removes the cookie; more than 400 days counts as 400 days. Without it `Expires` decides |
| `Expires` | The date the cookie ends, read as RFC 6265 §5.1.1 says; one that passed removes the cookie, one more than 400 days ahead counts as 400 days, and a text that is no date is ignored. With neither attribute the cookie lasts one hour |
| `Secure` | The cookie goes back over `https` only |

A reply over `http` may come from anyone on the way, so it neither sets a `Secure`
cookie nor replaces or removes one: it is ignored when the jar holds a `Secure`
cookie of the same name whose domain covers its own, or the reverse, and whose
path covers its own (BDFL decision, 2026-12-24). This goes past RFC 6265 and
follows the draft that revises it
([rfc6265bis](https://datatracker.ietf.org/doc/draft-ietf-httpbis-rfc6265bis/)
§5.7), which is not approved yet.

A public suffix with more than one label (`co.uk`) is not recognised, so a host
under it can set a cookie for its siblings.

A jar keeps at most 50 cookies per domain and 3,000 in all. The next one
replaces the oldest of its domain, or of the jar. `CookieJar.Set` follows the
same count and the same longest age, and its `domain` covers the subdomains.
`CookieJar.Set` and `SetWithPolicy` refuse with `Web.INVALID_ARGUMENT` the parts
`Response.SetCookie` refuses: an empty name, domain or path, a name above 128
bytes or a value above 4,096, a control character or `;` in any part, and a space,
`=` or a character outside ASCII in the name.

## Errors

Every function and method in `BNWeb` that returns `T OR Error` yields an
`Error` value on failure with `Code`, `Operation`, `Message`, and `Cause`
(dedicated per-problem codes added by BDFL decision, 2026-12-23; code `7` is
reserved and unused). `Code` is one of:

| Constant | Value | When |
| --- | ---: | --- |
| `Web.INVALID_ARGUMENT` | 1 | A response status outside 200..599; a header the server writes itself; an unsupported method; a negative cookie age; an invalid SameSite policy or `SameSite=None` without `Secure`; an invalid session idle timeout; invalid server or client options; a `Server.Stop`/`Close` timeout outside `1..60000` |
| `Web.NOT_FOUND` | 2 | A cookie, session, session key, header, route parameter, or route that does not exist, or a scraper selector with no match |
| `Web.OUT_OF_RANGE` | 3 | An index outside a collection (`HeaderValues.Get`, `QueryValues.Get`, `ClientReply.HeaderName`/`HeaderValue`) |
| `Web.LIMIT` | 4 | Too many filters, headers, input items, nested HTML elements, session keys, or connections; socket quota exhausted on `Server.Start*`; blocked `<script>` in `Scraper.Parse` |
| `Web.CLOSED` | 5 | A client, server, response, cookie jar, or session store is closed or not accepting requests |
| `Web.TIMEOUT` | 6 | A connect, handshake, read, total transfer deadline, or `Server.Stop`/`Close` drain ran past its deadline |
| `Web.HTTP_FAILED` | 8 | A generic HTTP protocol or transport failure not covered by a more specific code |
| `Web.UNAVAILABLE` | 9 | A required capability (`FileSystem`, `Net`) or optional service (sessions not enabled) is unavailable |
| `Web.HTTP_STATUS` | 10 | An exchange or download failed because the server returned an HTTP status outside 200..299 when success was required |
| `Web.ALREADY_EXISTS` | 11 | A download target file exists and overwrite was not requested |
| `Web.UNSUPPORTED_ENCODING` | 12 | A response body `Content-Encoding` is not supported (only `gzip`, `deflate`, and `identity`) |
| `Web.INVALID_URL` | 13 | A malformed URL, unsupported scheme, or invalid bracketed host |
| `Web.DNS_FAILED` | 14 | DNS resolution failed or yielded no IP addresses |
| `Web.CONNECTION_FAILED` | 15 | TCP or proxy connection to the target failed |
| `Web.TLS_FAILED` | 16 | TLS handshake failed, untrusted certificate, pin mismatch, or invalid TLS PEM material |
| `Web.REDIRECT_FAILED` | 17 | Invalid redirect (`Location` missing/malformed, disallowed HTTPS-to-HTTP downgrade, `305`) |
| `Web.TOO_MANY_REDIRECTS` | 18 | The redirect limit was exceeded |
| `Web.BODY_TOO_LARGE` | 19 | Request, response, or decoded body exceeded `maximum` or configured byte cap |
| `Web.BIND_FAILED` | 20 | `Server.Start*` could not bind the requested address/port (in use, permission denied, unavailable) |
| `Web.ALREADY_STARTED` | 21 | `Server.Start*` called on an already-started server |
| `Web.RESPONSE_COMMITTED` | 22 | Attempted to mutate status, headers, cookies, or body after `Response.Commit()` |
| `Web.PARSE_FAILED` | 23 | `Scraper` failed to parse HTML, selector, or an oversized document |
| `Web.FILE_FAILED` | 24 | File I/O failure through `HOST.FileSystem` in `Download*`, `PutFile*`, `Form.AddFile`, or `Server.Static` |
