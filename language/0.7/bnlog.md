# BNLog Standard Library 0.7

## Status

Accepted 0.7 contract (BDFL decision, 2026-12-15). `BNLog` is an explicitly imported standard library module implemented in pure Basic Next (`modules/bn/BNLog.bn`), with no native provider or C ABI dependency.

```basic
IMPORT BNLog AS Log
```

## Dependency direction

`BNLog` depends only on core Basic Next capabilities:

- `HOST.Clock` (and `Timestamp.Format`) for UTC timestamps;
- `HOST.FileSystem` for file and named-pipe destinations;
- `HOST.Net` for UDP (RFC 5426) and TCP (RFC 6587) syslog destinations;
- standard output (`PRINT`) and standard error (`EPRINT`) for pipe destinations.

```text
HOST.Clock ──────┐
HOST.FileSystem ─┼─ BNLog ─▶ BNWeb
HOST.Net ────────┤
PRINT / EPRINT ──┘
```

`BNLog` must not depend on `BNWeb`.

## Logging model

A logger writes single-line records to one destination in one format (`FORMAT_SYSLOG` or `FORMAT_APACHE`) at or below its minimum severity threshold (`Level`).

The 8 standard RFC 5424 severity levels are exposed as constants on `Level`:

```basic
EXPORT CLASS Level
    PUBLIC STATIC EMERG AS INTEGER = 0
    PUBLIC STATIC ALERT AS INTEGER = 1
    PUBLIC STATIC CRIT AS INTEGER = 2
    PUBLIC STATIC ERROR AS INTEGER = 3
    PUBLIC STATIC WARN AS INTEGER = 4
    PUBLIC STATIC NOTICE AS INTEGER = 5
    PUBLIC STATIC INFO AS INTEGER = 6
    PUBLIC STATIC DEBUG AS INTEGER = 7
END CLASS
```

Lower numeric priority means higher severity. The default minimum level of a new `Logger` is `Level.INFO` (`6`).

## Constants

```basic
EXPORT CONST FORMAT_SYSLOG AS INTEGER = 1
EXPORT CONST FORMAT_APACHE AS INTEGER = 2
EXPORT CONST PIPE_STDOUT AS INTEGER = 1
EXPORT CONST PIPE_STDERR AS INTEGER = 2
```

- Any `format` integer passed to `ToFile` or `ToPipe` other than `FORMAT_APACHE` selects `FORMAT_SYSLOG`.
- Any `stream` integer passed to `ToPipe` other than `PIPE_STDERR` selects `PIPE_STDOUT`.

## Records

```basic
EXPORT STRUCT Apache
    remote AS STRING
    method AS STRING
    path AS STRING
    protocol AS STRING
    status AS INTEGER
    bytes AS INTEGER
    referrer AS STRING
    agent AS STRING
    durationMs AS INTEGER
    requestId AS STRING
    headers AS STRING
END STRUCT
```

An unset field (`""`, `status <= 0`, or `bytes <= 0`) renders as `-` in Apache Combined Log Format. `durationMs`, `requestId` and `headers` never appear in an Apache line; a syslog record carries them as [access data](#access-data).

## Pure formatters

`BNLog` exports two pure formatting functions with no I/O or host dependency:

```basic
EXPORT FUNCTION FormatSyslog(level AS INTEGER, timestamp AS STRING, hostname AS STRING, appName AS STRING, message AS STRING) AS STRING
EXPORT FUNCTION FormatApache(timestamp AS STRING, request AS Apache) AS STRING
```

### `FORMAT_SYSLOG` (RFC 5424)

Each line has the form:

```text
<PRI>1 TIMESTAMP HOSTNAME APP-NAME - - - MSG
```

- **`PRI`:** facility times `8` plus `level` clamped to `0..7`. The default facility is `user` (`1`), which gives `<8>` through `<15>`.
- **`TIMESTAMP`:** valid RFC 5424 timestamp with an uppercase `T`, an uppercase `Z` or `±HH:MM` offset, a valid calendar date and time, and at most six fractional digits. Invalid inputs render as `-`.
- **`HOSTNAME`:** `hostname` when 1 to 255 bytes of printable US-ASCII without spaces (`33..=126`); otherwise `-`.
- **`APP-NAME`:** `appName` when 1 to 48 bytes of printable US-ASCII without spaces (`33..=126`); otherwise `-`.
- **`PROCID`, `MSGID`, `STRUCTURED-DATA`:** `-` for ordinary records. See [Logging an Error](#logging-an-error) and [Access data](#access-data) for structured records.
- **`MSG`:** `\n`, `\r`, and `\t` are replaced by a single space; any other control character (`0..=31`, `127`, or C1 `128..=159`) is replaced by `?`, ensuring every record is a single line with no trailing line terminator.

### `FORMAT_APACHE` (Apache Combined Log Format)

Each line has the form:

```text
remote - - [dd/Mon/yyyy:HH:MM:SS +0000] "METHOD PATH PROTOCOL" status bytes "referrer" "user-agent"
```

- **`time`:** UTC conversion of `timestamp` formatted as `dd/Mon/yyyy:HH:MM:SS +0000`; invalid timestamps render as `-`.
- **`request`:** non-empty parts among `method`, redacted `path`, and `protocol` joined by a single space; if all are empty, `-`.
- **URL redaction:** `path` and `referrer` strip any `?query` and any `#fragment` (whether or not `?` precedes `#`), preserving only the path prefix before the first `?` or `#`.
- **Unquoted fields (`remote`, `status`, `bytes`):** whitespace and control characters become `?`; absent fields render as `-`.
- **Quoted fields (`request`, `referrer`, `agent`):** `"` is escaped as `\"`, `\` as `\\`, and control characters as `\xhh` per UTF-8 byte; absent fields render as `-`.

### Line size limit

Serialized lines are capped at `65,536` UTF-8 bytes, truncated at a Unicode scalar or escape boundary. Formatters stop emitting when the next scalar or escape would exceed the limit. A record sent by `ToSyslogUDP` is capped at `65,507` bytes instead, the largest payload of an IPv4 UDP datagram, for IPv4 and IPv6 (BDFL decision, 2027-01-01).

## `Logger` API

`Logger` has a private constructor (`NEW Log.Logger()` is a static error). Instances are created through the static destination factories:

```basic
EXPORT CLASS Logger
    PRIVATE FUNCTION CONSTRUCTOR()

    PUBLIC STATIC FUNCTION ToFile(appName AS STRING, hostname AS STRING, format AS INTEGER, path AS STRING) AS Logger OR Error
    PUBLIC STATIC FUNCTION ToPipe(appName AS STRING, hostname AS STRING, format AS INTEGER, stream AS INTEGER) AS Logger
    PUBLIC STATIC FUNCTION ToSyslogUDP(appName AS STRING, hostname AS STRING, endpoint AS Net.Endpoint) AS Logger OR Error
    PUBLIC STATIC FUNCTION ToSyslogTCP(appName AS STRING, hostname AS STRING, endpoint AS Net.Endpoint, timeoutMs AS INTEGER) AS Logger OR Error

    PUBLIC FUNCTION Log(level AS INTEGER, message AS STRING) AS VOID OR Error
    PUBLIC FUNCTION Emerg(message AS STRING) AS VOID OR Error
    PUBLIC FUNCTION Alert(message AS STRING) AS VOID OR Error
    PUBLIC FUNCTION Crit(message AS STRING) AS VOID OR Error
    PUBLIC FUNCTION Error(message AS STRING) AS VOID OR Error
    PUBLIC FUNCTION Warn(message AS STRING) AS VOID OR Error
    PUBLIC FUNCTION Notice(message AS STRING) AS VOID OR Error
    PUBLIC FUNCTION Info(message AS STRING) AS VOID OR Error
    PUBLIC FUNCTION Debug(message AS STRING) AS VOID OR Error
    PUBLIC FUNCTION Access(request AS Apache) AS VOID OR Error

    PUBLIC FUNCTION LogError(level AS INTEGER, failure AS Error) AS VOID OR Error
    PUBLIC FUNCTION SetSyslogOptions(facility AS INTEGER, enterpriseNumber AS INTEGER, includeCause AS BOOLEAN) AS VOID OR Error
    PUBLIC FUNCTION SetLevel(minimum AS INTEGER) AS VOID
    PUBLIC FUNCTION Close() AS VOID OR Error

    PUBLIC FUNCTION AppName() AS STRING
    PUBLIC FUNCTION Format() AS INTEGER
    PUBLIC FUNCTION FilePath() AS STRING
END CLASS
```

### Logging an Error

`LogError(level, failure)` writes `failure.Message` as the syslog message and uses the same filtering, destination and close behavior as `Log`. It is a no-op on Apache loggers. The MSGID joins the domain and decimal code with a dot. The domain portion replaces characters outside printable US-ASCII without spaces with underscores and is shortened to fit the 32-byte MSGID limit while preserving the code.

`SetSyslogOptions(facility, enterpriseNumber, includeCause)` configures the logger (BDFL decision, 2026-12-21). Facility accepts `0..23` and applies to all syslog records from the logger. An enterprise number (PEN) greater than zero enables the private `[error@PEN ...]` element for `LogError`. PEN zero omits private structured data and is the default. Private parameters are `domain`, `code`, `operation` and, only when `includeCause` is true, `cause`. Cause is disabled by default. Invalid facility or a negative PEN returns a BNLog error with code 1 and operation `BNLog.Logger.SetSyslogOptions` and leaves the configuration intact.

The private parameters replace control characters with `?` and escape `"`, `\\` and `]` with a backslash. Each encoded parameter value takes at most 1,024 UTF-8 bytes and ends on a complete scalar or escape. The record retains its valid structured header and uses the remaining record budget for the message. Error metadata comes from the caller and carries no claim about its provenance.

### Access data

`Access` on a syslog logger whose enterprise number (PEN) is greater than zero writes one private `[http@PEN ...]` element (BDFL decision, 2026-12-24). With PEN zero, or when no field below is set, the structured data is `-`. The parameters, in this order:

- `duration_ms`: `durationMs` in decimal, when greater than zero;
- `request_id`: `requestId`, when not empty;
- `header`: one parameter for each nonempty line of `headers`, at most 32; the lines after them are not written. A line has the form `name: value` and lines are separated by a line feed.

The values follow the encoding and the 1,024-byte limit of the parameters of `LogError`. `BNLog` writes what the caller gives: a caller omits a header whose value is a secret.

### Destinations

- **`ToFile`:** opens `path` with `HOST.FileSystem.Open(path, FS.APPEND)` (supports regular files and named pipes/FIFOs). Each emitted record is written via `WriteLine`. `Close` calls `file.Close()`.
- **`ToPipe`:** writes each emitted record via `PRINT` (`PIPE_STDOUT`) or `EPRINT` (`PIPE_STDERR`).
- **`ToSyslogUDP`:** binds an ephemeral local UDP socket (`0.0.0.0:0` for IPv4 or `::` port `0` for IPv6) via `HOST.Net.UDPBind` and sends each emitted `FORMAT_SYSLOG` record as one UTF-8 datagram via `SendTo`, within its [line size limit](#line-size-limit). A system may allow less (macOS: 9,216 bytes by default): `SendTo` then returns its `Error` and the record is not sent. `Close` closes the socket.
- **`ToSyslogTCP`:** connects via `HOST.Net.TCPConnect(endpoint, timeoutMs)` and writes each emitted `FORMAT_SYSLOG` record as UTF-8 bytes followed by `"\n"` (looping on partial writes until complete). A write that fails may leave part of its record in the stream; the next record is then preceded by `"\n"`, so the cut record ends as a line of its own. The receiver may see an empty line there. `Close` closes the stream.

### Behavior and error propagation

- **Error propagation:** File and network loggers propagate real `Error` values from `HOST.FileSystem` and `HOST.Net` (`FS.POLICY_DENIED`, `FS.IO_FAILED`, `FS.CLOSED`, `Net.POLICY_DENIED`, `Net.CONNECTION_REFUSED`, `Net.TIMEOUT`, `Net.CLOSED`, etc.).
- **Level filtering:** `Log` and the level shorthands (`Emerg` .. `Debug`) emit when `clamped_level <= minimum`; `Access` emits when `Level.INFO <= minimum` (since the default minimum is `Level.INFO = 6`, `Access` emits by default).
- **Format mismatch:** calling `Log` or a level shorthand (`Emerg` .. `Debug`) on a `FORMAT_APACHE` logger is a safe no-op (returns `VOID` without writing). Calling `Access` on a `FORMAT_SYSLOG` logger formats a syslog line at `Level.INFO` containing the Apache access summary and its [access data](#access-data) (or on `FORMAT_APACHE` formats the Combined Log Format line).
- **`SetLevel(minimum)`:** clamps `minimum` to `0..7`.
- **`Close()`:** idempotent. On a closed `ToPipe` logger, later writes are safe no-ops; on a closed `ToFile`, `ToSyslogUDP`, or `ToSyslogTCP` logger, later writes propagate the underlying `HOST.FileSystem` or `HOST.Net` `CLOSED` `Error` (and do not write).
