use eframe::egui::{self, Align, Color32, FontId};
use git_centola_types::OperationKind;
use similar::{ChangeTag, TextDiff};

use crate::widgets::code_editor;
use crate::widgets::diff::{self, DiffHunk, DiffLine, LineKind, Side};
use crate::widgets::highlight::{HighlightPalette, Language, language_for_path};
use crate::widgets::line::show_line_parts;

#[cfg(test)]
const EDITOR_SCROLL_TEST_KEY: &str = "centola.conflict-editor-scroll";

mod display;
mod parse;
mod resolver;
mod splice;
#[cfg(test)]
mod tests;
mod view;

pub use display::{BlockRow, BlockSelection, DisplayRow, IndexedLine};
pub use parse::{ConflictBlock, ConflictSide, parse_conflict_blocks, splice_conflict};
pub use resolver::{ConflictOutcome, ConflictResolver};
pub use splice::splice_selected;

use display::*;
use view::*;
