// SPDX-License-Identifier: LGPL-2.1-only

use serde::{Deserialize, Serialize};

use super::{Exec, Pause, Vm, VmError, count};

pub(super) const MAX_BYTES: usize = 8 * 1024 * 1024;
const MAX_FIELDS: usize = 200_000;

#[derive(Clone, Serialize, Deserialize)]
pub(super) enum CsvFile {
    Read { fields: Vec<String>, next: usize },
    Write { path: String, data: String },
}

impl CsvFile {
    pub(super) fn valid(&self) -> bool {
        match self {
            Self::Read { fields, next } => {
                *next <= fields.len()
                    && fields.len() <= MAX_FIELDS
                    && fields
                        .iter()
                        .try_fold(0usize, |bytes, field| bytes.checked_add(field.len()))
                        .is_some_and(|bytes| bytes <= MAX_BYTES)
            }
            Self::Write { data, .. } => data.len() <= MAX_BYTES,
        }
    }
}

impl Vm<'_> {
    pub(super) fn csv_open(&mut self, args: &[&str]) -> Exec {
        count(args, 2, 2)?;
        if self.csv.is_some() {
            return Err("close the open CSV before opening another file".into());
        }
        let path = self.string_expr(args[0])?;
        match self.string_expr(args[1])?.as_str() {
            "r" => self.pause = Some(Pause::ReadCsv(path)),
            "w" => {
                self.csv = Some(CsvFile::Write {
                    path,
                    data: String::new(),
                })
            }
            "rc" | "wc" => return Err("encrypted CSV mode is unavailable".into()),
            _ => return Err("csvopen expects mode r or w".into()),
        }
        Ok(())
    }

    /// Supply CSV resource bytes requested by `Yield::ReadCsv`.
    pub fn provide_csv(&mut self, bytes: &[u8]) -> Result<(), VmError> {
        let line = self
            .program
            .ops
            .get(self.pc.saturating_sub(1))
            .map_or(0, |op| op.line);
        let error = |message: &str| VmError {
            line,
            message: message.into(),
        };
        if !matches!(self.pause, Some(Pause::ReadCsv(_))) {
            return Err(error("no pending CSV read"));
        }
        if bytes.len() > MAX_BYTES {
            return Err(error("CSV exceeds its size limit"));
        }
        let text = self
            .program
            .encoding
            .decode(bytes)
            .ok_or_else(|| error("invalid CSV encoding"))?;
        let fields =
            parse_fields(text.trim_start_matches('\u{feff}')).map_err(|message| error(&message))?;
        let file = CsvFile::Read { fields, next: 0 };
        if !file.valid() {
            return Err(error("CSV exceeds its size limit"));
        }
        self.csv = Some(file);
        self.pause = None;
        Ok(())
    }

    pub(super) fn csv_read(&mut self, args: &[&str]) -> Exec {
        count(args, 1, usize::MAX)?;
        for destination in args {
            let Some(CsvFile::Read { fields, next }) = &mut self.csv else {
                return Err("csvread requires a file opened for reading".into());
            };
            let value = if let Some(field) = fields.get(*next) {
                *next += 1;
                field.clone()
            } else {
                String::new()
            };
            if destination.starts_with('$') {
                let slot = self.slot(destination, '$')?;
                self.strings.insert(slot, value);
            } else {
                let target = self.number_target(destination)?;
                let number = value.trim().parse().unwrap_or(0);
                self.write_number(target, number);
            }
        }
        Ok(())
    }

    pub(super) fn csv_write(&mut self, args: &[&str]) -> Exec {
        count(args, 1, usize::MAX)?;
        if !matches!(self.csv, Some(CsvFile::Write { .. })) {
            return Err("csvwrite requires a file opened for writing".into());
        }
        let mut row = String::new();
        for (index, argument) in args.iter().enumerate() {
            let field = if argument.starts_with(['$', '"'])
                || self
                    .string_aliases
                    .contains_key(&argument.to_ascii_lowercase())
            {
                self.string_expr(argument)?
            } else {
                self.number_expr(argument)?.to_string()
            };
            if index != 0 {
                row.push(',');
            }
            append_field(&mut row, &field);
            if row.len() > MAX_BYTES {
                return Err("CSV exceeds its size limit".into());
            }
        }
        let Some(CsvFile::Write { data, .. }) = &mut self.csv else {
            unreachable!()
        };
        let newline = !data.is_empty();
        if data.len() + row.len() + if newline { 2 } else { 0 } > MAX_BYTES {
            return Err("CSV exceeds its size limit".into());
        }
        if newline {
            data.push_str("\r\n");
        }
        data.push_str(&row);
        Ok(())
    }

    pub(super) fn csv_eof(&mut self, args: &[&str]) -> Exec {
        count(args, 1, 1)?;
        let Some(CsvFile::Read { fields, next }) = &self.csv else {
            return Err("csveof requires a file opened for reading".into());
        };
        self.write_number(
            self.number_target(args[0])?,
            i32::from(*next == fields.len()),
        );
        Ok(())
    }

    pub(super) fn csv_close(&mut self, args: &[&str]) -> Exec {
        count(args, 0, 0)?;
        if let Some(CsvFile::Write { path, data }) = &self.csv {
            let bytes = self
                .program
                .encoding
                .encode(data)
                .ok_or("CSV contains characters outside the script encoding")?
                .into_owned();
            self.pause = Some(Pause::WriteCsv {
                path: path.clone(),
                bytes,
            });
        }
        self.csv = None;
        Ok(())
    }
}

fn parse_fields(text: &str) -> Exec<Vec<String>> {
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let mut input = text.chars().peekable();
    let mut fields = Vec::new();
    loop {
        let mut field = String::new();
        if input.next_if_eq(&'"').is_some() {
            loop {
                match input.next() {
                    Some('"') if input.next_if_eq(&'"').is_some() => field.push('"'),
                    Some('"') => break,
                    Some(ch) => field.push(ch),
                    None => return Err("unterminated quoted CSV field".into()),
                }
            }
        } else {
            while let Some(ch) = input.next_if(|ch| !matches!(ch, ',' | '\r' | '\n')) {
                field.push(ch);
            }
        }
        if fields.len() == MAX_FIELDS {
            return Err("CSV has too many fields".into());
        }
        fields.push(field);
        match input.next() {
            Some(end @ ('\r' | '\n')) => {
                if end == '\r' {
                    input.next_if_eq(&'\n');
                }
                if input.peek().is_none() {
                    return Ok(fields);
                }
            }
            Some(',') => {}
            None => return Ok(fields),
            Some(_) => return Err("expected a separator after a quoted CSV field".into()),
        }
    }
}

fn append_field(row: &mut String, field: &str) {
    if field.is_empty() || field.contains([',', '"', '\r', '\n']) {
        row.push('"');
        for ch in field.chars() {
            if ch == '"' {
                row.push('"');
            }
            row.push(ch);
        }
        row.push('"');
    } else {
        row.push_str(field);
    }
}

#[cfg(test)]
mod tests {
    use super::parse_fields;

    #[test]
    fn final_line_ending_does_not_add_an_empty_record() {
        for ending in ["", "\r\n", "\n", "\r"] {
            assert_eq!(
                parse_fields(&format!("name,5{ending}")).unwrap(),
                ["name", "5"]
            );
        }
        assert_eq!(parse_fields("name,\r\n").unwrap(), ["name", ""]);
        assert_eq!(parse_fields("name\n\n").unwrap(), ["name", ""]);
    }
}
