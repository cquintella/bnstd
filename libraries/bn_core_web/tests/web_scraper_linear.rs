// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Scraper.Text` reads a document once, however many `script` elements it has.

#![allow(clippy::expect_used, reason = "integration test")]

use std::time::{Duration, Instant};

use bn_core_web::web_state::Scraper;

/// `script` elements in the smaller document, about 600 KB.
const ELEMENTS: usize = 20_000;
/// The fastest of these runs is the least disturbed by the rest of the machine.
const RUNS: usize = 7;

fn page(elements: usize) -> Scraper {
    let scripts = "<Script a='b'>let a = 1;</SCRIPT>".repeat(elements);
    Scraper::parse(&format!("<div>be{scripts}fore</div>")).expect("a page within the limits")
}

fn fastest(page: &Scraper) -> Duration {
    (0..RUNS)
        .map(|_| {
            let begun = Instant::now();
            assert_eq!(
                page.text("div").expect("the text of the element"),
                "before",
                "the scripts are left out"
            );
            begun.elapsed()
        })
        .min()
        .expect("some run")
}

#[test]
fn twice_the_scripts_take_at_most_three_times_as_long() {
    let once = fastest(&page(ELEMENTS));
    let twice = fastest(&page(2 * ELEMENTS));
    assert!(
        twice <= once * 3,
        "{once:?} for one size, {twice:?} for its double"
    );
}

#[test]
fn a_script_without_end_hides_the_rest() {
    let page = Scraper::parse("<p>a</p><script>1</script><b>c</b><script><i>d</i>").expect("parse");
    assert_eq!(page.text("b").expect("the element"), "c", "before it");
    assert!(page.text("i").is_err(), "inside it");
}
