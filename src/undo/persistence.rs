use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::Path,
};

use serde::{Deserialize, Serialize};

use crate::{
    editor::buffer::Buffer,
    undo::{limits::enforce_limits, tree::UndoTree},
};

#[derive(Serialize)]
struct SaveUndo<'a> {
    version: u32,
    file_hash: u64,
    tree: &'a UndoTree,
}

#[derive(Deserialize)]
struct LoadUndo {
    version: u32,
    file_hash: u64,
    tree: UndoTree,
}

const UNDO_FORMAT_VERSION: u32 = 1;

pub fn save_undo(tree: &UndoTree, path: &Path, file_hash: u64) -> io::Result<()> {
    let undo = SaveUndo {
        version: UNDO_FORMAT_VERSION,
        file_hash,
        tree,
    };

    let bytes = serde_json::to_vec(&undo)?;
    fs::write(path, bytes)
}

pub fn load_undo(path: &Path, expected_hash: u64) -> io::Result<UndoTree> {
    let bytes = fs::read(path)?;
    let undo: LoadUndo = serde_json::from_slice(&bytes)?;

    if undo.version != UNDO_FORMAT_VERSION {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unsupported undo file version",
        ));
    };

    if undo.file_hash != expected_hash {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "undo file hash mismatch",
        ));
    };

    let mut tree = undo.tree;
    enforce_limits(&mut tree);
    Ok(tree)
}

pub fn hash_buffer(buffer: &Buffer) -> u64 {
    let mut hasher = DefaultHasher::new();
    buffer.lines.hash(&mut hasher);
    hasher.finish()
}
