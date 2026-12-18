use std::time::SystemTime;

pub type NodeId = usize;
pub type Seq = usize;

#[derive(Clone, Copy)]
pub struct CursorPos {
    pub line: usize,
    pub col: usize,
}

pub struct LineDelta {
    pub start_line: usize,
    pub new_line_count: usize,
    pub old_line: Vec<String>,
}

pub struct UndoNode {
    pub seq: Seq,
    pub timestamp: SystemTime,
    pub cursor_before: CursorPos,
    pub cursor_after: CursorPos,
    pub parent: Option<NodeId>,
    pub children: Vec<NodeId>,
    pub active_child: Option<NodeId>,
    pub deltas: Vec<LineDelta>,
}
