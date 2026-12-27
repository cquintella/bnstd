// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! Every native member of every binding called with one hostile argument at a
//! time, the others being good: the call fails with a status and writes no
//! result. No case may crash, panic or hang.
//!
//! The good values are searched for, member by member. Some members refuse them
//! all, for a reason of their own (no server listens, no such column): their
//! hostile calls must fail as well, but the refusal may come from that reason.
//! A number is not wrong by itself: an extreme may succeed.

#![allow(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{c_char, c_void};
use std::io::{BufRead as _, BufReader, Write as _};
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{OnceLock, mpsc};
use std::time::Duration;

use bn_provider_abi::abi_types::{
    BN_OK, BnCallbackError, BnCallbackValue, HOST_STRING_MAX_BYTES, bn_ctx,
};
use bn_provider_test::ScratchDir;
use bn_provider_test::hostile::{Argument, Kind, Member};

/// What an out-slot holds before a call; no member answers it.
const UNTOUCHED: u64 = 0xA5A5_5A5A_A5A5_5A5A;
const UNKNOWN_HANDLE: u64 = u64::MAX;
/// The elements a vector argument points to.
const ELEMENTS: usize = 64;
/// How long one call may take.
const PATIENCE: Duration = Duration::from_secs(60);

fn ctx() -> *const bn_ctx {
    bn_rt::bn_abi_program_context().cast()
}

fn release_handle(handle: u64) -> i32 {
    // SAFETY: the program context and its host table live as long as the process.
    let (host, host_context) = unsafe { ((*ctx()).host, (*ctx()).host_context) };
    // SAFETY: as above.
    let arc_release = unsafe { (*host).arc_release };
    arc_release(host_context, handle)
}

extern "C" fn callback(
    _: *mut c_void,
    _: *const BnCallbackValue,
    _: u32,
    _: *mut BnCallbackValue,
    _: *mut BnCallbackError,
) -> u32 {
    0
}

/// Host texts, given back at the end of a call.
#[derive(Default)]
struct Texts(Vec<*mut c_char>);

impl Texts {
    fn add(&mut self, bytes: &[u8]) -> Argument {
        let text = bn_rt::string::c_string_from_bytes(bytes);
        self.0.push(text);
        Argument::Text(text)
    }
}

impl Drop for Texts {
    fn drop(&mut self) {
        for text in &self.0 {
            bn_rt::string::bn_rt_str_release(*text);
        }
    }
}

/// The element code of a declared element type (`bn_types::numeric_abi`).
fn element_code(element: &str) -> i64 {
    match element {
        "INT8" => 1,
        "INT16" => 2,
        "INTEGER" | "INT32" => 3,
        "INT64" => 4,
        "UINT16" => 5,
        "UINT32" => 6,
        "UINT64" => 7,
        "FLOAT32" => 8,
        "FLOAT" | "FLOAT64" => 9,
        _ => 0,
    }
}

/// The panics since the last call, contained or not.
static PANICS: AtomicUsize = AtomicUsize::new(0);

/// Whether a slot holds no result: as it was, or emptied in the width of its
/// type (one, four or eight bytes).
fn is_empty(slot: u64) -> bool {
    let emptied = |bits: u32| slot == (UNTOUCHED >> bits) << bits;
    slot == UNTOUCHED || slot == 0 || emptied(8) || emptied(32)
}

/// `NEW` yields no `Error`: these constructors keep what is wrong with a text,
/// and the first member that uses the object reports it (`bnweb.md`).
fn reports_later(member: &Member, hostile: Hostile) -> bool {
    let is_text = matches!(
        hostile,
        Hostile::NullText(_) | Hostile::InvalidUtf8(_) | Hostile::LongText(_)
    );
    is_text
        && member.library == "BNWeb"
        && [
            "Proxy.CONSTRUCTOR",
            "Scraper.CONSTRUCTOR",
            "TLSConfig.CONSTRUCTOR",
        ]
        .contains(&member.name)
}

/// How much the values `member` makes are worth: those of a constructor are
/// often still empty.
fn rank(member: &Member) -> u8 {
    if PREFERRED_MAKERS.contains(&(member.library, member.name)) {
        2
    } else {
        u8::from(!member.name.ends_with(".CONSTRUCTOR"))
    }
}

/// What makes the call hostile, and the argument it changes.
#[derive(Clone, Copy, Debug)]
enum Hostile {
    NullContext,
    NullOut(usize),
    MisalignedOut(usize),
    NullText(usize),
    InvalidUtf8(usize),
    LongText(usize),
    Handle(usize, Wrong),
    NullElements(usize),
    Number(usize, i64),
    Real(usize, f64),
}

#[derive(Clone, Copy, Debug)]
enum Wrong {
    Empty,
    Unknown,
    Closed,
    OtherClass,
}

impl Hostile {
    /// A number is hostile only to a member that has a bound for it.
    fn must_fail(self) -> bool {
        !matches!(self, Self::Number(..) | Self::Real(..))
    }
}

fn hostile_cases(member: &Member) -> Vec<Hostile> {
    let mut cases = vec![Hostile::NullContext];
    for (at, kind) in member.kinds.iter().enumerate() {
        match kind {
            Kind::Handle(_) => cases.extend(
                [
                    Wrong::Empty,
                    Wrong::Unknown,
                    Wrong::Closed,
                    Wrong::OtherClass,
                ]
                .map(|wrong| Hostile::Handle(at, wrong)),
            ),
            Kind::Text | Kind::Address => {
                cases.extend([
                    Hostile::NullText(at),
                    Hostile::InvalidUtf8(at),
                    Hostile::LongText(at),
                ]);
            }
            Kind::OptionalText => {
                cases.extend([Hostile::InvalidUtf8(at), Hostile::LongText(at)]);
            }
            Kind::Int32 | Kind::ElementCode => cases.extend(
                [i64::from(i32::MIN), -1, 0, i64::from(i32::MAX)]
                    .map(|value| Hostile::Number(at, value)),
            ),
            Kind::Int64 => {
                cases.extend([i64::MIN, -1, 0, i64::MAX].map(|value| Hostile::Number(at, value)));
            }
            Kind::Length => {
                cases.extend([i64::from(i32::MIN), -1, 0].map(|value| Hostile::Number(at, value)))
            }
            Kind::Float => cases.extend(
                [
                    f64::NAN,
                    f64::INFINITY,
                    f64::NEG_INFINITY,
                    f64::MAX,
                    f64::MIN,
                    0.0,
                ]
                .map(|value| Hostile::Real(at, value)),
            ),
            Kind::Elements(_) => cases.push(Hostile::NullElements(at)),
            Kind::OutHandle(_) | Kind::OutText | Kind::OutValue => {
                cases.extend([Hostile::NullOut(at), Hostile::MisalignedOut(at)]);
            }
            // One byte is always aligned.
            Kind::OutFlag => cases.push(Hostile::NullOut(at)),
            Kind::Callback | Kind::CallbackDrop | Kind::Pointer | Kind::Count => {}
        }
    }
    cases
}

/// The URL of a server that answers every request with one byte. A closed port
/// would do for a refusal, but Windows tries one for two seconds.
fn answering_url() -> &'static str {
    static URL: OnceLock<String> = OnceLock::new();
    URL.get_or_init(|| {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind a port");
        let address = listener.local_addr().expect("the address of the server");
        std::thread::spawn(move || {
            for connection in listener.incoming().flatten() {
                let mut head = BufReader::new(&connection).lines();
                // A client that leaves early is no concern of the server.
                while matches!(head.next(), Some(Ok(line)) if !line.is_empty()) {}
                let _ = (&connection).write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nConnection: close\r\n\r\na",
                );
            }
        });
        format!("http://{address}/")
    })
}

/// Stands for [`answering_url`] in [`GOOD_TEXTS`].
const ANSWERING_URL: &str = "<answering url>";

/// The good texts of a call, in the order of its parameters; the last one
/// serves the rest.
const GOOD_TEXTS: &[&[&str]] = &[
    &["a\n1", ","],
    &["a"],
    &["1"],
    &["61"],
    &["YQ=="],
    &["SELECT 1 AS a"],
    &["CREATE TABLE IF NOT EXISTS a (a)"],
    &["<p>a</p>", "p"],
    &["/a"],
    &["GET", "/a"],
    &["127.0.0.1"],
    &[ANSWERING_URL],
    &["a", "a, b"],
];
/// The good whole numbers of a call: counts, places, sizes of keys and salts, in
/// the order of its parameters; the last one serves the rest.
const GOOD_INTEGERS: &[&[i64]] = &[&[32], &[1], &[0], &[2], &[16], &[200], &[2, 1]];

/// The classes no member makes a live value of from these arguments: a `Handle`
/// is a pointer some C function returned.
const WITHOUT_A_VALUE: &[&str] = &["BNFfi.Handle"];

/// The makers whose values serve more members than those of the first maker
/// found: 32 random bytes are a key, a seed and a salt.
const PREFERRED_MAKERS: &[(&str, &str)] = &[("BNCrypto", "RandomBytes")];

/// The values a call that is not hostile gives a member.
#[derive(Clone, Copy)]
struct Good {
    texts: &'static [&'static str],
    integers: &'static [i64],
}

const FIRST_GOOD: Good = Good {
    texts: GOOD_TEXTS[0],
    integers: GOOD_INTEGERS[0],
};

/// Every member, and the one that makes a live value of each class.
struct Surface {
    members: Vec<Member>,
    /// The values each member succeeds with; one that never does is not here.
    good: BTreeMap<(&'static str, &'static str), Good>,
    progress: mpsc::Sender<Progress>,
    makers: BTreeMap<(&'static str, &'static str), usize>,
}

/// The class of the one handle `member` answers.
fn made_class(member: &Member) -> Option<&'static str> {
    member.kinds.iter().find_map(|kind| match kind {
        Kind::OutHandle(class) => Some(*class),
        _ => None,
    })
}

impl Surface {
    /// Finds a maker of each class by calling the members that answer one with
    /// good arguments, until a round finds no more.
    fn new(progress: mpsc::Sender<Progress>) -> Self {
        let mut surface = Self {
            members: bn_provider_test::every_native_member!(),
            makers: BTreeMap::new(),
            good: BTreeMap::new(),
            progress,
        };
        loop {
            let mut is_complete = true;
            for at in 0..surface.members.len() {
                let member = &surface.members[at];
                let Some(class) = made_class(member) else {
                    continue;
                };
                let made = (member.library, class);
                let is_better = surface
                    .makers
                    .get(&made)
                    .is_none_or(|known| rank(member) > rank(&surface.members[*known]));
                if !is_better || surface.needs(member, made) {
                    continue;
                }
                if let Some(good) = surface.search(member) {
                    let name = (member.library, member.name);
                    surface.good.insert(name, good);
                    surface.makers.insert(made, at);
                    is_complete = false;
                }
            }
            if is_complete {
                break;
            }
        }
        for at in 0..surface.members.len() {
            let member = &surface.members[at];
            let name = (member.library, member.name);
            if !surface.good.contains_key(&name)
                && let Some(good) = surface.search(member)
            {
                surface.good.insert(name, good);
            }
        }
        surface
    }

    /// The first values `member` succeeds with.
    fn search(&self, member: &Member) -> Option<Good> {
        let has = |wanted: fn(&Kind) -> bool| member.kinds.iter().any(wanted);
        let texts = if has(|kind| matches!(kind, Kind::Text | Kind::OptionalText)) {
            GOOD_TEXTS
        } else {
            &GOOD_TEXTS[..1]
        };
        let integers = if has(|kind| matches!(kind, Kind::Int32 | Kind::Int64)) {
            GOOD_INTEGERS
        } else {
            &GOOD_INTEGERS[..1]
        };
        texts
            .iter()
            .flat_map(|texts| integers.iter().map(|integers| Good { texts, integers }))
            .find(|good| {
                let (status, slots) = self.call_with(member, *good, None);
                let succeeded = matches!(status, Some(BN_OK) | None);
                if succeeded {
                    Self::release_results(member, &slots);
                }
                succeeded
            })
    }

    /// The maker of `class`, of `library` or of the one that owns it.
    fn maker(
        &self,
        library: &str,
        class: &str,
    ) -> Option<(&(&'static str, &'static str), &Member)> {
        // `Value` is what every BNFfi value is.
        let class = if class == "Value" { "Int32" } else { class };
        self.makers
            .iter()
            .filter(|((_, made), _)| *made == class)
            .max_by_key(|((owner, _), _)| *owner == library)
            .map(|(made, at)| (made, &self.members[*at]))
    }

    /// Whether a good call of `member` takes a value of `made`, itself or
    /// through the makers of its arguments.
    fn needs(&self, member: &Member, made: (&str, &str)) -> bool {
        member.kinds.iter().any(|kind| match kind {
            Kind::Handle(class) => self
                .maker(member.library, class)
                .is_some_and(|(owner, maker)| *owner == made || self.needs(maker, made)),
            _ => false,
        })
    }

    /// The classes a member takes and none makes a live value of: their
    /// members would see only handles that name nothing.
    fn classes_without_a_value(&self) -> BTreeSet<String> {
        self.members
            .iter()
            .flat_map(|member| member.kinds.iter().map(move |kind| (member, kind)))
            .filter_map(|(member, kind)| match kind {
                Kind::Handle(class) => Some((member.library, *class)),
                _ => None,
            })
            .filter(|(library, class)| match self.live(library, class) {
                Some(handle) => release_handle(handle) != BN_OK,
                None => true,
            })
            .map(|(library, class)| format!("{library}.{class}"))
            .collect()
    }

    /// A live handle of `class`.
    fn live(&self, library: &str, class: &str) -> Option<u64> {
        let (_, maker) = self.maker(library, class)?;
        let (status, slots) = self.call(maker, None);
        (status == Some(BN_OK)).then(|| slots[0])
    }

    fn handle(&self, member: &Member, class: &str, wrong: Option<Wrong>) -> u64 {
        match wrong {
            None => self.live(member.library, class).unwrap_or_default(),
            Some(Wrong::Empty) => 0,
            Some(Wrong::Unknown) => UNKNOWN_HANDLE,
            Some(Wrong::Closed) => {
                let handle = self.live(member.library, class).unwrap_or_default();
                release_handle(handle);
                handle
            }
            Some(Wrong::OtherClass) => {
                let (library, other) = if member.library == "BNWeb" {
                    ("BNCompress", "Bytes")
                } else {
                    ("BNWeb", "Headers")
                };
                self.live(library, other).expect("a live value")
            }
        }
    }

    /// Calls `member` with good arguments but the hostile one; answers the
    /// status and what the out-slots hold after it.
    fn call(&self, member: &Member, hostile: Option<Hostile>) -> (Option<i32>, Vec<u64>) {
        let good = self.good.get(&(member.library, member.name));
        self.call_with(member, *good.unwrap_or(&FIRST_GOOD), hostile)
    }

    fn call_with(
        &self,
        member: &Member,
        good: Good,
        hostile: Option<Hostile>,
    ) -> (Option<i32>, Vec<u64>) {
        let call = format!("{}.{} {hostile:?}", member.library, member.name);
        self.progress
            .send(Progress::Calling(call))
            .expect("a listener");
        let last_text = good.texts[good.texts.len() - 1];
        let mut good_texts = good.texts.iter().chain(std::iter::repeat(&last_text));
        let last_integer = good.integers[good.integers.len() - 1];
        let mut good_integers = good.integers.iter().chain(std::iter::repeat(&last_integer));
        let mut texts = Texts::default();
        // A region: the id of the object that keeps it, then its elements.
        let mut region = [0_u64; 1 + ELEMENTS];
        let mut slots = vec![UNTOUCHED; member.kinds.len()];
        let mut handles = Vec::new();
        let mut arguments = Vec::new();
        let mut code = 0;
        let mut slot = 0;
        for (at, kind) in member.kinds.iter().enumerate() {
            let changed = hostile.filter(|hostile| match hostile {
                Hostile::NullContext => false,
                Hostile::NullOut(place)
                | Hostile::MisalignedOut(place)
                | Hostile::NullText(place)
                | Hostile::InvalidUtf8(place)
                | Hostile::LongText(place)
                | Hostile::Handle(place, _)
                | Hostile::NullElements(place)
                | Hostile::Number(place, _)
                | Hostile::Real(place, _) => *place == at,
            });
            let number = |good: i64| match changed {
                Some(Hostile::Number(_, value)) => Argument::Integer(value),
                _ => Argument::Integer(good),
            };
            arguments.push(match kind {
                Kind::Handle(class) => {
                    let wrong = match changed {
                        Some(Hostile::Handle(_, wrong)) => Some(wrong),
                        _ => None,
                    };
                    let handle = self.handle(member, class, wrong);
                    handles.push(handle);
                    Argument::Handle(handle)
                }
                Kind::Text | Kind::OptionalText | Kind::Address => match changed {
                    Some(Hostile::NullText(_)) => Argument::Text(std::ptr::null()),
                    Some(Hostile::InvalidUtf8(_)) => texts.add(b"a\xff\xfe"),
                    Some(Hostile::LongText(_)) => texts.add(&vec![b'a'; HOST_STRING_MAX_BYTES + 1]),
                    _ if *kind == Kind::Address => texts.add(b"127.0.0.1"),
                    _ => texts.add(match *good_texts.next().unwrap_or(&last_text) {
                        ANSWERING_URL => answering_url().as_bytes(),
                        text => text.as_bytes(),
                    }),
                },
                Kind::Int32 | Kind::Int64 => number(*good_integers.next().unwrap_or(&last_integer)),
                Kind::Length => number(1),
                Kind::ElementCode => number(code),
                Kind::Float => Argument::Float(match changed {
                    Some(Hostile::Real(_, value)) => value,
                    _ => 0.5,
                }),
                Kind::Elements(element) => {
                    code = element_code(element);
                    let owner = self.live("BNWeb", "Headers").unwrap_or_default();
                    handles.push(owner);
                    region[0] = owner;
                    Argument::Pointer(match changed {
                        Some(Hostile::NullElements(_)) => std::ptr::null_mut(),
                        _ => region[1..].as_mut_ptr().cast(),
                    })
                }
                Kind::Callback => Argument::Callback(callback),
                Kind::CallbackDrop => Argument::CallbackDrop(None),
                Kind::Pointer => Argument::Pointer(std::ptr::null_mut()),
                Kind::Count => Argument::Integer(0),
                Kind::OutHandle(_) | Kind::OutText | Kind::OutValue | Kind::OutFlag => {
                    let place: *mut u8 = slots[slot..].as_mut_ptr().cast();
                    slot += 1;
                    Argument::Pointer(match changed {
                        Some(Hostile::NullOut(_)) => std::ptr::null_mut(),
                        Some(Hostile::MisalignedOut(_)) => place.wrapping_add(1).cast(),
                        _ => place.cast(),
                    })
                }
            });
        }
        let context = match hostile {
            Some(Hostile::NullContext) => std::ptr::null(),
            _ => ctx(),
        };
        // SAFETY: the texts, elements and slots outlive the call, and a length
        // counts one element at most.
        let status = unsafe { member.call(context, &arguments) };
        for handle in handles {
            release_handle(handle);
        }
        slots.truncate(slot);
        (status, slots)
    }

    /// Gives back what a call that succeeded answered.
    fn release_results(member: &Member, slots: &[u64]) {
        let outs = member.kinds.iter().filter(|kind| {
            matches!(
                kind,
                Kind::OutHandle(_) | Kind::OutText | Kind::OutValue | Kind::OutFlag
            )
        });
        for (kind, slot) in outs.zip(slots) {
            match kind {
                Kind::OutHandle(_) => {
                    release_handle(*slot);
                }
                Kind::OutText => {
                    let text = usize::try_from(*slot).expect("an address");
                    bn_rt::string::bn_rt_str_release(std::ptr::with_exposed_provenance(text));
                }
                _ => {}
            }
        }
    }

    /// What is wrong with the answer of `member` to `hostile`, if anything.
    fn judge(&self, member: &Member, hostile: Hostile) -> Option<String> {
        let (status, slots) = self.call(member, Some(hostile));
        let name = format!("{}.{}", member.library, member.name);
        let written = slots.iter().any(|slot| !is_empty(*slot));
        if PANICS.swap(0, Ordering::Relaxed) > 0 {
            return Some(format!("{name} {hostile:?}: panicked"));
        }
        if status == Some(BN_OK)
            && !matches!(hostile, Hostile::NullOut(_) | Hostile::MisalignedOut(_))
        {
            Self::release_results(member, &slots);
        }
        match status {
            Some(BN_OK) if hostile.must_fail() && reports_later(member, hostile) => None,
            Some(BN_OK) if hostile.must_fail() => Some(format!("{name} {hostile:?}: accepted")),
            Some(status) if status != BN_OK && written => Some(format!(
                "{name} {hostile:?}: wrote a result with status {status}"
            )),
            _ => None,
        }
    }
}

/// What the calling thread says while it works.
enum Progress {
    Calling(String),
    Wrong(String),
}

/// Makes every hostile call; answers how many there were.
fn call_them_all(progress: &mpsc::Sender<Progress>) -> usize {
    let surface = Surface::new(progress.clone());
    let wrong = |found: String| progress.send(Progress::Wrong(found)).expect("a listener");
    let without = surface.classes_without_a_value();
    if without != WITHOUT_A_VALUE.iter().map(ToString::to_string).collect() {
        wrong(format!("classes without a live value: {without:?}"));
    }
    let mut calls = 0;
    for member in &surface.members {
        for hostile in hostile_cases(member) {
            calls += 1;
            if let Some(found) = surface.judge(member, hostile) {
                wrong(found);
            }
        }
    }
    calls
}

#[test]
fn every_member_refuses_each_hostile_argument() {
    // The files the members make stay here.
    let scratch = ScratchDir::new("hostile-entries");
    let home = std::env::current_dir().expect("a current folder");
    std::env::set_current_dir(scratch.path()).expect("enter the scratch folder");
    std::fs::write("a", "a\n1\n").expect("write the file the members read");
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        PANICS.fetch_add(1, Ordering::Relaxed);
        report(panic);
    }));
    let (sender, receiver) = mpsc::channel();
    let caller = std::thread::spawn(move || call_them_all(&sender));
    let mut running = String::new();
    let mut wrong = Vec::new();
    loop {
        match receiver.recv_timeout(PATIENCE) {
            Ok(Progress::Calling(call)) => running = call,
            Ok(Progress::Wrong(found)) => wrong.push(found),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                panic!("{running}: no answer in {PATIENCE:?}")
            }
        }
    }
    let calls = caller
        .join()
        .unwrap_or_else(|_| panic!("{running}: the calling thread ended"));
    // Windows does not delete the current folder.
    std::env::set_current_dir(home).expect("leave the scratch folder");
    assert!(calls > 0, "no member was called");
    assert!(
        wrong.is_empty(),
        "{} of {calls} calls:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}
