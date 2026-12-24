//! The name and value lists a client sends: headers, query, form fields and
//! multipart parts.

use bn_provider_abi::budget::Exceeded;

use crate::web_error::WebFailure;

/// Refuses an entry past the items one input may hold.
fn room_for_one_more(count: usize) -> Result<(), WebFailure> {
    let limit = crate::web_limits().input_items;
    if count >= limit {
        return Err(Exceeded::Items(limit).into());
    }
    Ok(())
}

#[derive(Clone, Debug, Default)]
pub struct Headers {
    pub entries: Vec<(String, String)>,
}

impl Headers {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, name: String, value: String) {
        self.entries.push((name, value));
    }

    pub fn set(&mut self, name: String, value: String) {
        if let Some((_, v)) = self
            .entries
            .iter_mut()
            .find(|(k, _)| k.eq_ignore_ascii_case(&name))
        {
            *v = value;
        } else {
            self.entries.push((name, value));
        }
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn get(&self, name: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Clone, Debug, Default)]
pub struct Query {
    pub entries: Vec<(String, String)>,
}

impl Query {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, name: String, value: String) -> Result<(), WebFailure> {
        room_for_one_more(self.entries.len())?;
        self.entries.push((name, value));
        Ok(())
    }

    #[must_use]
    pub fn encode(&self) -> String {
        let mut out = String::new();
        for (i, (k, v)) in self.entries.iter().enumerate() {
            if i > 0 {
                out.push('&');
            }
            out.push_str(&percent_encode(k));
            out.push('=');
            out.push_str(&percent_encode(v));
        }
        out
    }
}

#[derive(Clone, Debug, Default)]
pub struct Fields {
    pub entries: Vec<(String, String)>,
}

impl Fields {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, name: String, value: String) -> Result<(), WebFailure> {
        room_for_one_more(self.entries.len())?;
        self.entries.push((name, value));
        Ok(())
    }

    #[must_use]
    pub fn encode(&self) -> String {
        let mut out = String::new();
        for (i, (k, v)) in self.entries.iter().enumerate() {
            if i > 0 {
                out.push('&');
            }
            out.push_str(&percent_encode_mode(k, true));
            out.push('=');
            out.push_str(&percent_encode_mode(v, true));
        }
        out
    }
}

#[derive(Clone, Debug, Default)]
pub struct Form {
    pub fields: Vec<(String, String)>,
    pub files: Vec<(String, String, String)>,
}

impl Form {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_field(&mut self, name: String, value: String) -> Result<(), WebFailure> {
        room_for_one_more(self.fields.len() + self.files.len())?;
        self.fields.push((name, value));
        Ok(())
    }

    pub fn add_file(
        &mut self,
        name: String,
        path: String,
        content_type: String,
    ) -> Result<(), WebFailure> {
        room_for_one_more(self.fields.len() + self.files.len())?;
        self.files.push((name, path, content_type));
        Ok(())
    }
}

fn percent_encode(input: &str) -> String {
    percent_encode_mode(input, false)
}

fn percent_encode_mode(input: &str, space_as_plus: bool) -> String {
    let mut out = String::new();
    for b in input.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' if space_as_plus => {
                out.push('+');
            }
            _ => {
                use std::fmt::Write;
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}
