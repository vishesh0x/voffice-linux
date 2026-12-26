//! Documents on pages: text laid out with Pango, blocks put on pages with the core's rules for page breaks, and the
//! questions an editor asks (where is this character, what is at this point).

mod art;
pub mod block;
pub mod flow;
mod hf;
pub mod paint;

pub use art::{equation, equation_layout};
pub use block::{Block, BlockKind, Line, ParaLay, TableLay};
pub use documents_core::edit::{Addr, Pos};
pub use flow::{DocLayout, Item, Layouter, Page, Place, View};
