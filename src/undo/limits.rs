use std::{cmp::Reverse, collections::BinaryHeap};

use serde::{Deserialize, Serialize};

use crate::undo::{
    entry::{NodeId, Seq, UndoNode},
    tree::UndoTree,
};

pub const DEFAULT_UNDO_LEVELS: isize = 1000;
pub const DEFAULT_MAX_NODES: usize = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoLimits {
    pub undolevels: isize,
    pub max_nodes: usize,
}

impl Default for UndoLimits {
    fn default() -> Self {
        Self {
            undolevels: DEFAULT_UNDO_LEVELS,
            max_nodes: DEFAULT_MAX_NODES,
        }
    }
}

impl UndoLimits {
    pub fn new(undolevels: isize, max_nodes: usize) -> Self {
        Self {
            undolevels,
            max_nodes,
        }
    }
}

pub fn enforce_limits(tree: &mut UndoTree) {
    let limits = tree.limits();
    if limits.undolevels <= 0 || limits.max_nodes <= 1 {
        tree.reset_to_current();
        return;
    }

    let max_depth = (limits.undolevels as usize).min(limits.max_nodes - 1);
    let path = path_to_root(tree, tree.current());
    let depth = path.len().saturating_sub(1);

    if depth <= max_depth && tree.node_count() <= limits.max_nodes {
        return;
    }

    let new_root = if depth > max_depth {
        path[depth - max_depth]
    } else {
        0
    };

    let (nodes, current, saved_mode) = tree.take_graph();
    let total = nodes.len();
    let mut alive = mark_subtree(&nodes, new_root);
    let mut alive_count = alive.iter().filter(|&&flag| flag).count();

    if alive_count > limits.max_nodes {
        prune_oldest_leaves(
            &nodes,
            &mut alive,
            &mut alive_count,
            new_root,
            current,
            limits.max_nodes,
        );
    }

    let mut id_map = vec![None; total];
    id_map[new_root] = Some(0);
    let mut next_id = 1;
    for (old_id, &is_alive) in alive.iter().enumerate() {
        if is_alive && old_id != new_root {
            id_map[old_id] = Some(next_id);
            next_id += 1;
        }
    }

    let mut compacted: Vec<Option<UndoNode>> = (0..next_id).map(|_| None).collect();
    for (old_id, mut node) in nodes.into_iter().enumerate() {
        let Some(new_id) = id_map[old_id] else {
            continue;
        };

        let new_children: Vec<NodeId> = node
            .children
            .iter()
            .filter_map(|&child| id_map[child])
            .collect();
        let new_active_child = node
            .active_child
            .and_then(|child| id_map[child])
            .or_else(|| new_children.last().copied());

        if old_id == new_root {
            node.parent = None;
            node.deltas.clear();
        } else {
            node.parent = node.parent.and_then(|parent| id_map[parent]);
        }

        node.children = new_children;
        node.active_child = new_active_child;
        compacted[new_id] = Some(node);
    }

    let new_nodes: Vec<UndoNode> = compacted.into_iter().flatten().collect();
    let new_current = id_map[current].unwrap_or(0);
    let new_saved_mode = saved_mode.and_then(|saved| id_map[saved]);
    tree.restore_graph(new_nodes, new_current, new_saved_mode);
}

fn path_to_root(tree: &UndoTree, start: NodeId) -> Vec<NodeId> {
    let mut path = Vec::new();
    let mut cur = start;
    loop {
        path.push(cur);
        match tree.node(cur).parent {
            Some(parent) => cur = parent,
            None => break,
        }
    }
    path.reverse();
    path
}

fn mark_subtree(nodes: &[UndoNode], root: NodeId) -> Vec<bool> {
    let mut alive = vec![false; nodes.len()];
    let mut stack = vec![root];
    while let Some(id) = stack.pop() {
        if alive[id] {
            continue;
        }
        alive[id] = true;
        for &child in &nodes[id].children {
            stack.push(child);
        }
    }
    alive
}

fn prune_oldest_leaves(
    nodes: &[UndoNode],
    alive: &mut [bool],
    alive_count: &mut usize,
    new_root: NodeId,
    current: NodeId,
    max_nodes: usize,
) {
    let mut alive_children = vec![0usize; nodes.len()];
    for (id, node) in nodes.iter().enumerate() {
        if !alive[id] {
            continue;
        }
        alive_children[id] = node.children.iter().filter(|&&child| alive[child]).count();
    }

    let mut leaves: BinaryHeap<Reverse<(Seq, NodeId)>> = BinaryHeap::new();
    for (id, node) in nodes.iter().enumerate() {
        if alive[id] && alive_children[id] == 0 && id != new_root && id != current {
            leaves.push(Reverse((node.seq, id)));
        }
    }

    while *alive_count > max_nodes {
        let Some(Reverse((_, leaf))) = leaves.pop() else {
            break;
        };
        if !alive[leaf] {
            continue;
        }

        alive[leaf] = false;
        *alive_count -= 1;

        if let Some(parent) = nodes[leaf].parent {
            alive_children[parent] = alive_children[parent].saturating_sub(1);
            if alive[parent]
                && alive_children[parent] == 0
                && parent != new_root
                && parent != current
            {
                leaves.push(Reverse((nodes[parent].seq, parent)));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::undo::entry::{CursorPos, LineDelta};

    fn dummy_delta(text: &str) -> Vec<LineDelta> {
        vec![LineDelta {
            start_line: 0,
            new_line_count: 1,
            old_line: vec![text.to_string()],
        }]
    }

    fn push(tree: &mut UndoTree, label: &str) -> NodeId {
        tree.push_node(
            dummy_delta(label),
            CursorPos { line: 0, col: 0 },
            CursorPos { line: 0, col: 1 },
        )
    }

    #[test]
    fn enforces_undolevels_linear_history() {
        let mut tree = UndoTree::new(true);
        tree.set_limits(UndoLimits::new(3, 100));

        for i in 1..=6 {
            push(&mut tree, &format!("edit-{i}"));
        }

        assert_eq!(tree.node_count(), 4);
        assert_eq!(tree.node(0).seq, 3);
        assert!(tree.node(0).parent.is_none());
        assert!(tree.node(0).deltas.is_empty());
        assert_eq!(tree.node(tree.current()).seq, 6);
    }

    #[test]
    fn negative_or_zero_undolevels_disables_history() {
        let mut tree = UndoTree::new(true);
        tree.set_limits(UndoLimits::new(-1, 100));
        push(&mut tree, "a");
        assert_eq!(tree.node_count(), 1);
        assert_eq!(tree.current(), 0);
        assert!(tree.node(0).deltas.is_empty());

        tree.set_limits(UndoLimits::new(0, 100));
        push(&mut tree, "b");
        assert_eq!(tree.node_count(), 1);
        assert_eq!(tree.current(), 0);
    }

    #[test]
    fn advancing_root_drops_old_branches_and_clears_pruned_saved_mark() {
        let mut tree = UndoTree::new(true);
        tree.set_limits(UndoLimits::new(2, 100));

        let n1 = push(&mut tree, "a");
        tree.set_current(0);
        push(&mut tree, "b");
        let _ = n1;
        push(&mut tree, "c");
        push(&mut tree, "d");

        assert_eq!(tree.node_count(), 3);
        assert_eq!(tree.node(tree.current()).seq, 4);
        assert!(tree.is_modified());
    }

    #[test]
    fn prunes_oldest_branch_leaves_when_exceeding_max_nodes() {
        let mut tree = UndoTree::new(true);
        tree.set_limits(UndoLimits::new(100, 4));

        push(&mut tree, "a1");
        push(&mut tree, "a2");
        tree.set_current(0);
        push(&mut tree, "b1");
        push(&mut tree, "b2");
        push(&mut tree, "b3");

        assert!(tree.node_count() <= 4);
        assert_eq!(tree.node(tree.current()).seq, 5);
        assert_eq!(tree.node(0).seq, 0);
    }
}
