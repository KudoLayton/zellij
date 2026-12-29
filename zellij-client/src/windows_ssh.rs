//! Windows OpenSSH's system conhost forwards OSC 66 but does not model its
//! cursor advance. It can drop a hidden cursor's moves altogether, leaving the
//! entire overlay at the end of the last repainted line on the SSH client.
use regex::Regex;
use std::borrow::Cow;
use std::sync::LazyLock;

const SHOW: &str = "\x1b[?25h";
const HIDE: &str = "\x1b[?25l";
// An empty iTerm2 OSC has no command or payload. Conhost flushes pending
// screen and visible cursor updates before passing it through to the host.
const FLUSH: &str = "\x1b]1337;\x1b\\";

pub(super) fn enabled(terminal: bool, env: impl Fn(&str) -> Option<String>) -> bool {
    terminal
        && ["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"]
            .iter()
            .any(|key| env(key).is_some_and(|value| !value.is_empty()))
}

// Use an intermediate row at least two lines away. Otherwise conhost can
// substitute a relative CUF or LF for CUP, relative to a cursor that only the
// receiving terminal advanced. No cells are written at the intermediate row.
fn commit_position(out: &mut String, row: &str, position: &str) {
    out.push_str(match row {
        "1" | "2" => "\x1b[4;1H",
        _ => "\x1b[1;1H",
    });
    out.push_str(FLUSH);
    out.push_str(position);
    out.push_str(FLUSH);
}

pub(super) fn prepare(frame: &str, enabled: bool) -> Cow<'_, str> {
    if !enabled || !frame.contains("\x1b]66;") {
        return Cow::Borrowed(frame);
    }

    // Match only server-generated text_sizing::prepare anchors (CUP, reset,
    // optional styles/link, complete OSC 66) and the tab's final cursor update.
    // Consume other control strings whole, never matching inside graphics,
    // titles or a hyperlink. Leave the rest of the render frame untouched.
    static TOKENS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"(?P<initial>\x1b\[\?25[hl])?",
            r"(?P<anchor>\x1b\[(?P<row>[0-9]+);[0-9]+H\x1b\[m",
            r"(?:\x1b\[[0-9;:]*m)*(?:\x1b\]8;[^\x07\x1b]*\x1b\\)?)",
            r"\x1b\]66;s=[0-9]+[a-z0-9:=]*;[^\x07\x1b]*\x1b\\",
            r"|(?P<visibility>\x1b\[\?25[hl])(?P<cursor>\x1b\[(?P<y>[0-9]+);[0-9]+H)?",
            r"|(?s:\x1b\].*?(?:\x07|\x1b\\|\z)|\x1b[PX^_].*?(?:\x1b\\|\z))",
        ))
        .unwrap()
    });

    let mut out = String::new();
    let mut copied = 0;
    let mut overlay = false;
    let mut hidden = false;
    for token in TOKENS.captures_iter(frame) {
        if let Some(anchor) = token.name("anchor") {
            if let Some(initial) = token.name("initial") {
                hidden = initial.as_str() == HIDE;
                overlay = false;
            }
            out.push_str(&frame[copied..anchor.start()]);
            if !overlay {
                out.push_str(SHOW);
                overlay = true;
            }
            commit_position(&mut out, &token["row"], anchor.as_str());
            copied = anchor.end(); // copy the original OSC 66 verbatim
        } else if let Some(visibility) = token.name("visibility") {
            hidden = visibility.as_str() == HIDE;
            if overlay {
                // Commit the IME position while visible, even for a hidden cursor.
                if let Some(cursor) = token.name("cursor") {
                    out.push_str(&frame[copied..visibility.start()]);
                    commit_position(&mut out, &token["y"], cursor.as_str());
                    out.push_str(visibility.as_str());
                    copied = cursor.end();
                }
                overlay = false;
            }
        }
    }
    if copied == 0 {
        return Cow::Borrowed(frame);
    }
    out.push_str(&frame[copied..]);
    if overlay && hidden {
        out.push_str(HIDE);
    }
    Cow::Owned(out)
}

#[cfg(test)]
mod tests;
