//! Motifs: abstract pictures put together from a few plain shapes (ADR 0031).
//!
//! A motif is data, never a picture: whoever proposes one, a model or another instance, can only
//! choose among our shapes. How they are drawn is up to `happenings-poster`.

use crate::look::{is_colour, Look};
use serde::{Deserialize, Serialize};

/// The sheet in units, about as high as A4 is to its width.
pub const COLUMNS: i8 = 12;
pub const ROWS: i8 = 17;
/// More shapes than this are noise.
pub const MOST: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Form {
    Disc,
    Ring,
    /// Half a disc, flat side down.
    Half,
    /// A quarter of a disc, corner at the top left.
    Quarter,
    Block,
    /// Tip at the top.
    Triangle,
    /// Lines across.
    Stripes,
    Dots,
    Wave,
    /// A doorway: round above, straight below.
    Arch,
    /// From a newer version.
    #[serde(other)]
    Unknown,
}

impl Form {
    pub const ALL: [Form; 10] = [
        Form::Disc,
        Form::Ring,
        Form::Half,
        Form::Quarter,
        Form::Block,
        Form::Triangle,
        Form::Stripes,
        Form::Dots,
        Form::Wave,
        Form::Arch,
    ];
}

/// One shape: its box in units from the top left. It may stick out over the edges.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Piece {
    pub form: Form,
    pub x: i8,
    pub y: i8,
    pub w: i8,
    pub h: i8,
    /// Quarter turns.
    #[serde(default)]
    pub turn: u8,
    /// In the second colour. Else a shade of the ink.
    #[serde(default)]
    pub accent: bool,
}

/// What a model made of an event's own poster: colours, typeface and shapes.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Print {
    #[serde(flatten)]
    pub look: Look,
    /// The second colour.
    #[serde(default)]
    pub accent: String,
    #[serde(default)]
    pub motif: Vec<Piece>,
}

impl Print {
    /// `None` without two proper colours. Shapes that are none or lie beside the sheet go.
    pub fn accept(mut self) -> Option<Print> {
        self.look = self.look.accept()?;
        if !is_colour(&self.accent) {
            self.accent = self.look.ink.clone();
        }
        self.motif.retain(|p| {
            let (x, y) = (i16::from(p.x), i16::from(p.y));
            let (w, h) = (i16::from(p.w), i16::from(p.h));
            p.form != Form::Unknown
                && (1..=2 * i16::from(ROWS)).contains(&w)
                && (1..=2 * i16::from(ROWS)).contains(&h)
                && x < i16::from(COLUMNS)
                && y < i16::from(ROWS)
                && x + w > 0
                && y + h > 0
        });
        self.motif.truncate(MOST);
        for p in &mut self.motif {
            p.turn %= 4;
        }
        Some(self)
    }
}
