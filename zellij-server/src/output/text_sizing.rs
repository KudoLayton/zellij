use super::*;
use crate::panes::text_sizing::TextSize;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

// Expand the fallback to ordinary cells. A packed field may contain more text
// than fits at normal size; never let it overwrite a neighbouring pane.
fn fallback(cells: &mut Vec<TerminalCharacter>, cell: &TerminalCharacter, show: bool) {
    let mut remaining = cell.width();
    if show {
        for part in cell.text().graphemes(true) {
            let width = part.width().max(1);
            if width > remaining {
                break;
            }
            if let Some(glyph) = TerminalCharacter::from_cluster(part, width, cell.styles.clone()) {
                cells.push(glyph);
                remaining -= width;
            }
        }
    }
    cells.extend(
        (0..remaining).map(|_| TerminalCharacter::new_singlewidth_styled(' ', cell.styles.clone())),
    );
}

// kterm uses empty cells below short glyphs to decide whether it can align
// them with a taller neighbour. Literal spaces from row padding look like
// occupied cells. Restore only unstyled gaps on sized rows, before
// painting any anchors. ECH is bounded to this chunk, unlike erase-to-EOL.
fn clear_padding(chunk: &CharacterChunk, bounds: Option<Size>, out: &mut String) -> Result<()> {
    if chunk.pane_default_bg.is_some()
        || !chunk.selection_and_colors().is_empty()
        || bounds.is_some_and(|b| chunk.y >= b.rows)
    {
        return Ok(());
    }
    let limit = bounds.map_or(usize::MAX, |b| b.cols);
    let mut x = chunk.x;
    let mut start = x;
    for cell in &chunk.terminal_characters {
        if x >= limit {
            break;
        }
        if *cell != EMPTY_TERMINAL_CHARACTER {
            if x > start {
                vte_goto_instruction(start, chunk.y, out)?;
                write!(out, "\x1b[{}X", x - start)?;
            }
            start = x + cell.width();
        }
        x += cell.width();
    }
    if x > start {
        vte_goto_instruction(start, chunk.y, out)?;
        write!(out, "\x1b[{}X", x - start)?;
    }
    Ok(())
}

// Run after clipping. Paint the reserved background first, then the sized
// anchors last so repainting a lower row cannot erase the top of a glyph.
pub(super) fn prepare(
    chunks: &mut [CharacterChunk],
    enabled: bool,
    bounds: Option<Size>,
    styled_underlines: bool,
    links: Option<&std::cell::Ref<LinkHandler>>,
    osc8: bool,
) -> Result<String> {
    if !crate::panes::cluster_table::has_sized_cells() {
        return Ok(String::new());
    }
    let mut overlay = String::new();
    let mut pads = HashSet::new();
    if enabled {
        for chunk in chunks.iter() {
            let mut x = chunk.x;
            let mut has_sizing = false;
            for cell in &chunk.terminal_characters {
                if let Some(size) = cell.text_size() {
                    has_sizing = true;
                    if size.row != 0 {
                        pads.insert((x, chunk.y, cell.width(), size));
                    }
                }
                x += cell.width();
            }
            if has_sizing {
                clear_padding(chunk, bounds, &mut overlay)?;
            }
        }
    }
    for chunk in chunks {
        if !chunk
            .terminal_characters
            .iter()
            .any(|c| c.text_size().is_some())
        {
            continue;
        }
        let mut x = chunk.x;
        let y = chunk.y;
        let mut cells = Vec::with_capacity(chunk.terminal_characters.len());
        for cell in std::mem::take(&mut chunk.terminal_characters) {
            let width = cell.width();
            if let Some(size) = cell.text_size() {
                let rows = size.height(width);
                // The host sees the whole terminal, not the pane. Never let it
                // expand a clipped block to the original width across a border.
                let fitted = width != rows * usize::from(size.units);
                let visible = enabled
                    && size.row == 0
                    && (!fitted || width <= 7)
                    && bounds.is_none_or(|b| x + width <= b.cols && y + rows <= b.rows)
                    && (1..rows).all(|r| {
                        pads.contains(&(
                            x,
                            y + r,
                            width,
                            TextSize {
                                row: r as u8,
                                ..size
                            },
                        ))
                    });
                fallback(&mut cells, &cell, !visible && size.row == 0);
                if visible {
                    vte_goto_instruction(x, y, &mut overlay)?;
                    let styles = chunk.display_styles(*cell.styles, x);
                    write_changed_styles(
                        &mut DEFAULT_STYLES.enable_styled_underlines(styled_underlines),
                        styles,
                        links,
                        osc8,
                        &mut overlay,
                    )?;
                    let (scale, units) = if fitted {
                        (1, width as u8)
                    } else {
                        (rows, size.width)
                    };
                    write!(overlay, "\x1b]66;s={scale}")?;
                    for (key, value) in [
                        ('w', units),
                        ('n', size.n),
                        ('d', size.d),
                        ('h', size.h),
                        ('v', size.v),
                    ] {
                        if value != 0 {
                            write!(overlay, ":{key}={value}")?;
                        }
                    }
                    overlay.push(';');
                    cell.push_text_to(&mut overlay);
                    overlay.push_str("\x1b\\");
                    if osc8 && styles.link_anchor.is_some() {
                        overlay.push_str("\x1b]8;;\x1b\\");
                    }
                }
            } else {
                cells.push(cell);
            }
            x += width;
        }
        chunk.terminal_characters = cells;
    }
    Ok(overlay)
}
