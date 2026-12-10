use std::time::SystemTime;

use crate::{
    editor::buffer::Buffer,
    undo::{
        entry::{LineDelta, NodeId, Seq},
        tree::UndoTree,
    },
};

pub enum UndoOutcome {
    AlreadyAtOldest,
    AlreadyAtNewest,
    Applied {
        steps: usize,
        line_delta: isize,
        seq: Seq,
        timestamp: SystemTime,
        is_undo: bool,
    },
}

fn swap_delta(buffer: &mut Buffer, delta: &mut LineDelta) {
    let start = delta.start_line;
    let end = delta.start_line + delta.new_line_count;

    let line_extracted = buffer
        .lines
        .splice(start..end, delta.old_line.iter().cloned())
        .collect();
    delta.new_line_count = delta.old_line.len();
    delta.old_line = line_extracted;
}

pub fn apply_undo_steps(buffer: &mut Buffer, tree: &mut UndoTree, steps: &[NodeId]) -> UndoOutcome {
    if steps.is_empty() {
        return UndoOutcome::AlreadyAtOldest;
    }

    let len = buffer.line_count();
    let mut target_cursor = None;

    for &node_id in steps {
        let node = tree.node_mut(node_id);
        for delta in node.deltas.iter_mut().rev() {
            swap_delta(buffer, delta);
        }
        let parent = node.parent;
        target_cursor = Some(node.cursor_before);
        tree.set_current(parent.expect("undo step cannot be the root node"));
    }

    if let Some(pos) = target_cursor {
        let index = pos.line.min(buffer.line_count().saturating_sub(1));
        let line_len = buffer.line(index).unwrap_or("").chars().count();
        let col = pos.col.min(line_len);

        buffer.column = index;
        buffer.row = col;
    }

    buffer.modified = tree.is_modified();
    let current = tree.node(tree.current());
    let line_delta = buffer.line_count() as isize - len as isize;

    UndoOutcome::Applied {
        steps: steps.len(),
        line_delta,
        seq: current.seq,
        timestamp: current.timestamp,
        is_undo: true,
    }
}

pub fn apply_redo_steps(buffer: &mut Buffer, tree: &mut UndoTree, steps: &[NodeId]) -> UndoOutcome {
    if steps.is_empty() {
        return UndoOutcome::AlreadyAtNewest;
    }

    let len = buffer.line_count();
    let mut target_cursor = None;

    for &node_id in steps {
        let node = tree.node_mut(node_id);
        for delta in node.deltas.iter_mut() {
            swap_delta(buffer, delta);
        }
        let parent = node.parent.expect("redo step must have a parent node");
        target_cursor = Some(node.cursor_after);
        tree.node_mut(parent).active_child = Some(node_id);
        tree.set_current(node_id);
    }

    if let Some(pos) = target_cursor {
        let index = pos.line.min(buffer.line_count().saturating_sub(1));
        let line_len = buffer.line(index).unwrap_or("").chars().count();
        let col = pos.col.min(line_len);

        buffer.column = index;
        buffer.row = col;
    }

    buffer.modified = tree.is_modified();
    let current = tree.node(tree.current());
    let line_delta = buffer.line_count() as isize - len as isize;

    UndoOutcome::Applied {
        steps: steps.len(),
        line_delta,
        seq: current.seq,
        timestamp: current.timestamp,
        is_undo: false,
    }
}

