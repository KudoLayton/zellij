// Shared storage for the code points a `TerminalCharacter` carries after its first one, when
// there are two or more of them (one extra code point is stored inline in the cell; see the
// comment on `TerminalCharacter::packed`).
//
// - The cell stores only an id (23 bits, so at most MAX_ID entries). The entry holds the extra
//   code points as text, without the cell's first `character`.
// - Identical suffixes share one entry (`by_text`, or `by_size` with OSC 66 metadata).
//   A screen full of the same emoji costs one
//   entry, not one per cell.
// - Entries are reference counted: a cell `retain`s its id when cloned and `release`s it when
//   dropped or overwritten. At zero the entry is freed and its id reused (`free`). A count that
//   reaches u32::MAX saturates and the entry is never freed.
// - Memory is capped at DEFAULT_BYTE_LIMIT, charging each entry its text length plus
//   ENTRY_OVERHEAD. When full, `intern` returns None, the caller drops the code point, and one
//   warning is logged until usage falls below 3/4 of the limit.
// - There is one table per thread (`thread_local!`). Cells and their ids must stay on the
//   thread that created them; an id is meaningless in another thread's table.
use super::text_sizing::TextSize;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub const DEFAULT_BYTE_LIMIT: usize = 32 * 1024 * 1024;
pub const ENTRY_OVERHEAD: usize = 64;
pub const MAX_ID: u32 = (1 << 23) - 1;

struct Entry {
    text: Option<Rc<str>>,
    refs: u32,
    size: Option<TextSize>,
}

struct ClusterTable {
    entries: Vec<Entry>,
    free: Vec<u32>,
    by_text: HashMap<Rc<str>, u32>,
    by_size: HashMap<(Rc<str>, TextSize), u32>,
    bytes: usize,
    limit: usize,
    warned: bool,
}

impl ClusterTable {
    fn new() -> Self {
        ClusterTable {
            entries: Vec::new(),
            free: Vec::new(),
            by_text: HashMap::new(),
            by_size: HashMap::new(),
            bytes: 0,
            limit: DEFAULT_BYTE_LIMIT,
            warned: false,
        }
    }

    fn intern(&mut self, text: &str, size: Option<TextSize>) -> Option<u32> {
        let key = size.map(|s| (Rc::<str>::from(text), s));
        if let Some(id) = match &key {
            Some(key) => self.by_size.get(key),
            None => self.by_text.get(text),
        } {
            let entry = &mut self.entries[*id as usize];
            entry.refs = entry.refs.saturating_add(1);
            return Some(*id);
        }
        let cost = text.len() + ENTRY_OVERHEAD;
        if self.bytes + cost > self.limit {
            if !self.warned {
                log::warn!(
                    "grapheme cluster table limit of {} bytes reached, dropping combining code points",
                    self.limit
                );
                self.warned = true;
            }
            return None;
        }
        let id = match self.free.pop() {
            Some(id) => id,
            None => {
                let next = self.entries.len() as u32;
                if next > MAX_ID {
                    return None;
                }
                self.entries.push(Entry {
                    text: None,
                    refs: 0,
                    size: None,
                });
                next
            },
        };
        let text = if let Some(key) = key {
            let text = key.0.clone();
            self.by_size.insert(key, id);
            text
        } else {
            let text = Rc::<str>::from(text);
            self.by_text.insert(text.clone(), id);
            text
        };
        self.entries[id as usize] = Entry {
            text: Some(text),
            refs: 1,
            size,
        };
        self.bytes += cost;
        Some(id)
    }

    fn retain(&mut self, id: u32) {
        if let Some(entry) = self.entries.get_mut(id as usize) {
            if entry.text.is_some() {
                entry.refs = entry.refs.saturating_add(1);
            }
        }
    }

    fn release(&mut self, id: u32) {
        let Some(entry) = self.entries.get_mut(id as usize) else {
            return;
        };
        if entry.text.is_none() || entry.refs == u32::MAX {
            return;
        }
        entry.refs -= 1;
        if entry.refs == 0 {
            if let Some(text) = entry.text.take() {
                self.bytes -= text.len() + ENTRY_OVERHEAD;
                if let Some(size) = entry.size.take() {
                    self.by_size.remove(&(text, size));
                } else {
                    self.by_text.remove(&text);
                }
                self.free.push(id);
                if self.warned && self.bytes < self.limit / 4 * 3 {
                    self.warned = false;
                }
            }
        }
    }

    fn text(&self, id: u32) -> Option<Rc<str>> {
        self.entries.get(id as usize).and_then(|e| e.text.clone())
    }
}

thread_local! {
    static TABLE: RefCell<ClusterTable> = RefCell::new(ClusterTable::new());
}

pub fn intern(text: &str) -> Option<u32> {
    intern_with_size(text, None)
}

pub(crate) fn has_sized_cells() -> bool {
    TABLE.with(|table| !table.borrow().by_size.is_empty())
}

pub(crate) fn size(id: u32) -> Option<TextSize> {
    TABLE.with(|table| table.borrow().entries.get(id as usize).and_then(|e| e.size))
}

pub(crate) fn intern_with_size(text: &str, size: Option<TextSize>) -> Option<u32> {
    TABLE
        .try_with(|table| table.borrow_mut().intern(text, size))
        .ok()
        .flatten()
}

pub fn retain(id: u32) {
    let _ = TABLE.try_with(|table| {
        if let Ok(mut table) = table.try_borrow_mut() {
            table.retain(id);
        }
    });
}

pub fn release(id: u32) {
    let _ = TABLE.try_with(|table| {
        if let Ok(mut table) = table.try_borrow_mut() {
            table.release(id);
        }
    });
}

pub fn text(id: u32) -> Option<Rc<str>> {
    TABLE
        .try_with(|table| table.borrow().text(id))
        .ok()
        .flatten()
}

pub fn bytes() -> usize {
    TABLE.try_with(|table| table.borrow().bytes).unwrap_or(0)
}

pub fn byte_limit() -> usize {
    TABLE
        .try_with(|table| table.borrow().limit)
        .unwrap_or(DEFAULT_BYTE_LIMIT)
}

pub fn live_entries() -> usize {
    TABLE
        .try_with(|table| {
            let t = table.borrow();
            t.by_text.len() + t.by_size.len()
        })
        .unwrap_or(0)
}

#[cfg(test)]
pub fn set_limit_for_tests(limit: usize) {
    TABLE.with(|table| table.borrow_mut().limit = limit);
}

#[cfg(test)]
pub fn refs_for_tests(id: u32) -> u32 {
    TABLE.with(|table| {
        table
            .borrow()
            .entries
            .get(id as usize)
            .map(|e| e.refs)
            .unwrap_or(0)
    })
}
