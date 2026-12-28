//! Core library for dmlive Checker: state, index parsing, scans, ZIP handling
//! and resumable downloads. The native Win32 user interface lives in the
//! binary crate and in the `ui` modules.

pub mod archive;
pub mod cancel;
pub mod catalog;
pub mod links;
pub mod net;
pub mod state;
pub mod transfer;
pub mod ui;
pub mod util;
pub mod xml;
pub mod wiki;
