// SPDX-License-Identifier: LGPL-2.1-only

use std::{borrow::Cow, collections::HashMap, error::Error, fmt};

use sha2::{Digest, Sha256};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptFormat {
    Plain,
    /// Plain script with an explicit UTF-8 encoding declaration in its filename.
    Utf8,
    NscriptDat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptEncoding {
    Utf8,
    ShiftJis,
    Latin1,
}

impl ScriptEncoding {
    pub(crate) fn decode(self, bytes: &[u8]) -> Option<Cow<'_, str>> {
        match self {
            Self::Utf8 => std::str::from_utf8(bytes).ok().map(Cow::Borrowed),
            Self::ShiftJis => {
                encoding_rs::SHIFT_JIS.decode_without_bom_handling_and_without_replacement(bytes)
            }
            Self::Latin1 => Some(decode_latin1(bytes)),
        }
    }

    pub(crate) fn encode(self, text: &str) -> Option<Cow<'_, [u8]>> {
        match self {
            Self::Utf8 => Some(Cow::Borrowed(text.as_bytes())),
            Self::ShiftJis => {
                let (bytes, _, errors) = encoding_rs::SHIFT_JIS.encode(text);
                (!errors).then_some(bytes)
            }
            Self::Latin1 if text.is_ascii() => Some(Cow::Borrowed(text.as_bytes())),
            Self::Latin1 => text
                .chars()
                .map(|ch| u8::try_from(u32::from(ch)).ok())
                .collect::<Option<Vec<_>>>()
                .map(Cow::Owned),
        }
    }
}

pub(crate) fn decode_latin1(bytes: &[u8]) -> Cow<'_, str> {
    match std::str::from_utf8(bytes) {
        Ok(ascii) if ascii.is_ascii() => Cow::Borrowed(ascii),
        _ => Cow::Owned(bytes.iter().map(|&byte| char::from(byte)).collect()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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
    pub(crate) source_line_count: usize,
    pub(crate) has_wait_escapes: bool,
    pub(crate) legacy_wait_layout: Option<Box<Program>>,
    screen_size: (u32, u32),
    pub(crate) digest: [u8; 32],
    pub(crate) global_start: u16,
    pub(crate) encoding: ScriptEncoding,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Located {
    pub line: usize,
    pub op: Op,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Op {
    Label(String),
    JumpMarker,
    Command {
        name: String,
        args: String,
    },
    Text {
        text: String,
        wait: TextWait,
        literal: bool,
        starts_line: bool,
    },
}

fn invalid_encoding(encoding: ScriptEncoding) -> ScriptError {
    ScriptError {
        line: None,
        message: format!("script contains invalid {encoding:?} bytes"),
    }
}

fn decode_script(bytes: &[u8], format: ScriptFormat) -> Cow<'_, [u8]> {
    match format {
        ScriptFormat::Plain | ScriptFormat::Utf8 => Cow::Borrowed(bytes),
        ScriptFormat::NscriptDat => Cow::Owned(bytes.iter().map(|byte| byte ^ 0x84).collect()),
    }
}

impl Program {
    pub fn from_bytes(
        bytes: &[u8],
        format: ScriptFormat,
        encoding: ScriptEncoding,
    ) -> Result<Self, ScriptError> {
        Self::from_decoded_bytes(&decode_script(bytes, format), encoding)
    }

    /// Detect UTF-8 and Shift-JIS, with a Latin-1 fallback for legacy single-byte dialogue.
    pub fn from_bytes_auto(bytes: &[u8], format: ScriptFormat) -> Result<Self, ScriptError> {
        let decoded = decode_script(bytes, format);
        if format == ScriptFormat::Utf8 {
            return Self::from_decoded_bytes(&decoded, ScriptEncoding::Utf8);
        }
        if (format == ScriptFormat::Plain || !decoded.is_ascii())
            && let Some(text) = ScriptEncoding::Utf8.decode(&decoded)
        {
            return Self::parse_encoded(&text, ScriptEncoding::Utf8);
        }
        if let Some(text) = ScriptEncoding::ShiftJis.decode(&decoded) {
            return Self::parse_encoded(&text, ScriptEncoding::ShiftJis);
        }
        if decoded.split(|&byte| byte == b'\n').any(|line| {
            let line = line.trim_ascii_start();
            line.starts_with(b"`") && ScriptEncoding::ShiftJis.decode(line).is_none()
        }) {
            return Self::parse_encoded(&decode_latin1(&decoded), ScriptEncoding::Latin1);
        }
        Err(invalid_encoding(ScriptEncoding::ShiftJis))
    }

    fn from_decoded_bytes(bytes: &[u8], encoding: ScriptEncoding) -> Result<Self, ScriptError> {
        let text = encoding
            .decode(bytes)
            .ok_or_else(|| invalid_encoding(encoding))?;
        Self::parse_encoded(&text, encoding)
    }

    fn parse_encoded(text: &str, encoding: ScriptEncoding) -> Result<Self, ScriptError> {
        let mut program = Self::parse(text)?;
        program.encoding = encoding;
        if let Some(legacy) = &mut program.legacy_wait_layout {
            legacy.encoding = encoding;
        }
        Ok(program)
    }

    /// The logical resolution declared by the script header.
    pub fn screen_size(&self) -> (u32, u32) {
        self.screen_size
    }

    pub fn parse(source: &str) -> Result<Self, ScriptError> {
        let mut program = Self::compile(source, true)?;
        if program.has_wait_escapes {
            // Save slots written before wait escapes use the earlier instruction offsets.
            program.legacy_wait_layout = Self::compile(source, false).ok().map(Box::new);
        }
        Ok(program)
    }

    fn compile(source: &str, wait_escapes: bool) -> Result<Self, ScriptError> {
        let digest = Sha256::digest(source.as_bytes()).into();
        let source = source.trim_start_matches('\u{feff}');
        let screen_size = source
            .lines()
            .next()
            .map(str::trim)
            .map(str::to_ascii_lowercase);
        let screen_size = match screen_size.as_deref() {
            Some(header) if header.starts_with(";mode800") => (800, 600),
            Some(header) if header.starts_with(";mode400") => (400, 300),
            Some(header) if header.starts_with(";mode320") => (320, 240),
            Some(header) => extended_stage_size(header).unwrap_or((640, 480)),
            None => (640, 480),
        };
        let global_start = source
            .lines()
            .next()
            .and_then(|line| {
                line.split(';').find_map(|directive| {
                    let directive = directive.trim_ascii_start();
                    let digits = directive.strip_prefix("value")?.trim_ascii_start();
                    let end = digits
                        .find(|ch: char| !ch.is_ascii_digit())
                        .unwrap_or(digits.len());
                    digits[..end].parse().ok()
                })
            })
            .unwrap_or(200);
        let mut program = Self {
            ops: Vec::new(),
            labels: HashMap::new(),
            source_line_count: source.lines().count(),
            has_wait_escapes: false,
            legacy_wait_layout: None,
            screen_size,
            digest,
            global_start,
            encoding: ScriptEncoding::Utf8,
        };
        let mut in_define = false;
        let mut label_log = false;
        let mut english = false;
        let mut wide_tags = false;
        let mut lines = source.lines().enumerate().peekable();
        while let Some((index, raw)) = lines.next() {
            let mut line = index + 1;
            let mut rest = raw.trim_start_matches([' ', '\t']);
            loop {
                rest = rest.trim_start_matches([' ', '\t', ':']);
                match rest.chars().next() {
                    None | Some(';') => break,
                    Some('*') => {
                        let (label, remaining) = program.label(line, rest)?;
                        if label.eq_ignore_ascii_case("define") {
                            in_define = true;
                        } else if label.eq_ignore_ascii_case("start") {
                            in_define = false;
                        }
                        rest = remaining;
                    }
                    Some('~') => {
                        program.ops.push(Located {
                            line,
                            op: Op::JumpMarker,
                        });
                        rest = &rest[1..];
                    }
                    Some('\'') if rest[1..].trim_ascii_start().starts_with('"') => {
                        rest = rest[1..].trim_ascii_start();
                    }
                    Some('`') => {
                        let text = &rest[1..];
                        program.text(line, text, true, wide_tags, wait_escapes);
                        break;
                    }
                    Some('>') if english => {
                        program.text(
                            line,
                            &rest[1..].replace('\t', ""),
                            true,
                            wide_tags,
                            wait_escapes,
                        );
                        break;
                    }
                    Some(c)
                        if !c.is_ascii()
                            || c.is_ascii_digit()
                            || matches!(c, '@' | '\\' | '%' | '$' | '"')
                            || dialogue_timing_prefix(rest).is_some()
                            || dialogue_color_prefix(rest).is_some()
                            || (wait_escapes && explicit_wait_escape(rest))
                            || (c == '[' && dialogue_tag_prefix(rest, wide_tags).is_some())
                            || (c == '(' && ruby_prefix(rest).is_some())
                            || (c == '<' && text_button_prefix(rest).is_some())
                            || (c == '{' && dialogue_assignment_prefix(rest).is_some()) =>
                    {
                        program.text(line, rest, false, wide_tags, wait_escapes);
                        break;
                    }
                    Some(_) => {
                        let (field, remaining) = command_field(line, rest)?;
                        let (name, args) = command(field);
                        if name.is_empty() {
                            return Err(at(line, "expected a command, label or dialogue"));
                        }
                        if name.eq_ignore_ascii_case("english") {
                            if !in_define || !args.is_empty() {
                                return Err(at(
                                    line,
                                    "english takes no arguments and requires *define",
                                ));
                            }
                            english = true;
                        } else if name.eq_ignore_ascii_case("labellog") {
                            if !in_define || !args.is_empty() {
                                return Err(at(
                                    line,
                                    "labellog takes no arguments and requires *define",
                                ));
                            }
                            label_log = true;
                        } else if name.eq_ignore_ascii_case("zenkakko") {
                            if !in_define || !args.is_empty() {
                                return Err(at(
                                    line,
                                    "zenkakko takes no arguments and requires *define",
                                ));
                            }
                            wide_tags = true;
                        } else if name.eq_ignore_ascii_case("game") {
                            in_define = false;
                        }
                        let mut args = args.to_owned();
                        // A choice separator can appear before or after the line break.
                        let mut remaining = remaining;
                        let origin = line;
                        if ["select", "selnum", "selgosub", "csel"]
                            .iter()
                            .any(|choice| name.eq_ignore_ascii_case(choice))
                        {
                            while remaining.is_empty() {
                                let expects_choice = args.is_empty() || args.ends_with(',');
                                if !expects_choice {
                                    while lines
                                        .next_if(|(_, next)| {
                                            next.trim_matches([' ', '\t']).is_empty()
                                        })
                                        .is_some()
                                    {}
                                    if !lines.peek().is_some_and(|(_, next)| {
                                        next.trim_start_matches([' ', '\t']).starts_with(',')
                                    }) {
                                        break;
                                    }
                                }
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
        // Older saves store instruction offsets in scripts without label logging.
        if !label_log {
            let mut address = 0;
            program.ops.retain(|located| {
                if let Op::Label(name) = &located.op {
                    program.labels.insert(name.clone(), address);
                    false
                } else {
                    address += 1;
                    true
                }
            });
        }
        Ok(program)
    }

    fn label<'a>(&mut self, line: usize, rest: &'a str) -> Result<(&'a str, &'a str), ScriptError> {
        let name_len = rest[1..]
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
            .count();
        if name_len == 0 {
            return Err(at(line, "expected a label name after '*'"));
        }
        let name = &rest[1..1 + name_len];
        let next_op = self.ops.len();
        let key = name.to_ascii_lowercase();
        if self.labels.insert(key.clone(), next_op).is_some() {
            return Err(at(line, format!("duplicate label '*{name}'")));
        }
        self.ops.push(Located {
            line,
            op: Op::Label(key),
        });
        let remaining = rest[1 + name_len..].trim_start_matches([' ', '\t']);
        if !remaining.is_empty() && !remaining.starts_with([':', ';']) {
            return Err(at(line, "expected ':' after label"));
        }
        Ok((name, remaining))
    }

    fn text(
        &mut self,
        line: usize,
        mut text: &str,
        literal: bool,
        wide_tags: bool,
        wait_escapes: bool,
    ) {
        let mut starts_line = true;
        let mut offset = if literal {
            0
        } else {
            dialogue_tag_prefix(text, wide_tags).map_or(0, |(_, tail)| text.len() - tail.len())
        };
        loop {
            let (index, escaped) = dialogue_wait_index(&text[offset..], literal, wait_escapes);
            self.has_wait_escapes |= escaped;
            let Some(index) = index.map(|index| index + offset) else {
                break;
            };
            let wait = if text.as_bytes()[index] == b'@' {
                TextWait::Click
            } else {
                TextWait::Page
            };
            self.push_text(line, &text[..index], wait, literal, starts_line);
            if wait == TextWait::Page {
                return;
            }
            text = &text[index + 1..];
            starts_line = false;
            offset = 0;
            if text.trim_end_matches([' ', '\t']).is_empty() {
                self.push_text(line, "", TextWait::None, literal, false);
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
                literal,
                starts_line,
            );
        }
    }

    fn push_text(
        &mut self,
        line: usize,
        text: &str,
        wait: TextWait,
        literal: bool,
        starts_line: bool,
    ) {
        self.ops.push(Located {
            line,
            op: Op::Text {
                text: text.to_owned(),
                wait,
                literal,
                starts_line,
            },
        });
    }
}

pub(crate) fn dialogue_tag_prefix(text: &str, wide_tags: bool) -> Option<(&str, &str)> {
    if let Some(body) = text.strip_prefix('[') {
        body.split_once(']')
    } else if wide_tags {
        text.strip_prefix('【')?.split_once('】')
    } else {
        None
    }
}

pub(crate) fn dialogue_color_prefix(text: &str) -> Option<([u8; 3], &str)> {
    let body = text.strip_prefix('#')?;
    let hex = body.get(..6)?;
    if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let [_, red, green, blue] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some(([red, green, blue], &body[6..]))
}

#[derive(Clone, Copy)]
pub(crate) enum DialogueTiming {
    Speed(i32),
    Wait { millis: u32, skippable: bool },
}

pub(crate) fn dialogue_timing_prefix(text: &str) -> Option<(DialogueTiming, &str)> {
    if let Some(tail) = text.strip_prefix("!sd") {
        return Some((
            DialogueTiming::Speed(-1),
            tail.trim_start_matches([' ', '\t']),
        ));
    }
    let kind = *text.as_bytes().get(1)?;
    if !text.starts_with('!') || !matches!(kind, b's' | b'w' | b'd') {
        return None;
    }
    let amount = &text[2..];
    let digits = amount.bytes().take_while(u8::is_ascii_digit).count();
    let millis = amount[..digits].parse::<i32>().ok()?;
    let timing = if kind == b's' {
        DialogueTiming::Speed(millis)
    } else {
        DialogueTiming::Wait {
            millis: millis as u32,
            skippable: kind == b'd',
        }
    };
    Some((timing, amount[digits..].trim_start_matches([' ', '\t'])))
}

pub(crate) fn explicit_wait_escape(text: &str) -> bool {
    matches!(text.as_bytes(), [b'_', b'@' | b'\\', ..])
}

pub(crate) fn dialogue_variable_length(name: &str) -> usize {
    if name.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        name.bytes().take_while(u8::is_ascii_digit).count()
    } else {
        name.bytes()
            .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
            .count()
    }
}

pub(crate) fn dialogue_wait_index(
    text: &str,
    literal: bool,
    wait_escapes: bool,
) -> (Option<usize>, bool) {
    let mut offset = 0;
    let mut escaped = false;
    while let Some(index) = text[offset..].find(['@', '\\', '_', '{', '$', '%']) {
        let index = offset + index;
        let tail = &text[index..];
        offset = match tail.as_bytes()[0] {
            b'@' | b'\\' => return (Some(index), escaped),
            b'_' if wait_escapes && explicit_wait_escape(tail) => {
                escaped = true;
                index + 2
            }
            b'$' | b'%' if wait_escapes && !literal => {
                index + 1 + dialogue_variable_length(&tail[1..])
            }
            b'{' if !literal => dialogue_assignment_prefix(tail)
                .map_or(index + 1, |(_, tail)| text.len() - tail.len()),
            _ => index + 1,
        };
    }
    (None, escaped)
}

pub(crate) fn strip_display_marker(text: &str) -> &str {
    text.trim_start_matches('`')
}

pub(crate) fn dialogue_assignment_prefix(text: &str) -> Option<(&str, &str)> {
    let body = text.strip_prefix('{')?;
    if !body.starts_with(['%', '$']) {
        return None;
    }
    let end = body.find(['{', '}', '\n'])?;
    if body.as_bytes()[end] != b'}' || !body[..end].contains(',') {
        return None;
    }
    Some((&body[..end], &body[end + 1..]))
}

pub(crate) fn ruby_prefix(text: &str) -> Option<(&str, &str, &str)> {
    let text = text.strip_prefix('(')?;
    let end = dialogue_markup_end(text, ['(', ')', '\n', '@', '\\'])?;
    if text.as_bytes()[end] != b')' {
        return None;
    }
    let (base, reading) = text[..end].split_once('/')?;
    (!base.is_empty() && !reading.is_empty()).then_some((base, reading, &text[end + 1..]))
}

pub(crate) fn text_button_prefix(text: &str) -> Option<(Option<i32>, &str, &str)> {
    let text = text.strip_prefix('<')?;
    let end = dialogue_markup_end(text, ['<', '>', '\n', '@', '\\'])?;
    if text.as_bytes()[end] != b'>' {
        return None;
    }
    let field = &text[..end];
    let digits = field.bytes().take_while(u8::is_ascii_digit).count();
    let id = if digits == 0 {
        None
    } else {
        Some(field[..digits].parse().ok()?)
    };
    let caption = &field[digits..];
    (!caption.is_empty()).then_some((id, caption, &text[end + 1..]))
}

fn dialogue_markup_end(text: &str, delimiters: [char; 5]) -> Option<usize> {
    text.match_indices(delimiters)
        .find(|&(index, mark)| {
            !matches!(mark, "@" | "\\") || index == 0 || text.as_bytes()[index - 1] != b'_'
        })
        .map(|(index, _)| index)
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

fn extended_stage_size(header: &str) -> Option<(u32, u32)> {
    let settings = header.strip_prefix(";$")?.split(';').next()?;
    let (_, size) = settings.split_once('s')?;
    let (width, height) = size.split_once(',')?;
    let digits = height.bytes().take_while(u8::is_ascii_digit).count();
    let width = width.parse::<u32>().ok()?;
    let height = height[..digits].parse::<u32>().ok()?;
    let valid = 1..=4096;
    (valid.contains(&width) && valid.contains(&height)).then_some((width, height))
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
    fn detects_legacy_single_byte_dialogue_and_arguments() {
        let source = b"*start\nmov $0,\"caf\xe9\"\n`caf\xe9 @\n\"Salut\"@\nend\n";
        let packed: Vec<_> = source.iter().map(|byte| byte ^ 0x84).collect();
        let program = Program::from_bytes_auto(&packed, ScriptFormat::NscriptDat).unwrap();
        assert_eq!(program.encoding, ScriptEncoding::Latin1);
        let expected =
            Program::parse("*start\nmov $0,\"café\"\n`café @\n\"Salut\"@\nend\n").unwrap();
        assert_eq!(program.ops, expected.ops);
        assert_eq!(
            program.encoding.encode("café").as_deref(),
            Some(b"caf\xe9".as_slice())
        );
        assert!(
            Program::from_bytes_auto(b"*start\nmov $0,\"\x82\"\n", ScriptFormat::Plain).is_err()
        );
    }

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
                        literal: false,
                        starts_line: true,
                    },
                },
                Located {
                    line: 2,
                    op: Op::Text {
                        text: "い".into(),
                        wait: TextWait::Page,
                        literal: false,
                        starts_line: false,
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
