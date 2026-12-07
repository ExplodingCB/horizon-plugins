//! Formatted chat/title/action-bar text helpers.

use horizon_plugin_abi::{AbiText, StrSlice, NO_COLOR};

/// Standard Minecraft RGB color constants.
pub struct Color;

impl Color {
    pub const BLACK: u32 = 0x000000;
    pub const DARK_BLUE: u32 = 0x0000AA;
    pub const DARK_GREEN: u32 = 0x00AA00;
    pub const DARK_AQUA: u32 = 0x00AAAA;
    pub const DARK_RED: u32 = 0xAA0000;
    pub const DARK_PURPLE: u32 = 0xAA00AA;
    pub const GOLD: u32 = 0xFFAA00;
    pub const GRAY: u32 = 0xAAAAAA;
    pub const DARK_GRAY: u32 = 0x555555;
    pub const BLUE: u32 = 0x5555FF;
    pub const GREEN: u32 = 0x55FF55;
    pub const AQUA: u32 = 0x55FFFF;
    pub const RED: u32 = 0xFF5555;
    pub const LIGHT_PURPLE: u32 = 0xFF55FF;
    pub const YELLOW: u32 = 0xFFFF55;
    pub const WHITE: u32 = 0xFFFFFF;
}

/// Owned formatted text value sent to players or broadcast to the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    pub content: String,
    pub color: Option<u32>,
    pub bold: bool,
    pub italic: bool,
}

impl Text {
    pub fn plain(s: impl Into<String>) -> Self {
        Self {
            content: s.into(),
            color: None,
            bold: false,
            italic: false,
        }
    }

    pub fn colored(s: impl Into<String>, rgb: u32) -> Self {
        Self {
            content: s.into(),
            color: Some(rgb & 0x00FF_FFFF),
            bold: false,
            italic: false,
        }
    }

    pub fn color(mut self, rgb: u32) -> Self {
        self.color = Some(rgb & 0x00FF_FFFF);
        self
    }

    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    pub fn italic(mut self) -> Self {
        self.italic = true;
        self
    }

    pub(crate) fn as_abi(&self) -> AbiText {
        AbiText {
            text: StrSlice::from_str(&self.content),
            color: self.color.unwrap_or(NO_COLOR),
            bold: self.bold,
            italic: self.italic,
        }
    }
}

impl From<&str> for Text {
    fn from(s: &str) -> Self {
        Self::plain(s)
    }
}

impl From<String> for Text {
    fn from(s: String) -> Self {
        Self::plain(s)
    }
}
