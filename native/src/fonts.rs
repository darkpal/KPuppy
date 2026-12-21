//! Bundled fonts (Roboto, Apache License 2.0; see assets/fonts/LICENSE-Roboto.txt).
//! Embedded so the app needs no file access to draw text.

pub static REGULAR_TTF: &[u8] = include_bytes!("../assets/fonts/Roboto-Regular.ttf");
pub static MEDIUM_TTF: &[u8] = include_bytes!("../assets/fonts/Roboto-Medium.ttf");
pub static BOLD_TTF: &[u8] = include_bytes!("../assets/fonts/Roboto-Bold.ttf");
