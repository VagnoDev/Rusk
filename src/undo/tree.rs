use std::{collections::HashSet, time::SystemTime};

use serde::{Deserialize, Serialize};

use crate::undo::{
    entry::{CursorPos, LineDelta, NodeId, Seq, UndoNode},
    limits::{UndoLimits, enforce_limits},
};

#[derive(Serialize, Deserialize)]
pub struct UndoTree {
    nodes: Vec<UndoNode>,
    current: NodeId,
    saved_mode: Option<NodeId>,
    next_seq: Seq,
    save_count: usize,
    #[serde(default)]
    limits: UndoLimits,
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
            save_numbers: None,
        };

        UndoTree {
            nodes: vec![root],
            current: 0,
            saved_mode: if is_file_saved { Some(0) } else { None },
            next_seq: 1,
            save_count: 0,
            limits: UndoLimits::default(),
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
            deltas,
            timestamp: SystemTime::now(),
            cursor_after: cursore_after,
            cursor_before,
            save_numbers: None,
        };

        self.nodes.push(new_node);

        let old_node = &mut self.nodes[self.current];
        old_node.children.push(new_id);
        old_node.active_child = Some(new_id);
        self.current = new_id;
        self.next_seq += 1;
        enforce_limits(self);
        self.current
    }

    pub fn mark_saved(&mut self) {
        self.saved_mode = Some(self.current)
    }

    pub fn is_modified(&mut self) -> bool {
        self.save_count += 1;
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

    pub fn lca(&self, a: NodeId, b: NodeId) -> NodeId {
        let mut set = HashSet::<NodeId>::new();
        let mut cur = a;
        loop {
            set.insert(cur);
            match self.nodes[cur].parent {
                Some(p) => cur = p,
                None => break,
            };
        }

        cur = b;
        loop {
            if set.contains(&cur) {
                return cur;
            }

            match self.nodes[cur].parent {
                Some(p) => cur = p,
                None => break,
            }
        }

        0
    }

    pub fn reset_to_current(&mut self) {
        let cur = &self.nodes[self.current];

        let save = if self.saved_mode == Some(self.current) {
            Some(0)
        } else {
            None
        };

        self.nodes = vec![UndoNode {
            seq: cur.seq,
            timestamp: cur.timestamp,
            cursor_before: cur.cursor_before,
            cursor_after: cur.cursor_after,
            parent: None,
            children: Vec::new(),
            active_child: None,
            deltas: Vec::new(),
            save_numbers: cur.save_numbers,
        }];
        self.saved_mode = save;
        self.current = 0;
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn limits(&self) -> UndoLimits {
        self.limits
    }

    pub fn set_limits(&mut self, limits: UndoLimits) {
        self.limits = limits;
        enforce_limits(self);
    }

    pub fn prune(&mut self) {
        enforce_limits(self);
    }

    pub(crate) fn take_graph(&mut self) -> (Vec<UndoNode>, NodeId, Option<NodeId>) {
        let nodes = std::mem::take(&mut self.nodes);
        (nodes, self.current, self.saved_mode)
    }

    pub(crate) fn restore_graph(
        &mut self,
        nodes: Vec<UndoNode>,
        current: NodeId,
        saved_mode: Option<NodeId>,
    ) {
        self.nodes = nodes;
        self.current = current;
        self.saved_mode = saved_mode;
    }
}
