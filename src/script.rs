// SPDX-License-Identifier: LGPL-2.1-only

use std::{borrow::Cow, collections::HashMap, error::Error, fmt};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptFormat {
    Plain,
    NscriptDat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptEncoding {
    Utf8,
    ShiftJis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextWait {
    Continue,
    None,
    Click,
    Page,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptError {
    pub line: Option<usize>,
    pub message: String,
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(line) = self.line {
            write!(f, "line {line}: ")?;
        }
        f.write_str(&self.message)
    }
}

impl Error for ScriptError {}

#[derive(Debug, Clone)]
pub struct Program {
    pub(crate) ops: Vec<Located>,
    pub(crate) labels: HashMap<String, usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Located {
    pub line: usize,
    pub op: Op,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Op {
    Command { name: String, args: String },
    Text { text: String, wait: TextWait },
}

impl Program {
    pub fn from_bytes(
        bytes: &[u8],
        format: ScriptFormat,
        encoding: ScriptEncoding,
    ) -> Result<Self, ScriptError> {
        let bytes = match format {
            ScriptFormat::Plain => Cow::Borrowed(bytes),
            ScriptFormat::NscriptDat => Cow::Owned(bytes.iter().map(|b| b ^ 0x84).collect()),
        };
        let text = match encoding {
            ScriptEncoding::Utf8 => std::str::from_utf8(&bytes).ok().map(Cow::Borrowed),
            ScriptEncoding::ShiftJis => {
                encoding_rs::SHIFT_JIS.decode_without_bom_handling_and_without_replacement(&bytes)
            }
        }
        .ok_or_else(|| ScriptError {
            line: None,
            message: format!("script contains invalid {encoding:?} bytes"),
        })?;
        Self::parse(&text)
    }

    pub fn parse(source: &str) -> Result<Self, ScriptError> {
        let mut program = Self {
            ops: Vec::new(),
            labels: HashMap::new(),
        };
        let mut lines = source.trim_start_matches('\u{feff}').lines().enumerate();
        while let Some((index, raw)) = lines.next() {
            let mut line = index + 1;
            let mut rest = raw.trim_start_matches([' ', '\t']);
            loop {
                rest = rest.trim_start_matches([' ', '\t', ':']);
                match rest.chars().next() {
                    None | Some(';') => break,
                    Some('*') => rest = program.label(line, rest)?,
                    Some('`') => {
                        let text = &rest[1..];
                        program.text(line, text);
                        break;
                    }
                    Some(c) if !c.is_ascii() || matches!(c, '@' | '\\') => {
                        program.text(line, rest);
                        break;
                    }
                    Some(_) => {
                        let (field, remaining) = command_field(line, rest)?;
                        let (name, args) = command(field);
                        if name.is_empty() {
                            return Err(at(line, "expected a command, label or dialogue"));
                        }
                        let mut args = args.to_owned();
                        // The choice list can be continued after a comma onto the next line.
                        let mut remaining = remaining;
                        let origin = line;
                        if name.eq_ignore_ascii_case("select") {
                            while (args.is_empty() || args.ends_with(',')) && remaining.is_empty() {
                                let Some((next_index, next)) = lines.next() else {
                                    return Err(at(line, "incomplete select choice list"));
                                };
                                let (next, next_remaining) = command_field(next_index + 1, next)?;
                                args.push_str(next);
                                line = next_index + 1;
                                remaining = next_remaining;
                            }
                        }
                        program.ops.push(Located {
                            line: origin,
                            op: Op::Command {
                                name: name.to_ascii_lowercase(),
                                args,
                            },
                        });
                        rest = remaining;
                    }
                }
            }
        }
        Ok(program)
    }

    fn label<'a>(&mut self, line: usize, rest: &'a str) -> Result<&'a str, ScriptError> {
        let name_len = rest[1..]
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
            .count();
        if name_len == 0 {
            return Err(at(line, "expected a label name after '*'"));
        }
        let name = &rest[1..1 + name_len];
        let next_op = self.ops.len();
        if self
            .labels
            .insert(name.to_ascii_lowercase(), next_op)
            .is_some()
        {
            return Err(at(line, format!("duplicate label '*{name}'")));
        }
        let remaining = rest[1 + name_len..].trim_start_matches([' ', '\t']);
        if !remaining.is_empty() && !remaining.starts_with([':', ';']) {
            return Err(at(line, "expected ':' after label"));
        }
        Ok(remaining)
    }

    fn text(&mut self, line: usize, mut text: &str) {
        while let Some(index) = text.find(['@', '\\']) {
            let wait = if text.as_bytes()[index] == b'@' {
                TextWait::Click
            } else {
                TextWait::Page
            };
            self.push_text(line, &text[..index], wait);
            if wait == TextWait::Page {
                return;
            }
            text = &text[index + 1..];
            if text.trim_end_matches([' ', '\t']).is_empty() {
                self.push_text(line, "", TextWait::None);
                return;
            }
        }
        let (text, continued) = match text.trim_end_matches([' ', '\t']).strip_suffix('/') {
            Some(text) => (text, true),
            None => (text, false),
        };
        if !text.is_empty() {
            self.push_text(
                line,
                text,
                if continued {
                    TextWait::Continue
                } else {
                    TextWait::None
                },
            );
        }
    }

    fn push_text(&mut self, line: usize, text: &str, wait: TextWait) {
        self.ops.push(Located {
            line,
            op: Op::Text {
                text: text.to_owned(),
                wait,
            },
        });
    }
}

pub(crate) fn command(raw: &str) -> (&str, &str) {
    let raw = raw.trim_start_matches([' ', '\t']);
    let len = raw
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
        .count();
    if !raw
        .as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
    {
        return ("", raw);
    }
    (&raw[..len], raw[len..].trim_matches([' ', '\t']))
}

fn command_field(line: usize, raw: &str) -> Result<(&str, &str), ScriptError> {
    let mut quoted = false;
    for (index, ch) in raw.char_indices() {
        match ch {
            '"' => quoted = !quoted,
            ':' if !quoted => return Ok((raw[..index].trim(), &raw[index + 1..])),
            ';' if !quoted => return Ok((raw[..index].trim(), "")),
            _ => {}
        }
    }
    if quoted {
        return Err(at(line, "unterminated quoted string"));
    }
    Ok((raw.trim(), ""))
}

fn at(line: usize, message: impl Into<String>) -> ScriptError {
    ScriptError {
        line: Some(line),
        message: message.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_multibyte_text_before_tokenizing_wait_markers() {
        // The Shift-JIS encoding of ソ ends in the same byte as a page wait.
        let script: Vec<_> = b"*start\r\n\x83\x5c\x82\xa0@\x82\xa2\\ignored\r\nend\r\n"
            .iter()
            .map(|b| b ^ 0x84)
            .collect();
        let program =
            Program::from_bytes(&script, ScriptFormat::NscriptDat, ScriptEncoding::ShiftJis)
                .unwrap();
        assert_eq!(
            program.ops,
            [
                Located {
                    line: 2,
                    op: Op::Text {
                        text: "ソあ".into(),
                        wait: TextWait::Click,
                    },
                },
                Located {
                    line: 2,
                    op: Op::Text {
                        text: "い".into(),
                        wait: TextWait::Page,
                    },
                },
                Located {
                    line: 3,
                    op: Op::Command {
                        name: "end".into(),
                        args: String::new(),
                    },
                },
            ]
        );
    }
}
