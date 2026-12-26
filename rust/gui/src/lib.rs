//! The window program of BitWeave. `app` decides what happens, `view` draws it, and all the real
//! work is done by the `tasks` of the bitweave library, on a thread of its own.

pub mod app;
pub mod dialog;
pub mod names;
pub mod table;
pub mod theme;
pub mod view;
pub mod words;
