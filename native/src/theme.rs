//! The interface's colours, one set for every screen (the owner chose
//! «variant A» on 21 Dec 2026): red only for the focus and the main action,
//! one green for what was watched and for links, amber for what is new,
//! five greys. The web app's patchwork of greys, greens and reds maps onto
//! these.

use crate::gfx::Color;

// Greys, darkest first.
/// The screens' background.
pub const BG: Color = Color::rgb(0x111113);
/// Cards, the side menu, panels and dialogs.
pub const SURFACE: Color = Color::rgb(0x1c1c20);
/// Buttons, fields, chips and lists on a surface.
pub const RAISED: Color = Color::rgb(0x26262b);
/// The same under the pointer.
pub const RAISED_HI: Color = Color::rgb(0x303036);
/// Separators and frames.
pub const LINE: Color = Color::rgb(0x2e2e34);

// Text.
pub const TEXT: Color = Color::rgb(0xffffff);
/// Plots, values: long text a little softer than titles.
pub const TEXT_BODY: Color = Color::rgb(0xe4e4e9);
/// Secondary lines.
pub const TEXT_2: Color = Color::rgb(0xb8b8c0);
/// Labels, hints, numbers.
pub const TEXT_3: Color = Color::rgb(0x85858e);

// Red: the focus and the main action only.
pub const ACCENT: Color = Color::rgb(0xe50914);
/// A focused field's or chip's background.
pub const ACCENT_SOFT: Color = Color([229, 9, 20, 46]);
/// A filter that is set, on a dark background.
pub const ACCENT_TEXT: Color = Color::rgb(0xff8a92);
/// A focused field's label.
pub const ACCENT_LABEL: Color = Color::rgb(0xffb3b8);

// Green: watched, in use, links to people and «Full information».
pub const POSITIVE: Color = Color::rgb(0x4fcf87);
/// The same, focused or under the pointer.
pub const POSITIVE_HI: Color = Color::rgb(0x8fe3b2);
/// A green tint behind green text.
pub const POSITIVE_SOFT: Color = Color([79, 207, 135, 41]);
/// The frame of a green pill.
pub const POSITIVE_LINE: Color = Color([79, 207, 135, 133]);
/// The inside of a green pill.
pub const POSITIVE_DARK: Color = Color([4, 20, 12, 230]);

// Amber: what is new (episodes since the last watch).
pub const ATTENTION: Color = Color::rgb(0xf5b301);
/// Text on amber.
pub const ON_ATTENTION: Color = Color::rgb(0x3a2a00);

// The remote's colour keys, a little calmer than the plastic.
pub const KEY_RED: Color = Color::rgb(0xc9463f);
pub const KEY_GREEN: Color = Color::rgb(0x3c9150);
pub const KEY_YELLOW: Color = Color::rgb(0xd6a42a);
pub const KEY_BLUE: Color = Color::rgb(0x2d73c2);

// Rating marks keep their brands' colours.
pub const KINOPOISK: Color = Color::rgb(0xff6600);
pub const IMDB: Color = Color::rgb(0xf5c518);

/// Errors.
pub const ERROR: Color = Color::rgb(0xff6b6b);
