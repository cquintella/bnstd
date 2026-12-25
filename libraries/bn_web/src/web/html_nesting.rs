// Author: Carlos Quintella
// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at http://mozilla.org/MPL/2.0/.

//! The nesting of an HTML document (`bnweb.md`, "Input limits"), counted in
//! one pass that keeps only the names of the open elements.

use bn_provider_abi::budget::{Budget, Exceeded};

/// Refuses `html` at the first element nested past the depth of `budget`.
pub(crate) fn check(html: &str, budget: &mut Budget) -> Result<(), Exceeded> {
    let unnested: Vec<&str> = crate::catalog::words("html.unnested").collect();
    let raw_text: Vec<&str> = crate::catalog::words("html.raw_text").collect();
    let listed = |names: &[&str], name: &str| names.iter().any(|n| n.eq_ignore_ascii_case(name));
    let mut open: Vec<&str> = Vec::new();
    let mut rest = html;
    while let Some((_, markup)) = rest.split_once('<') {
        rest = markup;
        if let Some(comment) = markup.strip_prefix("!--") {
            rest = comment.split_once("-->").map_or("", |(_, after)| after);
            continue;
        }
        let end_tag = markup.strip_prefix('/');
        let tag = end_tag.unwrap_or(markup);
        if !tag.starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        let name_ends = |c: char| c.is_ascii_whitespace() || c == '/' || c == '>';
        let (name, attributes) = tag.split_at(tag.find(name_ends).unwrap_or(tag.len()));
        let (closed, after) = tag_end(attributes);
        rest = after;
        if end_tag.is_some() {
            // An end tag also ends what is still open inside its element.
            if let Some(at) = open.iter().rposition(|n| n.eq_ignore_ascii_case(name)) {
                budget.leave(open.len() - at);
                open.truncate(at);
            }
        } else if listed(&raw_text, name) {
            rest = after_raw_text(after, name);
        } else if !closed && !listed(&unnested, name) {
            budget.enter()?;
            open.push(name);
        }
    }
    Ok(())
}

/// Whether the tag closes itself (`/>`), and what follows it. A `>` inside a
/// quoted attribute value does not end the tag.
fn tag_end(attributes: &str) -> (bool, &str) {
    let mut quote = None;
    let mut previous = ' ';
    for (at, c) in attributes.char_indices() {
        match quote {
            Some(mark) if c == mark => quote = None,
            Some(_) => continue,
            None if c == '>' => return (previous == '/', &attributes[at + 1..]),
            None if matches!(c, '"' | '\'') && previous == '=' => quote = Some(c),
            None => {}
        }
        if !c.is_ascii_whitespace() {
            previous = c;
        }
    }
    (false, "")
}

/// What follows the text of the raw text element `name`, from its end tag on.
fn after_raw_text<'a>(text: &'a str, name: &str) -> &'a str {
    let is_end = |at: usize| {
        let tag = text.get(at + 2..at + 2 + name.len());
        tag.is_some_and(|tag| tag.eq_ignore_ascii_case(name))
    };
    text.match_indices("</")
        .find(|(at, _)| is_end(*at))
        .map_or("", |(at, _)| &text[at..])
}
