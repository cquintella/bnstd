// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The rules of `0.7.md`, "Bounded `ASYNC`/`AWAIT`", that hold for a
//! `Dispatch.Ticket`, one test per rule.

mod contract;

use bn_provider_test::{Provider, ScratchDir, assert_refused_before_running};
use contract::{holds, program};

/// "Primary surface", "Result type `T`": a task gives each scalar type.
#[test]
fn await_gives_each_result_type() {
    holds(
        "contract-await-types",
        "FUNCTION Real() AS FLOAT OR Error
    RETURN 1.5
END FUNCTION

FUNCTION Text() AS STRING OR Error
    RETURN \"text é\"
END FUNCTION

FUNCTION Truth() AS BOOLEAN OR Error
    RETURN TRUE
END FUNCTION

FUNCTION Nothing() AS VOID OR Error
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET a AS Dispatch.Ticket = Sent(queue.Async(Number, -2147483648))
    LET b AS Dispatch.Ticket = Sent(queue.Async(Real))
    LET c AS Dispatch.Ticket = Sent(queue.Async(Text))
    LET d AS Dispatch.Ticket = Sent(queue.Async(Truth))
    LET e AS Dispatch.Ticket = Sent(queue.Async(Nothing))
    LET ra AS INTEGER OR Error = AWAIT(a, 20000)
    LET rb AS FLOAT OR Error = AWAIT(b, 20000)
    LET rc AS STRING OR Error = AWAIT(c, 20000)
    LET rd AS BOOLEAN OR Error = AWAIT(d, 20000)
    LET re AS VOID OR Error = AWAIT(e, 20000)
    PRINT ra, rb, rc, rd, Code(re)",
        "-2147483648 1.5 text é TRUE 0\n",
    );
}

/// "Result type `T`": a worker that is a plain `FUNCTION` gives each of them
/// without `OR Error`, in each form of submission.
#[test]
fn a_plain_worker_gives_each_result_type() {
    holds(
        "contract-await-plain",
        "FUNCTION Whole(n AS INTEGER) AS INTEGER
    RETURN n
END FUNCTION

FUNCTION Real() AS FLOAT
    RETURN -1.5
END FUNCTION

FUNCTION Text(n AS INTEGER) AS STRING
    RETURN \"text é \" + (n AS STRING)
END FUNCTION

FUNCTION Truth() AS BOOLEAN
    RETURN TRUE
END FUNCTION

FUNCTION Nothing() AS VOID
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET a AS Dispatch.Ticket = Sent(queue.Async(Whole, -2147483648))
    LET b AS Dispatch.Ticket = Sent(queue.Async(Real))
    LET c AS Dispatch.Ticket = Sent(queue.Async(Text, 7))
    LET d AS Dispatch.Ticket = Sent(queue.Async(Truth))
    LET e AS Dispatch.Ticket = Sent(queue.Async(Nothing))
    LET f AS Dispatch.Ticket = Sent(queue.Async(Whole, 3))
    LET g AS Dispatch.Ticket = Sent(queue.Async(Text, 8))
    LET ra AS INTEGER OR Error = AWAIT(a, 20000)
    LET rb AS FLOAT OR Error = AWAIT(b, 20000)
    LET rc AS STRING OR Error = AWAIT(c, 20000)
    LET rd AS BOOLEAN OR Error = AWAIT(d, 20000)
    LET re AS VOID OR Error = AWAIT(e, 20000)
    LET rf AS INTEGER OR Error = AWAIT(f, 20000)
    LET rg AS STRING OR Error = AWAIT(g, 20000)
    LET again AS STRING OR Error = AWAIT(c, 20000)
    PRINT ra, rb, rc, rd, Code(re), rf, rg, again",
        "-2147483648 -1.5 text é 7 TRUE 0 3 text é 8 text é 7\n",
    );
}

/// "Replay": the stored value is replayed until the ticket is closed.
#[test]
fn a_string_result_is_replayed_by_every_await_in_any_copy() {
    holds(
        "contract-await-replay",
        "FUNCTION Text(count AS INTEGER) AS STRING OR Error
    LET text AS STRING = \"value\"
    FOR n AS INTEGER = 1 TO count
        text = text + \"-\" + (n AS STRING)
    END FOR
    RETURN text
END FUNCTION

FUNCTION Again(ticket AS Dispatch.Ticket) AS STRING OR Error
    LET result AS STRING OR Error = AWAIT(ticket, 20000)
    RETURN result
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET ticket AS Dispatch.Ticket = Sent(queue.Async(Text, 4))
    FOR n AS INTEGER = 1 TO 3
        LET result AS STRING OR Error = AWAIT(ticket, 20000)
        IF result IS STRING THEN
            PRINT n, result
        END IF
    END FOR
    LET other AS Dispatch.Ticket = Sent(queue.Async(Again, ticket))
    LET copied AS STRING OR Error = AWAIT(other, 20000)
    IF copied IS STRING THEN
        PRINT \"task\", copied
    END IF
    ticket.Close()
    LET closed AS STRING OR Error = AWAIT(ticket, 20000)
    IF closed IS Error THEN
        PRINT closed.Code
    END IF",
        "1 value-1-2-3-4\n2 value-1-2-3-4\n3 value-1-2-3-4\ntask value-1-2-3-4\n3\n",
    );
}

/// "Replay" of a scalar, after an `AWAIT` that timed out.
#[test]
fn a_scalar_result_is_replayed_and_a_timeout_does_not_kill_the_task() {
    holds(
        "contract-await-again",
        "",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    LET gate AS Dispatch.Semaphore = Closed()
    LET ticket AS Dispatch.Ticket = Sent(queue.Async(Hold, started, gate))
    started.Acquire(20000)
    LET early AS INTEGER OR Error = AWAIT(ticket, 5)
    PRINT early IS Error, ticket.Status()
    gate.Release()
    LET first AS INTEGER OR Error = AWAIT(ticket, 20000)
    LET second AS INTEGER OR Error = AWAIT(ticket, 20000)
    PRINT first, second",
        "TRUE 1\n11 11\n",
    );
}

/// "When `AWAIT` itself fails, the error has `Domain` `CORE.Task`".
#[test]
fn a_failed_await_has_the_domain_core_task() {
    holds(
        "contract-await-domain",
        "FUNCTION Show(ticket AS Dispatch.Ticket, timeoutMs AS INTEGER) AS VOID
    LET result AS INTEGER OR Error = AWAIT(ticket, timeoutMs)
    IF result IS Error THEN
        PRINT result.Domain, result.Code
    END IF
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    LET gate AS Dispatch.Semaphore = Closed()
    Show(Sent(queue.Async(Fail, 42)), 20000)
    Show(Sent(queue.Async(Halt, TRUE)), 20000)
    LET held AS Dispatch.Ticket = Sent(queue.Async(Hold, started, gate))
    started.Acquire(20000)
    Show(held, 5)
    gate.Release()",
        "CORE.Task 6\nCORE.Task 9\nCORE.Task 2\n",
    );
}

/// "Async submit with arguments": every scalar type reaches the worker whole.
#[test]
fn every_scalar_argument_type_reaches_the_worker() {
    holds(
        "contract-arguments",
        "FUNCTION Small(a AS BOOLEAN, b AS BYTE, c AS INT8, d AS INT16, e AS UINT16, f AS INT32, g AS UINT32) AS STRING OR Error
    RETURN (a AS STRING) + \" \" + (b AS STRING) + \" \" + (c AS STRING) + \" \" + (d AS STRING) + \" \" + (e AS STRING) + \" \" + (f AS STRING) + \" \" + (g AS STRING)
END FUNCTION

FUNCTION Large(a AS INT64, b AS UINT64, c AS FLOAT32, d AS FLOAT64, e AS STRING) AS STRING OR Error
    RETURN (a AS STRING) + \" \" + (b AS STRING) + \" \" + (c AS STRING) + \" \" + (d AS STRING) + \" \" + e
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET small AS Dispatch.Ticket = Sent(queue.Async(Small, TRUE, 255, -128, -32768, 65535, -2147483648, 4294967295))
    LET a AS STRING OR Error = AWAIT(small, 20000)
    IF a IS STRING THEN
        PRINT a
    END IF
    LET large AS Dispatch.Ticket = Sent(queue.Async(Large, 9223372036854775807, 18446744073709551615, 0.5, -2.25, \"é\"))
    LET b AS STRING OR Error = AWAIT(large, 20000)
    IF b IS STRING THEN
        PRINT b
    END IF",
        "TRUE 255 -128 -32768 65535 -2147483648 4294967295\n\
         9223372036854775807 18446744073709551615 0.5 -2.25 é\n",
    );
}

/// "Every other argument is copied": the caller's `STRING` may end before the
/// task starts, and a `CHAR(0)` in it, or in the result, cuts nothing.
#[test]
fn a_string_argument_outlives_the_callers() {
    holds(
        "contract-argument-copy",
        "FUNCTION Nul() AS STRING
    LET nul AS STRING OR Error = CHAR(0)
    IF nul IS STRING THEN
        RETURN nul
    END IF
    RETURN \"no CHAR(0)\"
END FUNCTION

FUNCTION Echo(text AS STRING) AS STRING OR Error
    RETURN \"<\" + text + \">\"
END FUNCTION

FUNCTION Send(queue AS Dispatch.Queue, n AS INTEGER) AS Dispatch.Ticket
    LET text AS STRING = \"value \" + (n AS STRING)
    RETURN Sent(queue.Async(Echo, text + Nul() + \"é\"))
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET started AS Dispatch.Semaphore = Closed()
    LET gate AS Dispatch.Semaphore = Closed()
    queue.Async(Hold, started, gate)
    LET first AS Dispatch.Ticket = Send(queue, 1)
    LET second AS Dispatch.Ticket = Send(queue, 2)
    gate.Release()
    LET a AS STRING OR Error = AWAIT(first, 20000)
    LET b AS STRING OR Error = AWAIT(second, 20000)
    IF a IS STRING AND b IS STRING THEN
        PRINT a = \"<value 1\" + Nul() + \"é>\", b = \"<value 2\" + Nul() + \"é>\", LEN(a)
    END IF",
        "TRUE TRUE 11\n",
    );
}

/// "Async submit with arguments": the temporal types.
#[test]
fn every_temporal_argument_type_reaches_the_worker() {
    let source = program(
        "FUNCTION When(day AS DATE, clock AS TIME, stamp AS TIMESTAMP) AS STRING OR Error
    IF day = Date.Parse(\"2026-10-27\") AND clock = Time.Parse(\"15:30:00.000\") THEN
        RETURN Timestamp.Format(stamp)
    END IF
    RETURN \"day or clock changed\"
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET day AS DATE = Date.Parse(\"2026-10-27\")
    LET clock AS TIME = Time.Parse(\"15:30:00.000\")
    LET stamp AS TIMESTAMP = HOST.Clock.Now()
    LET ticket AS Dispatch.Ticket = Sent(queue.Async(When, day, clock, stamp))
    LET result AS STRING OR Error = AWAIT(ticket, 20000)
    IF result IS STRING THEN
        PRINT result = Timestamp.Format(stamp)
    END IF",
    );
    Provider::new("bn_dispatch").assert_three_way_parity("contract-temporal", &source, "TRUE\n");
}

/// "evaluated once, left to right, before submission".
#[test]
fn arguments_are_evaluated_once_from_left_to_right() {
    holds(
        "contract-argument-order",
        "FUNCTION Say(value AS INTEGER) AS INTEGER
    PRINT \"value\", value
    RETURN value
END FUNCTION

FUNCTION Add(a AS INTEGER, b AS INTEGER) AS INTEGER OR Error
    RETURN a * 10 + b
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET a AS Dispatch.Ticket = Sent(queue.Async(Add, Say(1), Say(2)))
    LET b AS Dispatch.Ticket = Sent(queue.Async(Add, Say(3), Say(4)))
    LET ra AS INTEGER OR Error = AWAIT(a, 20000)
    LET rb AS INTEGER OR Error = AWAIT(b, 20000)
    PRINT ra, rb",
        "value 1\nvalue 2\nvalue 3\nvalue 4\n12 34\n",
    );
}

/// "arity and types must match", "A parameter of any other type … is a static
/// `TYPE_MISMATCH`".
#[test]
fn arguments_the_worker_cannot_take_are_static_errors() {
    let workers = "STRUCT Point
    x AS INTEGER
END STRUCT

CLASS Box
    PUBLIC size AS INTEGER
END CLASS

FUNCTION Pair(a AS INTEGER, b AS INTEGER) AS INTEGER OR Error
    RETURN a + b
END FUNCTION
";
    let submit = |arguments: &str| {
        format!(
            "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    queue.Async({arguments})"
        )
    };
    for arguments in ["Pair, 1", "Pair, 1, 2, 3", "Pair, 1, \"two\""] {
        assert_refused_before_running(
            "contract-arity",
            &program(workers, &submit(arguments)),
            "TYPE_MISMATCH",
        );
    }
    for parameter in ["Point", "Box", "INTEGER[3]", "INTEGER OR NA"] {
        let functions = format!(
            "{workers}
FUNCTION Other(value AS {parameter}) AS INTEGER OR Error
    RETURN 0
END FUNCTION

FUNCTION GiveToTask(given AS {parameter}) AS VOID
{}
END FUNCTION",
            submit("Other, given")
        );
        assert_refused_before_running(
            "contract-parameter",
            &program(&functions, "    PRINT 1"),
            "TYPE_MISMATCH",
        );
    }
}

/// "Returning temporal types, dispatch handles, vectors, or objects from a
/// task … is an `ASYNC_RETURN_TYPE` where the function is submitted".
#[test]
fn a_task_cannot_return_another_type() {
    for result in ["DATE", "Dispatch.Semaphore", "INTEGER[3]", "Box"] {
        let functions = format!(
            "CLASS Box
    PUBLIC size AS INTEGER
END CLASS

FUNCTION Other() AS {result} OR Error
    RETURN NEW Error(\"App\", 1, \"App.Other\", \"message\", \"cause\")
END FUNCTION"
        );
        assert_refused_before_running(
            "contract-result",
            &program(
                &functions,
                "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    queue.Async(Other)",
            ),
            "ASYNC_RETURN_TYPE",
        );
    }
}

/// Contract: The rules of `AWAIT` are
/// Contract: - The result type `T`
///
/// "Result type `T`": the same holds for a worker that is a plain `FUNCTION`,
/// in each form of submission.
#[test]
fn a_plain_worker_cannot_return_another_type_either() {
    let submissions = [
        "queue.Async(Other)",
        "LET t AS Dispatch.Ticket OR Error = queue.Async(Other)",
        "LET t AS Task OR Error = ASYNC(Other)",
    ];
    for result in [
        "DATE OR Error",
        "INT64 OR Error",
        "INTEGER OR NA",
        "Dispatch.Semaphore OR Error",
    ] {
        for submission in submissions {
            assert_refused_before_running(
                "contract-plain-result",
                &program(
                    &format!(
                        "FUNCTION Other() AS {result}
    RETURN Other()
END FUNCTION"
                    ),
                    &format!(
                        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    {submission}"
                    ),
                ),
                "ASYNC_RETURN_TYPE",
            );
        }
    }
}

/// "`AWAIT(handle, timeoutMs)` accepts either a core `Task` or a
/// `Dispatch.Ticket`", and gives `T OR Error` of a type of the scalar set.
#[test]
fn await_takes_no_other_handle_and_gives_no_other_type() {
    for body in [
        "    LET group AS Dispatch.Group = NewGroup()
    LET done AS VOID OR Error = AWAIT(group, 5)",
        "    LET barrier AS Dispatch.Barrier = Parties(1)
    LET done AS BOOLEAN OR Error = AWAIT(barrier, 5)",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET ticket AS Dispatch.Ticket = Sent(queue.Async(Number, 1))
    LET bare AS INTEGER = AWAIT(ticket, 5)",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET ticket AS Dispatch.Ticket = Sent(queue.Async(Number, 1))
    LET day AS DATE OR Error = AWAIT(ticket, 5)",
    ] {
        assert_refused_before_running("contract-await-handle", &program("", body), "TYPE_MISMATCH");
    }
}

const SAY: &str = "FUNCTION Say(text AS STRING) AS INTEGER OR Error
    PRINT text, 1
    PRINT text, 2
    RETURN 0
END FUNCTION";

/// "A task's output is held until an `AWAIT` forwards it": no other member,
/// `Wait` included, does.
#[test]
fn output_is_held_until_await() {
    holds(
        "contract-output",
        SAY,
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET ticket AS Dispatch.Ticket = Sent(queue.Async(Say, \"task\"))
    PRINT \"waited\", Code(ticket.Wait(20000)), Code(queue.Join(20000)), ticket.Status()
    LET result AS INTEGER OR Error = AWAIT(ticket, 20000)
    PRINT \"result\", result",
        "waited 0 0 2\ntask 1\ntask 2\nresult 0\n",
    );
}

/// The same for a core `Task`, whatever library calls the program makes.
#[test]
fn output_of_a_core_task_is_held_until_await() {
    holds(
        "contract-output-core",
        "FUNCTION Say(done AS Dispatch.Semaphore) AS INTEGER OR Error
    PRINT \"task\"
    done.Release()
    RETURN 0
END FUNCTION",
        "    LET done AS Dispatch.Semaphore = Closed()
    LET task AS Task OR Error = ASYNC(Say, done)
    PRINT \"done\", Code(done.Acquire(20000)), Code(done.Release())
    IF task IS Task THEN
        LET result AS INTEGER OR Error = AWAIT(task, 20000)
        PRINT \"result\", result
    END IF",
        "done 0 0\ntask\nresult 0\n",
    );
}

/// "output of finished tasks that no `AWAIT` forwarded is forwarded when the
/// program ends."
#[test]
fn output_nobody_awaited_comes_at_the_end_of_the_program() {
    holds(
        "contract-output-end",
        SAY,
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    queue.Async(Say, \"left\")
    queue.Join(20000)
    PRINT \"joined\"",
        "joined\nleft 1\nleft 2\n",
    );
}

/// "A running task holds at most its last 256 KiB … one line on standard
/// error, written before the kept output, says how many bytes were dropped."
#[test]
fn held_output_keeps_the_last_256_kib() {
    const LINE_BYTES: usize = 1025;
    const LINES: usize = 300;
    const KEPT_BYTES: usize = 256 * 1024;
    let label = "contract-output-limit";
    let dir = ScratchDir::new(label);
    let source = dir.join("main.bn");
    let text = program(
        "FUNCTION Say(line AS STRING) AS INTEGER OR Error
    FOR n AS INTEGER = 1 TO 300
        PRINT line
    END FOR
    RETURN 0
END FUNCTION",
        "    LET line AS STRING = \"x\"
    FOR n AS INTEGER = 1 TO 10
        line = line + line
    END FOR
    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET ticket AS Dispatch.Ticket = Sent(queue.Async(Say, line))
    LET result AS INTEGER OR Error = AWAIT(ticket, 30000)
    IF result IS Error THEN
        PRINT result.Code
    END IF",
    );
    std::fs::write(&source, text).expect("write main.bn");
    let kept_lines = KEPT_BYTES / LINE_BYTES;
    let (interpreted, fixed, dynamic) =
        Provider::new("bn_dispatch").run_three_modes_in(&dir, label, &source);
    for (mode, output) in [
        ("bni", interpreted),
        ("static bnc", fixed),
        ("dynamic bnc", dynamic),
    ] {
        assert!(output.status.success(), "{mode}: {:?}", output.status);
        assert_eq!(output.stdout.len(), kept_lines * LINE_BYTES, "{mode}");
        let dropped = (LINES - kept_lines) * LINE_BYTES;
        let warning = String::from_utf8_lossy(&output.stderr).into_owned();
        assert_eq!(warning.lines().count(), 1, "{mode}: {warning}");
        assert!(warning.contains(&dropped.to_string()), "{mode}: {warning}");
    }
}

/// "no `DESTRUCTOR` runs, as at the normal end of a program", "The next task
/// starts on a fresh copy."
#[test]
fn the_end_of_a_task_runs_no_destructor_of_what_its_copy_still_holds() {
    holds(
        "contract-task-end",
        "CLASS Loud
    PUBLIC size AS INTEGER
    PUBLIC FUNCTION CONSTRUCTOR()
        SELF.size = 1
    END FUNCTION
    FUNCTION DESTRUCTOR()
        PRINT \"destroyed\"
    END FUNCTION
END CLASS

CLASS Keep
    PUBLIC STATIC held AS Loud OR NULL = NULL
END CLASS

FUNCTION Fill() AS BOOLEAN OR Error
    LET fresh AS BOOLEAN = Keep.held IS NULL
    Keep.held = NEW Loud()
    RETURN fresh
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    FOR n AS INTEGER = 1 TO 2
        LET ticket AS Dispatch.Ticket = Sent(queue.Async(Fill))
        LET fresh AS BOOLEAN OR Error = AWAIT(ticket, 20000)
        PRINT fresh
    END FOR",
        "TRUE\nTRUE\n",
    );
}

/// Contract: `INVALID_ARGUMENT`
///
/// "Primary surface", "Result type `T`": an `AWAIT` into another type fails,
/// and the result stays for an `AWAIT` into the right one.
#[test]
fn an_await_into_another_type_fails_and_keeps_the_result() {
    holds(
        "contract-await-mismatch",
        "FUNCTION Text() AS STRING OR Error
    RETURN \"kept\"
END FUNCTION

FUNCTION Nothing() AS VOID OR Error
END FUNCTION

FUNCTION Tell(error AS Error) AS VOID
    PRINT error.Domain, error.Code, error.Operation, error.Message
    PRINT error.Cause
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET text AS Dispatch.Ticket = Sent(queue.Async(Text))
    LET number AS Dispatch.Ticket = Sent(queue.Async(Number, 5))
    LET nothing AS Dispatch.Ticket = Sent(queue.Async(Nothing))
    LET a AS INTEGER OR Error = AWAIT(text, 20000)
    IF a IS Error THEN
        Tell(a)
    END IF
    LET b AS STRING OR Error = AWAIT(number, 20000)
    LET c AS FLOAT OR Error = AWAIT(number, 20000)
    LET d AS BOOLEAN OR Error = AWAIT(nothing, 20000)
    LET e AS VOID OR Error = AWAIT(number, 20000)
    PRINT b IS Error, c IS Error, d IS Error, Code(e)
    LET right AS STRING OR Error = AWAIT(text, 20000)
    LET five AS INTEGER OR Error = AWAIT(number, 20000)
    PRINT right, five, text.Status()",
        "CORE.Task 1 AWAIT the task result does not match the expected AWAIT type\nthe task returned a value of another type, and it stays for an AWAIT of that type\nTRUE TRUE TRUE 1\nkept 5 2\n",
    );
}

/// Contract: `ticket.Wait(timeoutMs)`, `AWAIT(ticket, timeoutMs)`
#[test]
fn an_await_followed_by_as_names_the_result_of_its_ticket() {
    holds(
        "contract-await-as",
        "FUNCTION Twice(n AS INTEGER) AS INTEGER OR Error
    RETURN n * 2
END FUNCTION",
        "    LET queue AS Dispatch.Queue = Made(Dispatch.Queue.Serial())
    LET ticket AS Dispatch.Ticket OR Error = queue.Async(Twice, 21)
    IF ticket IS Error THEN
        STOP 1
    END IF
    PRINT AWAIT(ticket, 20000) AS INTEGER, AWAIT(ticket, 20000) AS STRING IS Error",
        "42 TRUE\n",
    );
}
