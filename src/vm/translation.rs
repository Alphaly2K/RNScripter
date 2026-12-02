// SPDX-License-Identifier: LGPL-2.1-only

use std::borrow::Cow;
use std::ops::Range;

use serde::{Deserialize, Serialize};

pub(super) type Translator<'a> = Box<dyn Fn(&str) -> Option<String> + Send + Sync + 'a>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct TranslationSpan {
    pub source: Range<usize>,
    #[serde(skip)]
    pub replacement: Option<String>,
}

pub(super) fn valid_spans(source: &str, spans: &[TranslationSpan]) -> bool {
    let mut previous_end = 0;
    for span in spans {
        let range = &span.source;
        if range.start < previous_end
            || range.start >= range.end
            || source.get(range.clone()).is_none()
        {
            return false;
        }
        previous_end = range.end;
    }
    true
}

// Older saves retained explicit line breaks and links but omitted the original chunks.
pub(super) fn legacy_spans(
    source: &str,
    links: impl Iterator<Item = Range<usize>>,
) -> Vec<TranslationSpan> {
    let mut spans = Vec::new();
    let mut offset = 0;
    for link in links.chain(std::iter::once(source.len()..source.len())) {
        let (Some(plain), Some(caption)) =
            (source.get(offset..link.start), source.get(link.clone()))
        else {
            return Vec::new();
        };
        for line in plain.split_inclusive('\n') {
            let text = line.strip_suffix('\n').unwrap_or(line);
            if !text.trim().is_empty() {
                spans.push(TranslationSpan {
                    source: offset..offset + text.len(),
                    replacement: None,
                });
            }
            offset += line.len();
        }
        if !caption.trim().is_empty() {
            spans.push(TranslationSpan {
                source: link.clone(),
                replacement: None,
            });
        }
        offset = link.end;
    }
    spans
}

pub(super) fn refresh(
    source: &str,
    spans: &mut [TranslationSpan],
    translator: Option<&Translator<'_>>,
) {
    for span in spans {
        span.replacement = translate_dialogue(translator, &source[span.source.clone()]);
    }
}

pub(super) fn translate(translator: Option<&Translator<'_>>, source: &str) -> Option<String> {
    if source.trim().is_empty() {
        return None;
    }
    translator?(source).filter(|text| !text.trim().is_empty() && text != source)
}

pub(super) fn translate_dialogue(
    translator: Option<&Translator<'_>>,
    source: &str,
) -> Option<String> {
    let replacement = translate(translator, source)?;
    let prefix = if replacement.starts_with(char::is_whitespace) {
        ""
    } else {
        &source[..source.len() - source.trim_start().len()]
    };
    let suffix = if replacement.ends_with(char::is_whitespace) {
        ""
    } else {
        &source[source.trim_end().len()..]
    };
    if prefix.is_empty() && suffix.is_empty() {
        Some(replacement)
    } else {
        Some([prefix, replacement.as_str(), suffix].concat())
    }
}

pub(super) struct TranslatedText<'a> {
    source: &'a str,
    spans: &'a [TranslationSpan],
}

impl<'a> TranslatedText<'a> {
    pub fn new(source: &'a str, spans: &'a [TranslationSpan]) -> Self {
        Self { source, spans }
    }

    pub fn text(&self, end: usize) -> Cow<'a, str> {
        if !self.has_replacements() {
            return Cow::Borrowed(&self.source[..end]);
        }
        let mut output = String::with_capacity(end);
        let mut start = 0;
        for (range, replacement) in self.replacements() {
            if range.start >= end {
                break;
            }
            output.push_str(&self.source[start..range.start]);
            if range.end > end {
                output.push_str(&replacement[..self.replacement_prefix(range, replacement, end)]);
                return Cow::Owned(output);
            }
            output.push_str(replacement);
            start = range.end;
        }
        output.push_str(&self.source[start..end]);
        Cow::Owned(output)
    }

    pub fn display_offset(&self, index: usize) -> usize {
        let mut source_end = 0;
        let mut display_end = 0;
        for (range, replacement) in self.replacements() {
            if index < range.start {
                break;
            }
            let display_start = display_end + (range.start - source_end);
            if index < range.end {
                return display_start + self.replacement_prefix(range, replacement, index);
            }
            source_end = range.end;
            display_end = display_start + replacement.len();
        }
        display_end + (index - source_end)
    }

    pub fn source_offset(&self, index: usize) -> usize {
        let mut source_end = 0;
        let mut display_end = 0;
        for (range, replacement) in self.replacements() {
            let display_start = display_end + (range.start - source_end);
            if index < display_start {
                break;
            }
            display_end = display_start + replacement.len();
            if index < display_end {
                return range.start;
            }
            source_end = range.end;
        }
        source_end + (index - display_end)
    }

    pub fn replaces(&self, range: Range<usize>) -> bool {
        self.replacements()
            .any(|(span, _)| span.start < range.end && range.start < span.end)
    }

    pub fn has_replacements(&self) -> bool {
        self.spans.iter().any(|span| span.replacement.is_some())
    }

    fn replacements(&self) -> impl Iterator<Item = (&Range<usize>, &str)> {
        self.spans
            .iter()
            .filter_map(|span| Some((&span.source, span.replacement.as_deref()?)))
    }

    fn replacement_prefix(&self, range: &Range<usize>, replacement: &str, end: usize) -> usize {
        let shown = self.source[range.start..end].chars().count();
        let original = self.source[range.clone()].chars().count();
        let translated = replacement.chars().count();
        let count = shown.saturating_mul(translated).div_ceil(original);
        replacement
            .char_indices()
            .nth(count)
            .map_or(replacement.len(), |(index, _)| index)
    }
}
