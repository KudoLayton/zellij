//! Local text/uri-list subset of Kitty OSC 72. Never pass arbitrary OSCs through.
use zellij_utils::data::ClientId;

pub(crate) const MIME: &str = "text/uri-list";
pub(crate) const LIMIT: usize = 1 << 20;

pub(crate) fn field<'a>(meta: &'a str, key: &str) -> Option<&'a str> {
    meta.split(':')
        .filter_map(|s| s.split_once('='))
        .find(|(k, _)| *k == key)
        .map(|(_, v)| v)
}

pub(crate) fn packet<'a>(meta: &'a [u8], data: &'a [u8]) -> Option<(&'a str, &'a str)> {
    if meta.len() > 256
        || data.len() > 4096
        || !meta.iter().all(u8::is_ascii_graphic)
        || !data.iter().all(|b| b.is_ascii_graphic() || *b == b' ')
    {
        return None;
    }
    Some((
        std::str::from_utf8(meta).ok()?,
        std::str::from_utf8(data).ok()?,
    ))
}

pub(crate) fn base64(data: &str) -> bool {
    data.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Registration {
    pub drag: bool,
    pub drop: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Gesture {
    Drag,
    Hover(u16, u16),
    Dropped,
    Reading,
}

#[derive(Default, Clone)]
pub struct PaneState {
    pub(crate) enabled: Registration,
    pub(crate) owner: Option<ClientId>,
    pub(crate) gesture: Option<Gesture>,
    pub(crate) replies: String,
    pub(crate) transferred: usize,
    pub(crate) accepted: bool,
}

impl PaneState {
    pub(crate) fn cancel(&mut self) {
        *self = Self {
            enabled: self.enabled,
            ..Default::default()
        };
    }

    pub(crate) fn application(&mut self, meta: &[u8], data: &[u8]) {
        let Some((meta, data)) = packet(meta, data) else {
            return;
        };
        let x = field(meta, "x");
        let kind = field(meta, "t");
        match kind {
            Some("o") if x.is_some() => {
                self.enabled.drag = x == Some("1") && data.is_empty();
                if self.gesture == Some(Gesture::Drag) {
                    self.cancel();
                }
                return;
            },
            Some("a" | "A") => {
                self.enabled.drop = kind == Some("a")
                    && x.is_none()
                    && (data.is_empty() || data.split_ascii_whitespace().any(|m| m == MIME));
                if self.gesture != Some(Gesture::Drag) {
                    self.cancel();
                }
                return;
            },
            _ => {},
        }
        match (&self.gesture, kind) {
            (Some(Gesture::Drag), Some("o"))
                if data == MIME && matches!(field(meta, "o"), Some("1" | "2" | "3")) => {},
            (Some(Gesture::Drag), Some("p") | None)
                if (x == Some("0") || kind.is_none()) && base64(data) =>
            {
                self.transferred += data.len();
            },
            (Some(Gesture::Drag), Some("P")) if x == Some("-1") && data.is_empty() => {},
            (Some(Gesture::Hover(..)), Some("m")) if data.is_empty() || data == MIME => {
                self.accepted = field(meta, "o") == Some("1");
            },
            (Some(Gesture::Dropped), Some("r")) if x == Some("1") => {
                self.gesture = Some(Gesture::Reading);
            },
            _ => return,
        }
        if self.transferred > LIMIT || self.replies.len() > LIMIT + 65536 {
            self.cancel();
            return;
        }
        self.replies.push_str("\x1b]72;");
        self.replies.push_str(meta);
        self.replies.push(';');
        self.replies.push_str(data);
        self.replies.push_str("\x1b\\");
    }
}
