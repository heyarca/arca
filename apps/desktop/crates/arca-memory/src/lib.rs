//! Device-local memory graph for the desktop Memory screen: the facts ARCA
//! keeps about the user and the links between them. The store is one SQLite
//! file per install, owned by this crate; callers reach it through blocking
//! methods behind a mutex.

#![forbid(unsafe_code)]

mod model;
mod store;

pub use model::{
    MemoryEdge, MemoryError, MemoryGraph, MemoryLink, MemoryNode, MemoryNodeKind, NewMemoryNode,
};
pub use store::MemoryStore;
