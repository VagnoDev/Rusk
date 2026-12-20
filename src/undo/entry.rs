use std::time::SystemTime;

use serde::{Deserialize, Serialize};

pub type NodeId = usize;
pub type Seq = usize;

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct CursorPos {
    pub line: usize,
    pub col: usize,
}

#[derive(Serialize, Deserialize)]
pub struct LineDelta {
    pub start_line: usize,
    pub new_line_count: usize,
    pub old_line: Vec<String>,
}

#[derive(Serialize, Deserialize)]
pub struct UndoNode {
    pub seq: Seq,
    pub timestamp: SystemTime,
    pub cursor_before: CursorPos,
    pub cursor_after: CursorPos,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub active_child: Option<NodeId>,
    pub deltas: Vec<LineDelta>,
    pub save_numbers: Option<usize>,
}
