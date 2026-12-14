//! OSC 72 gestures belong to one host and one visible pane, not keyboard focus.
use super::{ClientId, PaneId, Result, Screen, SizeInPixels};
use crate::panes::dnd::{base64, field, packet, Gesture, Registration, LIMIT, MIME};
use crate::tab::MouseHandler;
use zellij_utils::position::Position;

#[derive(Default)]
pub(super) struct ClientState {
    enabled: Registration,
    target: Option<(usize, PaneId)>,
}

fn relative(
    meta: &str,
    x: u16,
    y: u16,
    left: usize,
    top: usize,
    size: Option<SizeInPixels>,
) -> String {
    let size = size.unwrap_or_default();
    let mut coords = format!("x={}:y={}", x as usize - left, y as usize - top);
    for (key, offset, scale) in [("X", left, size.width), ("Y", top, size.height)] {
        if let Some(pixel) = field(meta, key).and_then(|p| p.parse::<usize>().ok()) {
            if offset == 0 || scale > 0 {
                coords.push_str(&format!(
                    ":{key}={}",
                    pixel.saturating_sub(offset.saturating_mul(scale))
                ));
            }
        }
    }
    coords
}

impl Screen {
    pub(super) fn cancel_dnd(&mut self, client: ClientId) {
        let Some((index, id)) = self.dnd.get_mut(&client).and_then(|s| s.target.take()) else {
            return;
        };
        let Some(tab) = self.tabs.get_mut(&index) else {
            return;
        };
        let Some(state) = tab.get_pane_with_id_mut(id).and_then(|p| p.dnd()) else {
            return;
        };
        if state.owner == Some(client) {
            let leave = matches!(state.gesture, Some(Gesture::Hover(..)));
            state.cancel();
            if leave {
                let _ = tab.write_to_pane_id_without_preprocessing(
                    b"\x1b]72;t=m:x=-1:y=-1\x1b\\".to_vec(),
                    id,
                );
            }
        }
    }

    // Register only on transitions: re-registering during a render cancels kterm's gesture.
    pub(super) fn sync_visible_panes(&mut self, output: &mut super::Output) {
        let mut cancelled = vec![];
        for (&client, &index) in &self.active_tab_ids {
            if self.watcher_clients.contains_key(&client) {
                continue;
            }
            let Some(tab) = self.tabs.get_mut(&index) else {
                continue;
            };
            let host = self.dnd.entry(client).or_default();
            let mut enabled = Registration::default();
            let mut valid = false;
            let visible = tab.kitty_visible_pane_ids();
            // kterm consumes left-button motion while drag offers are enabled.
            // Don't steal selection from a focused shell in another pane.
            let focused = tab.get_active_pane_id(client);
            let blocked = tab.has_focused_popup_for_client(client);
            for &id in &visible {
                if blocked {
                    break;
                }
                let Some(pane) = tab.get_pane_with_id_mut(id) else {
                    continue;
                };
                if pane.is_scrolled() {
                    continue;
                }
                let Some(state) = pane.dnd() else { continue };
                enabled.drag |= state.enabled.drag && focused == Some(id);
                enabled.drop |= state.enabled.drop;
                if host.target == Some((index, id))
                    && state.owner == Some(client)
                    && (state.gesture != Some(Gesture::Drag) || focused == Some(id))
                {
                    valid = true;
                    if !state.replies.is_empty() {
                        self.pending_client_vte_instructions
                            .entry(client)
                            .or_default()
                            .push(std::mem::take(&mut state.replies));
                    }
                }
            }
            if enabled.drag != host.enabled.drag {
                let x = if enabled.drag { 1 } else { 2 };
                self.pending_client_vte_instructions
                    .entry(client)
                    .or_default()
                    .push(format!("\x1b]72;t=o:x={x}\x1b\\"));
            }
            if enabled.drop != host.enabled.drop {
                let request = if enabled.drop {
                    "t=a;text/uri-list"
                } else {
                    "t=A"
                };
                self.pending_client_vte_instructions
                    .entry(client)
                    .or_default()
                    .push(format!("\x1b]72;{request}\x1b\\"));
            }
            host.enabled = enabled;
            if !valid && host.target.is_some() {
                cancelled.push(client);
            }
            output.set_kitty_visible_panes(client, visible);
        }
        for client in cancelled {
            self.cancel_dnd(client);
        }
    }

    pub(super) fn handle_dnd(&mut self, client: ClientId, bytes: &[u8]) -> Result<()> {
        let mut parts = bytes.splitn(2, |b| *b == b';');
        let Some((meta, data)) = packet(
            parts.next().unwrap_or_default(),
            parts.next().unwrap_or_default(),
        ) else {
            return Ok(());
        };
        let Some(kind) = field(meta, "t") else {
            return Ok(());
        };
        let Some(&index) = self.active_tab_ids.get(&client) else {
            return Ok(());
        };
        if self.watcher_clients.contains_key(&client)
            || self
                .get_active_tab(client)?
                .has_focused_popup_for_client(client)
        {
            return Ok(());
        }
        let target = self.dnd.get(&client).and_then(|s| s.target);
        let size = *self.character_cell_size.borrow();
        let done;
        let (id, body) = if matches!(kind, "m" | "M" | "o") {
            done = false;
            let x = field(meta, "x").and_then(|x| x.parse::<u16>().ok());
            let y = field(meta, "y").and_then(|y| y.parse::<u16>().ok());
            let (Some(x), Some(y)) = (x, y) else {
                if kind == "m" {
                    self.cancel_dnd(client);
                }
                return Ok(());
            };
            if kind != "o" && (field(meta, "o") != Some("1") || data != MIME) {
                return Ok(());
            }
            let point = Position::new(y.into(), x);
            let Some(tab) = self.tabs.get_mut(&index) else {
                return Ok(());
            };
            let focused = tab.get_active_pane_id(client);
            let hit = MouseHandler::get_pane_at(tab, &point, false)?.and_then(|pane| {
                if pane.is_scrolled() {
                    return None;
                }
                let left = pane.get_content_x();
                let top = pane.get_content_y();
                if !(left..left + pane.get_content_columns()).contains(&(x as usize))
                    || !(top..top + pane.get_content_rows()).contains(&(y as usize))
                {
                    return None;
                }
                let enabled = pane.dnd()?.enabled;
                let accepts = if kind == "o" {
                    enabled.drag && focused == Some(pane.pid())
                } else {
                    enabled.drop
                };
                accepts.then_some((pane.pid(), left, top))
            });
            let Some((id, left, top)) = hit else {
                self.cancel_dnd(client);
                return Ok(());
            };
            if target != Some((index, id)) || kind == "o" {
                self.cancel_dnd(client);
                if kind == "M" {
                    return Ok(());
                }
            }
            let tab = self.get_active_tab_mut(client)?;
            let Some(state) = tab.get_pane_with_id_mut(id).and_then(|p| p.dnd()) else {
                return Ok(());
            };
            if state.owner.is_some_and(|owner| owner != client) {
                return Ok(());
            }
            let gesture = match kind {
                "o" => Gesture::Drag,
                "m" => Gesture::Hover(x, y),
                "M" if state.accepted && state.gesture == Some(Gesture::Hover(x, y)) => {
                    Gesture::Dropped
                },
                _ => return Ok(()),
            };
            state.cancel();
            state.owner = Some(client);
            state.gesture = Some(gesture);
            self.dnd.entry(client).or_default().target = Some((index, id));
            let coords = relative(meta, x, y, left, top, size);
            let suffix = if kind == "o" {
                ""
            } else {
                ":o=1;text/uri-list"
            };
            (id, format!("t={kind}:{coords}{suffix}"))
        } else {
            let Some((tab_index, id)) = target else {
                return Ok(());
            };
            if tab_index != index {
                self.cancel_dnd(client);
                return Ok(());
            }
            let tab = self.get_active_tab_mut(client)?;
            if !tab.kitty_visible_pane_ids().contains(&id) {
                return Ok(());
            }
            let Some(state) = tab.get_pane_with_id_mut(id).and_then(|p| p.dnd()) else {
                return Ok(());
            };
            if state.owner != Some(client) {
                return Ok(());
            }
            match (&state.gesture, kind) {
                (Some(Gesture::Drag), "E") => done = data != "OK",
                (Some(Gesture::Drag), "e") => done = field(meta, "x") == Some("4"),
                (Some(Gesture::Reading), "r") if field(meta, "x") == Some("1") && base64(data) => {
                    state.transferred += data.len();
                    if state.transferred > LIMIT {
                        self.cancel_dnd(client);
                        return Ok(());
                    }
                    done = field(meta, "m") != Some("1");
                },
                (Some(Gesture::Reading), "R") => done = true,
                _ => return Ok(()),
            }
            // Preserve the original chunk boundaries and optional payload separator.
            (id, String::from_utf8_lossy(bytes).into_owned())
        };
        self.get_active_tab_mut(client)?
            .write_to_pane_id_without_preprocessing(
                format!("\x1b]72;{body}\x1b\\").into_bytes(),
                id,
            )?;
        if done {
            self.cancel_dnd(client);
        }
        Ok(())
    }
}
