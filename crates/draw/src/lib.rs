//! Draws documents, sheets and slides with Cairo and Pango. The same code draws on the screen, on paper and into PDF files.
//! All lengths are points (1/72 inch) unless a name says something else; colours are ARGB. No GTK here, so the drawing
//! can be tested without a display.

pub mod chart;
pub mod export;
pub mod fonts;
pub mod ink;
pub mod meta;
pub mod pics;
pub mod sheet;
pub mod slide;
mod slide_table;
pub mod slide_text;
pub mod word;
