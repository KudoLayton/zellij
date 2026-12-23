//! Reflow complete OSC 66 blocks as text, not as independent rows of padding.
use super::{CharacterChunk, Grid, Row, TerminalCharacter, EMPTY_TERMINAL_CHARACTER};
use std::collections::VecDeque;

pub(super) fn height(row: &Row) -> usize {
    row.columns
        .iter()
        .filter_map(|c| {
            let size = c.text_size()?;
            (size.row == 0).then(|| size.height(c.width()))
        })
        .max()
        .unwrap_or(1)
}

fn continuation(row: &Row, offset: usize) -> Row {
    let mut result = Row::new().canonical();
    let mut x = 0;
    for cell in &row.columns {
        if let Some(mut size) = cell.text_size() {
            if size.row == 0 && size.height(cell.width()) > offset {
                size.row = offset as u8;
                if let Some(pad) =
                    TerminalCharacter::sized(" ", cell.width(), size, cell.styles.clone())
                {
                    result.add_character_at(pad, x);
                }
            }
        }
        x += cell.width();
    }
    result
}

// Only remove rows owned entirely by the heading. A TUI may have written
// independent text alongside (or through) it; never discard that text.
fn matches_pad(expected: &Row, actual: &Row) -> bool {
    actual.is_canonical
        && actual.osc133_markers.is_empty()
        && actual.columns.starts_with(&expected.columns)
        && actual.columns[expected.columns.len()..]
            .iter()
            .all(|c| c.is_plain_blank() && c.styles.background.is_none())
}

impl Grid {
    // Check before floating panes or watcher bounds clip the render chunks.
    // An application writing through a continuation destroys the glyph, not
    // just its scaling. Keep the source text in the VT for copy/scrollback.
    pub(super) fn hide_overwritten_glyphs(&self, chunks: &mut [CharacterChunk], y_offset: usize) {
        for chunk in chunks {
            let y = chunk.y - y_offset;
            let mut x = 0;
            // Anchors arrive in column order. Scan each continuation row once.
            let mut positions = [(0usize, 0usize); 7];
            let mut damaged_cells = Vec::new();
            for (index, cell) in chunk.terminal_characters.iter().enumerate() {
                let width = cell.width();
                if let Some(mut size) = cell.text_size().filter(|s| s.row == 0) {
                    let damaged = (1..size.height(width)).any(|dy| {
                        let Some(row) = self.viewport.get(y + dy) else {
                            return false;
                        };
                        size.row = dy as u8;
                        let (i, start) = &mut positions[dy];
                        while *start < x && *i < row.columns.len() {
                            *start += row.columns[*i].width();
                            *i += 1;
                        }
                        *start != x
                            || !row.columns.get(*i).is_some_and(|pad| {
                                pad.width() == width && pad.text_size() == Some(size)
                            })
                    });
                    if damaged {
                        damaged_cells.push(index);
                    }
                }
                x += width;
            }
            for index in damaged_cells.into_iter().rev() {
                let cell = &chunk.terminal_characters[index];
                let blanks = std::iter::repeat(EMPTY_TERMINAL_CHARACTER).take(cell.width());
                chunk.terminal_characters.splice(index..=index, blanks);
            }
        }
    }

    pub(super) fn invalidate_sized_rows(&mut self) {
        // Redraw connected rows together, but leave unrelated headings alone.
        // Look above a dirty row too: the write may have erased its last pad.
        let mut pending = self
            .output_buffer
            .changed_viewport_lines(self.viewport.len());
        while let Some(y) = pending.pop() {
            for top in y.saturating_sub(6)..=y {
                let bottom = (top + height(&self.viewport[top])).min(self.viewport.len());
                if bottom <= y {
                    continue;
                }
                for row in top..bottom {
                    if !self.output_buffer.changed_lines.contains(&row) {
                        self.output_buffer.update_line(row);
                        pending.push(row);
                    }
                }
            }
        }
    }

    pub(super) fn detach_sized_rows(&mut self, cols: usize, rows: usize) -> bool {
        // Do not rebuild a partial block from scrollback or revive an overwritten one.
        let mut pads = vec![false; self.viewport.len()];
        let mut found = false;
        for (y, row) in self.viewport.iter().enumerate() {
            if !row
                .columns
                .iter()
                .any(|c| c.text_size().is_some_and(|s| s.row == 0))
            {
                continue;
            }
            found = true;
            for offset in 1..height(row) {
                let Some(next) = self.viewport.get(y + offset) else {
                    return false;
                };
                if !matches_pad(&continuation(row, offset), next) {
                    return false;
                }
                pads[y + offset] = true;
            }
        }
        if !found {
            return false;
        }
        let adjust = |y: usize| y - pads.iter().take(y + 1).filter(|&&p| p).count();
        let mut index = 0;
        self.viewport.retain(|_| {
            index += 1;
            !pads[index - 1]
        });
        self.cursor.y = adjust(self.cursor.y);
        if let Some(saved) = self.saved_cursor_position.as_mut() {
            saved.y = adjust(saved.y);
        }
        for (y, row) in self.viewport.iter_mut().enumerate() {
            let mut old_x = 0;
            let mut new_x = 0;
            for cell in &mut row.columns {
                let old_width = cell.width();
                if let Some(size) = cell.text_size().filter(|s| s.row == 0) {
                    cell.set_width(size.fit(cols, rows) as u8);
                }
                old_x += old_width;
                new_x += cell.width();
            }
            if old_x != new_x {
                row.mark_widths_changed();
                if self.cursor.y == y && self.cursor.x >= old_x {
                    self.cursor.x = self.cursor.x - old_x + new_x;
                }
            }
        }
        true
    }

    pub(super) fn restore_sized_rows(&mut self, cursor: &mut usize, saved: &mut Option<usize>) {
        let mut result = VecDeque::new();
        for row in self.viewport.drain(..) {
            let y = result.len();
            let extra = height(&row) - 1;
            if *cursor > y {
                *cursor += extra;
            }
            if let Some(s) = saved.as_mut().filter(|s| **s > y) {
                *s += extra;
            }
            result.push_back(row);
            for offset in 1..=extra {
                result.push_back(continuation(&result[y], offset));
            }
        }
        self.viewport = result;
    }
}
