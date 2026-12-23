//! Kitty OSC 66. Keep the requested dimensions separate from the fitted cell width.
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub(crate) struct TextSize {
    pub scale: u8,
    pub width: u8,
    pub units: u8,
    pub n: u8,
    pub d: u8,
    pub h: u8,
    pub v: u8,
    // Zero is the anchor; subsequent rows reserve space but carry no text.
    pub row: u8,
}

impl TextSize {
    pub fn parse<'a>(meta: &[u8], bytes: &'a [u8]) -> Option<(Self, &'a str)> {
        if bytes.is_empty() || bytes.len() > 4096 || meta.len() > 128 {
            return None;
        }
        let text = std::str::from_utf8(bytes).ok()?;
        if text.chars().any(char::is_control) {
            return None;
        }
        let mut size = Self {
            scale: 1,
            ..Self::default()
        };
        for pair in std::str::from_utf8(meta)
            .ok()?
            .split(':')
            .filter(|s| !s.is_empty())
        {
            let (key, value) = pair.split_once('=')?;
            let value = value.parse::<u8>().ok()?;
            match key {
                "s" if (1..=7).contains(&value) => size.scale = value,
                "w" if value <= 7 => size.width = value,
                "n" if value <= 15 => size.n = value,
                "d" if value <= 15 => size.d = value,
                "h" if value <= 2 => size.h = value,
                "v" if value <= 2 => size.v = value,
                _ => return None,
            }
        }
        (size.n == 0 || size.n < size.d).then_some((size, text))
    }

    pub fn blocks(self, text: &str) -> impl Iterator<Item = (Self, &str)> {
        // Explicit width describes the entire payload, not each grapheme.
        let packed = self.width != 0;
        packed
            .then_some(text)
            .into_iter()
            .chain(
                text.graphemes(true)
                    .take(if packed { 0 } else { usize::MAX }),
            )
            .map(move |part| {
                let units = if packed {
                    self.width
                } else {
                    part.width().clamp(1, 7) as u8
                };
                (Self { units, ..self }, part)
            })
    }

    pub fn fit(self, cols: usize, rows: usize) -> usize {
        cols.min(rows.min(self.scale as usize) * self.units as usize)
    }

    pub fn height(self, cols: usize) -> usize {
        cols.div_ceil(self.units as usize)
    }
}
