//! Resolve the semantic colors after layout, including Markdown, diffs and
//! pointer overlays. Midnight is the renderer's original reference palette.
use ratatui::{buffer::Buffer, style::Color};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    pub scheme: Scheme,
    pub font: Font,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Scheme {
    #[default]
    Phosphor,
    Amber,
    Cobalt,
    Dusk,
    Newsprint,
    Midnight,
}
impl Scheme {
    pub const ALL: [Self; 6] = [
        Self::Phosphor,
        Self::Amber,
        Self::Cobalt,
        Self::Dusk,
        Self::Newsprint,
        Self::Midnight,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Amber => "Amber",
            Self::Phosphor => "Phosphor",
            Self::Cobalt => "Cobalt",
            Self::Dusk => "Dusk",
            Self::Newsprint => "Newsprint",
            Self::Midnight => "Midnight",
        }
    }

    // Background, bars, sidebar, selection, user message, two review bubbles,
    // text, muted, secondary, seven accents, diff +/-, modal, selection and hover.
    const fn colors(self) -> &'static [u32; 24] {
        match self {
            Self::Amber => &[
                0x18130f, 0x0e0b09, 0x241c14, 0x50351e, 0x372919, 0x27302a, 0x422b1e, 0xffe9bf,
                0xd7b98c, 0xe3c9a7, 0xffc261, 0xbade9f, 0xffd879, 0xff9478, 0xf1b88a, 0xff9080,
                0x90d9cc, 0x203326, 0x48221b, 0x9b7c57, 0xffc261, 0x18130f, 0xfff1d6, 0x67451f,
            ],
            Self::Phosphor => &[
                0x05120e, 0x030b09, 0x0a1e17, 0x124936, 0x103327, 0x102e25, 0x163b2a, 0xc4ffd6,
                0x8bcca7, 0xa7dfc0, 0x77ffae, 0x5df891, 0xe4f878, 0xadffb5, 0x71e4cd, 0xffaa76,
                0x82fbed, 0x103922, 0x422720, 0x498e68, 0x77ffae, 0x05120e, 0xe1fff0, 0x155b43,
            ],
            Self::Cobalt => &[
                0x101b61, 0x090e3c, 0x142678, 0x2245ac, 0x1e327e, 0x10395b, 0x203b86, 0xf6f5ff,
                0xb5c9ff, 0xd6deff, 0x83f6ff, 0x7fffb8, 0xffe574, 0xffafcc, 0xc7baff, 0xff998d,
                0x93fbff, 0x0a474f, 0x542953, 0x6875aa, 0x83f6ff, 0x090e3c, 0xffffff, 0x274bbd,
            ],
            Self::Dusk => &[
                0x1a1725, 0x100f19, 0x262234, 0x473753, 0x372d48, 0x22373c, 0x412d44, 0xf6ebee,
                0xc7b9d4, 0xe0ccdb, 0xffb38e, 0x85e4c4, 0xffda8b, 0xff95b6, 0xcaafff, 0xff908e,
                0x85dcf7, 0x183a38, 0x502637, 0x897a9f, 0xffb38e, 0x1a1725, 0xfbf7ff, 0x643e54,
            ],
            Self::Newsprint => &[
                0xf2eddf, 0xe4decd, 0xe9e4d6, 0xcdcfbd, 0xe0e5d9, 0xd4e3d5, 0xe8d8c9, 0x252721,
                0x50574f, 0x444c46, 0x104f66, 0x00634b, 0x884510, 0x943041, 0x604080, 0xa83020,
                0x035a66, 0xd6e8d0, 0xf3d6c9, 0x787970, 0x104f66, 0xf2eddf, 0xfaf6ee, 0x1b596b,
            ],
            Self::Midnight => &[
                0x11171f, 0x0c121a, 0x18212c, 0x243d52, 0x1b3149, 0x183537, 0x202d40, 0xeff5fc,
                0xafc1d3, 0xc2c8d3, 0x84ccff, 0x84e9b9, 0xffd377, 0xff97c0, 0xcdb2ff, 0xff9891,
                0x67dfe2, 0x102e2a, 0x381e2a, 0x56697a, 0x91d0fb, 0x0a1928, 0xbde8ff, 0x224867,
            ],
        }
    }
    pub fn background(self) -> u32 {
        self.colors()[0]
    }
    pub fn foreground(self) -> u32 {
        self.colors()[7]
    }
    pub fn accent(self) -> u32 {
        self.colors()[10]
    }
    pub fn selection(self) -> u32 {
        self.colors()[3]
    }
    pub fn paint(self, buffer: &mut Buffer) {
        if self == Self::Midnight {
            return;
        }
        let palette = self.colors();
        for cell in &mut buffer.content {
            cell.fg = map_color(cell.fg, palette);
            cell.bg = map_color(cell.bg, palette);
        }
    }
}
#[inline]
fn map_color(color: Color, palette: &[u32; 24]) -> Color {
    let Color::Rgb(r, g, b) = color else {
        return color;
    };
    let index = match u32::from_be_bytes([0, r, g, b]) {
        0x11171f => 0,
        0x0c121a => 1,
        0x18212c => 2,
        0x243d52 => 3,
        0x1b3149 => 4,
        0x183537 => 5,
        0x202d40 => 6,
        0xeff5fc => 7,
        0xafc1d3 => 8,
        0xc2c8d3 => 9,
        0x84ccff => 10,
        0x84e9b9 => 11,
        0xffd377 => 12,
        0xff97c0 => 13,
        0xcdb2ff => 14,
        0xff9891 => 15,
        0x67dfe2 => 16,
        0x102e2a => 17,
        0x381e2a => 18,
        0x56697a => 19,
        0x91d0fb => 20,
        0x0a1928 => 21,
        0xbde8ff => 22,
        0x224867 => 23,
        _ => return color,
    };
    let [_, r, g, b] = palette[index].to_be_bytes();
    Color::Rgb(r, g, b)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Font {
    #[default]
    DepartureMono,
    IbmPlexMono,
    Vt323,
    JetBrainsMono,
    SpaceMono,
    FiraMono,
}
impl Font {
    pub const ALL: [Self; 6] = [
        Self::DepartureMono,
        Self::IbmPlexMono,
        Self::Vt323,
        Self::JetBrainsMono,
        Self::SpaceMono,
        Self::FiraMono,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::DepartureMono => "Departure Mono",
            Self::IbmPlexMono => "IBM Plex Mono",
            Self::Vt323 => "VT323",
            Self::JetBrainsMono => "JetBrains Mono",
            Self::SpaceMono => "Space Mono",
            Self::FiraMono => "Fira Mono",
        }
    }
}

pub const COLOR_ROW: usize = 4;
pub const FONT_ROW: usize = 5;
impl Appearance {
    pub fn change(&mut self, row: usize, key: &str) -> bool {
        fn choose<T: Copy + Eq>(list: &[T], current: &mut T, key: &str) -> bool {
            let i = list.iter().position(|x| x == current).unwrap_or(0);
            let next = match key {
                "Left" => (i + list.len() - 1) % list.len(),
                "Right" | "Enter" => (i + 1) % list.len(),
                "1" | "2" | "3" | "4" | "5" | "6" => usize::from(key.as_bytes()[0] - b'1'),
                _ => return false,
            };
            *current = list[next];
            true
        }
        match row {
            COLOR_ROW => choose(&Scheme::ALL, &mut self.scheme, key),
            FONT_ROW => choose(&Font::ALL, &mut self.font, key),
            _ => false,
        }
    }
}
