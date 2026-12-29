use super::{enabled, prepare};
use std::borrow::Cow;

const HIDE: &str = "\x1b[?25l";
const SHOW: &str = "\x1b[?25h";
const FLUSH: &str = "\x1b]1337;\x1b\\";
const TITLE: &str = concat!(
    "\x1b[2;2H\x1b[m\x1b]66;s=2:w=3:n=5:d=8:v=2;### \x1b\\",
    "\x1b[2;8H\x1b[m\x1b]66;s=2:w=7:n=5:d=8:v=2;현재 의심되\x1b\\",
    "\x1b[2;22H\x1b[m\x1b]66;s=2:w=5:n=5:d=8:v=2;는 경로\x1b\\",
);

#[test]
fn only_an_interactive_ssh_console_needs_the_workaround() {
    for key in ["SSH_CONNECTION", "SSH_CLIENT", "SSH_TTY"] {
        let ssh = |name: &str| (name == key).then(|| "set".to_owned());
        assert!(enabled(true, ssh));
        assert!(!enabled(false, ssh));
    }
    assert!(!enabled(true, |_| None));
    assert!(!enabled(true, |_| Some(String::new())));
    let frame = format!("{HIDE}{TITLE}{SHOW}\x1b[4;3H");
    assert!(matches!(prepare(&frame, false), Cow::Borrowed(s) if s == frame));
}

#[test]
fn full_width_scroll_commits_every_title_position_before_its_payload() {
    // 106 x 29, with a full-width repaint near the IME cursor. Without the
    // barriers conhost streams three adjacent packets below row 25.
    let body = format!(
        "{HIDE}\x1b[2;1H{:106}\x1b[4;1HBODY\x1b[25;1HZ{:105}",
        "", ""
    );
    let frame = format!("{body}{TITLE}{HIDE}\x1b[25;1H");
    let output = prepare(&frame, true);
    let mut rest = output.strip_prefix(&body).unwrap();
    for (col, text) in [(2, "### "), (8, "현재 의심되"), (22, "는 경로")] {
        let (before, after) = rest.split_once("\x1b]66;").unwrap();
        assert!(before.ends_with(&format!("\x1b[2;{col}H\x1b[m{FLUSH}")));
        if col == 2 {
            assert!(before.contains(SHOW));
        }
        // A cursor move on the same row is otherwise compressed to CUF,
        // relative to a cursor which OSC 66 advanced only on the far end.
        assert!(before.matches(FLUSH).count() >= 2);
        let (payload, tail) = after.split_once("\x1b\\").unwrap();
        assert!(payload.ends_with(&format!(";{text}")));
        rest = tail;
    }
    assert!(rest.ends_with(&format!("\x1b[25;1H{FLUSH}{HIDE}")));
    assert_eq!(output.matches("\x1b]66;").count(), 3);
}

#[test]
fn styled_link_and_visible_cursor_on_the_same_row_survive() {
    let style = "\x1b[m\x1b[1;38;2;1;2;3m\x1b[4:3m\x1b]8;id=7;https://example.org\x1b\\";
    let glyph = "\x1b]66;s=1:w=2;한\x1b\\\x1b]8;;\x1b\\";
    let frame = format!("{HIDE}\x1b[1;1H{style}{glyph}{SHOW}\x1b[1;3H\x1b[m\x1b[2 q");
    let output = prepare(&frame, true);
    assert!(output.contains(&format!("\x1b[1;1H{style}{FLUSH}{glyph}")));
    assert!(output.ends_with(&format!("\x1b[1;3H{FLUSH}{SHOW}\x1b[m\x1b[2 q")));
}

#[test]
fn hidden_cursor_without_a_position_stays_hidden_even_with_image_sideband() {
    let image = "\x1b[s\x1b[9;1H\x1b_Ga=p,i=1;\x1b\\\x1b[u";
    for suffix in ["", HIDE] {
        let frame = format!("{HIDE}{TITLE}{image}{suffix}");
        let output = prepare(&frame, true);
        assert!(output.contains(FLUSH));
        assert!(output.contains(image));
        assert!(output.rfind(HIDE).unwrap() > output.rfind(SHOW).unwrap());
    }
}

#[test]
fn consecutive_overlays_do_not_consume_each_others_first_position() {
    // Visibility can be followed directly by another anchor, not an IME move.
    let frame = format!("{HIDE}{TITLE}{HIDE}{TITLE}{SHOW}\x1b[19;8H");
    let output = prepare(&frame, true);
    assert_eq!(output.matches(&format!("{FLUSH}\x1b]66;")).count(), 6);
    assert!(output.ends_with(&format!("\x1b[1;1H{FLUSH}\x1b[19;8H{FLUSH}{SHOW}")));
}

#[test]
fn ordinary_frames_and_non_overlay_strings_are_borrowed_verbatim() {
    for frame in [
        "\x1b[?25l\x1b[2;1H\x1b[mBODY\x1b[?25h\x1b[3;1H",
        "\x1b]66;s=2;no anchor\x1b\\",
        "\x1b[2;2H\x1b[mtext\x1b]66;s=2;not an overlay\x1b\\",
        "\x1b[2;2H\x1b[m\x1b]66;s=2;incomplete",
        "\x1b_G\x1b[2;2H\x1b[m\x1b]66;s=2;embedded\x1b\\",
        "\x1bPq\x1b[2;2H\x1b[m\x1b]66;s=2;embedded\x1b\\",
        "\x1b]0;\x1b[2;2H\x1b[m\x1b]66;s=2;embedded\x1b\\",
    ] {
        assert!(matches!(prepare(frame, true), Cow::Borrowed(s) if s == frame));
    }
}
