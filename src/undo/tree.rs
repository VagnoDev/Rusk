use std::time::SystemTime;

use crate::undo::entry::{CursorPos, LineDelta, NodeId, Seq, UndoNode};

pub struct UndoTree {
    nodes: Vec<UndoNode>,
    current: NodeId,
    saved_mode: Option<NodeId>,
    next_seq: Seq,
}

impl UndoTree {
    pub fn new(is_file_saved: bool) -> Self {
        let root = UndoNode {
            seq: 0,
            parent: None,
            children: Vec::new(),
            active_child: None,
            deltas: Vec::new(),
            timestamp: SystemTime::now(),
            cursor_after: CursorPos { line: 0, col: 0 },
            cursor_before: CursorPos { line: 0, col: 0 },
        };

        UndoTree {
            nodes: vec![root],
            current: 0,
            saved_mode: if is_file_saved { Some(0) } else { None },
            next_seq: 1,
        }
    }

    pub fn push_node(
        &mut self,
        deltas: Vec<LineDelta>,
        cursor_before: CursorPos,
        cursore_after: CursorPos,
    ) -> NodeId {
        let new_id = self.nodes.len();

        let new_node = UndoNode {
            seq: self.next_seq,
            parent: Some(self.current),
            children: Vec::new(),
            active_child: None,
            deltas: deltas,
            timestamp: SystemTime::now(),
            cursor_after: cursore_after,
            cursor_before: cursor_before,
        };

        self.nodes.push(new_node);

        let old_node = &mut self.nodes[self.current];
        old_node.children.push(new_id);
        old_node.active_child = Some(new_id);
        self.current = new_id;
        self.next_seq += 1;
        new_id
    }

    pub fn mark_saved(&mut self) {
        self.saved_mode = Some(self.current)
    }

    pub fn is_modified(&self) -> bool {
        Some(self.current) != self.saved_mode
    }

    pub fn current(&self) -> NodeId {
        self.current
    }

    pub fn set_current(&mut self, id: NodeId) {
        self.current = id
    } 

    pub fn node(&self, id: NodeId) -> &UndoNode {
        &self.nodes[id]
    }

    pub fn node_mut(&mut self, id: NodeId) -> &mut UndoNode {
        &mut self.nodes[id]
    }
}
