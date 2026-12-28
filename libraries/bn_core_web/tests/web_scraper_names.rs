// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! `Scraper.Text` reads the element its selector names, not one whose name
//! only begins with it.

#![allow(clippy::expect_used, reason = "integration test")]

use bn_core_web::web_state::Scraper;

fn text(html: &str, selector: &str) -> Option<String> {
    Scraper::parse(html).expect("parse").text(selector).ok()
}

#[test]
fn a_selector_names_the_whole_element() {
    for (html, selector, expected) in [
        ("<pre>code</pre><p>text</p>", "p", Some("text")),
        ("<body>all <b>bold</b></body>", "b", Some("bold")),
        ("<p class='a'>one</p>", "p", Some("one")),
        ("<P\n id=x>one</P >", "p", Some("one")),
        ("<p>a<pre>b</pre></p>", "p", Some("ab")),
        ("<my-item>a</my-item>", "my", None),
        ("<pre>code</pre>", "p", None),
    ] {
        assert_eq!(
            text(html, selector).as_deref(),
            expected,
            "{selector} of {html}"
        );
    }
}

#[test]
fn only_a_script_element_is_left_out() {
    for (html, expected) in [
        ("<p>a<scripted>b</scripted>c</p>", "abc"),
        ("<p>a<script>b</script >c</p>", "ac"),
        ("<p>a<script>'</scripted>'</script>c</p>", "ac"),
        ("<p>a<SCRIPT src=x>b</SCRIPT\n>c</p>", "ac"),
    ] {
        assert_eq!(text(html, "p").as_deref(), Some(expected), "{html}");
    }
}
