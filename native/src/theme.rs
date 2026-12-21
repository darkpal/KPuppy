//! The interface's colours and sizes, one set for every screen: white text
//! in three steps, red for the focused picture and the main action, green
//! for what was watched, amber for what is new. Boxes are white seen
//! through, so they take the colour of the light they stand in.

use crate::gfx::Color;

/// The ground where no picture lights it.
pub const BG: Color = Color::rgb(0x07080b);
/// Panels over a page, menus and lists: opaque.
pub const SURFACE: Color = Color::rgb(0x0c0e14);
/// Buttons, fields and lines of a list.
pub const RAISED: Color = Color([255, 255, 255, 38]);
/// The same with the focus or under the pointer.
pub const RAISED_HI: Color = Color([255, 255, 255, 61]);
/// Chips and keys: a quieter box.
pub const CHIP: Color = Color([255, 255, 255, 26]);
/// An empty card while its picture loads.
pub const EMPTY: Color = Color([255, 255, 255, 28]);

// Text.
pub const TEXT: Color = Color::rgb(0xffffff);
/// Plots, values: long text a little softer than titles.
pub const TEXT_BODY: Color = Color::rgb(0xe6e6ea);
/// Secondary lines.
pub const TEXT_2: Color = Color::rgb(0xc3c3cb);
/// Labels, hints.
pub const TEXT_3: Color = Color::rgb(0xa2a2ab);
/// Text and signs on white.
pub const ON_WHITE: Color = Color::rgb(0x0b0b0d);

/// Red: the frame around the focused picture and the main action.
pub const ACCENT: Color = Color::rgb(0xe50914);

/// Green: watched, in use.
pub const POSITIVE: Color = Color::rgb(0x4fcf87);

/// Amber: what is new (episodes since the last watch).
pub const ATTENTION: Color = Color::rgb(0xf5b301);

// The remote's colour keys, a little calmer than the plastic.
pub const KEY_RED: Color = Color::rgb(0xd4483f);
pub const KEY_GREEN: Color = Color::rgb(0x3fa35a);
pub const KEY_YELLOW: Color = Color::rgb(0xe0ab2b);
pub const KEY_BLUE: Color = Color::rgb(0x3a7fd0);

/// Errors.
pub const ERROR: Color = Color::rgb(0xff8a80);

/// The dark gap between a focused thing and its frame.
pub const GAP: Color = Color([6, 8, 13, 235]);
pub const GAP_W: f32 = 4.0;
pub const FRAME_W: f32 = 5.0;

// Sizes, in units of a 1920×1080 screen.
/// The rail with the menu's signs at the left.
pub const RAIL: f32 = 120.0;
/// Where every page's content starts.
pub const LEFT: f32 = 144.0;
/// The margin at the right edge (and at the left of the player).
pub const RIGHT: f32 = 90.0;
pub const POSTER_RADIUS: f32 = 10.0;
pub const BUTTON_RADIUS: f32 = 12.0;
