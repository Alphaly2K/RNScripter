// SPDX-License-Identifier: LGPL-2.1-only

use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize)]
struct DialoguePage {
    text: String,
    tag: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct DialogueLog {
    pages: VecDeque<DialoguePage>,
    limit: usize,
    pub pagetag: bool,
    #[serde(default)]
    pub wide_tags: bool,
    pub tag: Option<String>,
}

impl Default for DialogueLog {
    fn default() -> Self {
        Self {
            pages: VecDeque::new(),
            limit: 16,
            pagetag: false,
            wide_tags: false,
            tag: None,
        }
    }
}

impl DialogueLog {
    pub fn set_limit(&mut self, limit: usize) {
        self.limit = limit;
        while self.pages.len() > self.limit {
            self.pages.pop_front();
        }
    }

    pub fn advance(&mut self, text: String) {
        let tag = self.tag.take();
        if self.limit == 0 || text.is_empty() {
            return;
        }
        if self.pages.len() >= self.limit {
            self.pages.pop_front();
        }
        self.pages.push_back(DialoguePage { text, tag });
    }

    pub fn clear(&mut self) {
        self.tag = None;
        self.pages.clear();
    }

    pub fn has_page(&self, previous: usize) -> bool {
        previous <= self.pages.len()
    }

    pub fn pages(&self) -> impl Iterator<Item = &str> {
        self.pages.iter().rev().map(|page| page.text.as_str())
    }

    fn previous(&self, index: usize) -> Option<&DialoguePage> {
        self.pages.iter().rev().nth(index.checked_sub(1)?)
    }

    pub fn text(&self, index: usize) -> &str {
        self.previous(index).map_or("", |page| &page.text)
    }

    pub fn tag(&self, index: usize) -> &str {
        if index == 0 {
            self.tag.as_deref().unwrap_or_default()
        } else {
            self.previous(index)
                .and_then(|page| page.tag.as_deref())
                .unwrap_or_default()
        }
    }
}
