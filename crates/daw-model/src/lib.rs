//! The editable project document: tracks, clips, devices and automation,
//! with undoable commands and the on-disk project bundle.
//!
//! The model is plain data. Edits go through [`Command`]s, which a
//! [`Document`] runs and records on its [`UndoStack`]. The engine never sees
//! the mutable model; it takes a [`ProjectSnapshot`], which is cheap to make
//! because tracks and clips are shared through `Arc`s and only copied when an
//! edit touches them.
//!
//! See `docs/project-format.md` for the bundle layout and JSON schema.

pub mod bundle;
mod carry;
pub mod change;
pub mod clipboard;
pub mod command;
pub mod commands;
pub mod document;
pub mod error;
pub mod files;
pub mod id;
pub mod model;
pub mod notes;
pub mod regions;
mod serde_util;
pub mod snapshot;
pub mod undo;
pub mod view_settings;

pub use bundle::{Bundle, FORMAT_NAME, Link, SCHEMA_VERSION};
pub use change::{Change, ChangeSet};
pub use clipboard::Clipboard;
pub use command::Command;
pub use document::Document;
pub use error::{FormatError, ModelError};
pub use id::{
    ClipId, DeviceId, ExceptionId, InstanceId, LaneId, NestedId, NoteUid, RegionId, SendId, TrackId,
};
pub use model::*;
pub use notes::{HeardNote, Linked, NoteHome};
pub use regions::{
    Exception, Instance, MAX_LINKED_ITEMS, MAX_REGION_DEPTH, NestedInstance, NoteSource,
    NoteSources, Region, RegionPart, RemovedNote,
};
pub use snapshot::ProjectSnapshot;
pub use undo::UndoStack;
pub use view_settings::{NoteView, ViewSettings};
