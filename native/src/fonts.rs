//! Bundled fonts: Fira Sans and Fira Sans Condensed (SIL Open Font License,
//! see assets/fonts/LICENSE-FiraSans.txt), cut down to Latin, Greek and
//! Cyrillic by scripts/cut-fonts.py, with their kerning. Embedded so the app
//! needs no file access to draw text. The digits of equal width sit at
//! U+E000..U+E009 (see text::even_digits).

pub static ALL: [&[u8]; 5] = [
    include_bytes!("../assets/fonts/FiraSans-Regular.ttf"),
    include_bytes!("../assets/fonts/FiraSans-Medium.ttf"),
    include_bytes!("../assets/fonts/FiraSans-SemiBold.ttf"),
    include_bytes!("../assets/fonts/FiraSansCondensed-Medium.ttf"),
    include_bytes!("../assets/fonts/FiraSansCondensed-SemiBold.ttf"),
];
