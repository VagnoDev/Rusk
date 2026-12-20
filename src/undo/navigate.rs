use std::time::Duration;

use crossterm::cursor;

use crate::undo::{entry::NodeId, tree::UndoTree};

pub struct TransitionPlan {
    pub undo: Vec<NodeId>,
    pub redo: Vec<NodeId>,
}

pub fn plan_undo(tree: &UndoTree, count: usize) -> Vec<NodeId> {
    let mut vec = Vec::with_capacity(count);
    let mut current = tree.current();

    for _ in 0..count {
        let parent = tree.node(current).parent;

        match parent {
            Some(current_id) => {
                vec.push(current);
                current = current_id;
            }
            None => break,
        };
    }

    vec
}

pub fn plan_redo(tree: &UndoTree, count: usize) -> Vec<NodeId> {
    let mut vec = Vec::with_capacity(count);
    let mut current = tree.current();

    for _ in 0..count {
        let active_child = tree.node(current).active_child;

        match active_child {
            Some(child_id) => {
                vec.push(child_id);
                current = child_id;
            }
            None => break,
        };
    }

    vec
}

pub fn plan_transition(tree: &UndoTree, target: NodeId) -> TransitionPlan {
    let mut cur = tree.current();
    let ancestor = tree.lca(tree.current(), target);
    let mut undo = Vec::new();
    let mut redo = Vec::new();

    while cur != ancestor {
        let parent = tree.node(cur).parent;

        match parent {
            Some(parent_id) => {
                undo.push(cur);
                cur = parent_id
            }
            None => {
                break;
            }
        };
    }

    cur = target;

    while cur != ancestor {
        let parent = tree.node(cur).parent;

        match parent {
            Some(parent_id) => {
                redo.push(cur);
                cur = parent_id
            }
            None => {
                break;
            }
        };
    }

    redo.reverse();

    TransitionPlan { undo, redo }
}

pub fn find_by_seq(tree: &UndoTree, target_seq: usize) -> Option<NodeId> {
    for id in 0..tree.node_count() {
        if tree.node(id).seq == target_seq {
            return Some(id);
        }
    }

    None
}

pub fn find_by_prev_seq(tree: &UndoTree) -> Option<NodeId> {
    let cur_seq = tree.node(tree.current()).seq;

    (0..tree.node_count())
        .filter(|&id| tree.node(id).seq < cur_seq)
        .max_by_key(|&id| tree.node(id).seq)
}

pub fn find_by_next_seq(tree: &UndoTree) -> Option<NodeId> {
    let cur_seq = tree.node(tree.current()).seq;

    (0..tree.node_count())
        .filter(|&id| tree.node(id).seq > cur_seq)
        .min_by_key(|&id| tree.node(id).seq)
}

pub fn find_earlier_by_duration(tree: &UndoTree, duration: Duration) -> Option<NodeId> {
    let cur_seq = tree.node(tree.current()).seq;
    let cur_time = tree.node(tree.current()).timestamp;
    let target_time = cur_time.checked_sub(duration)?;
    let mut best: Option<NodeId> = None;
    let mut oldest = None;

    for id in 0..tree.node_count() {
        let node = tree.node(id);

        if node.seq >= cur_seq {
            continue;
        }

        let is_older = match oldest {
            Some(old_id) => node.seq < tree.node(old_id).seq,
            None => true,
        };

        if is_older {
            oldest = Some(id)
        }

        if node.timestamp <= target_time {
            let is_closer = match best {
                Some(best_id) => node.seq > tree.node(best_id).seq,
                None => true,
            };

            if is_closer {
                best = Some(id)
            }
        }
    }

    best.or(oldest)
}

pub fn find_later_by_duration(tree: &UndoTree, duration: Duration) -> Option<NodeId> {
    let cur_seq = tree.node(tree.current()).seq;
    let cur_time = tree.node(tree.current()).timestamp;
    let target_time = cur_time.checked_add(duration)?;
    let mut best: Option<NodeId> = None;
    let mut newest = None;

    for id in 0..tree.node_count() {
        let node = tree.node(id);

        if node.seq <= cur_seq {
            continue;
        }

        let is_newest = match newest {
            Some(old_id) => node.seq > tree.node(old_id).seq,
            None => true,
        };

        if is_newest {
            newest = Some(id)
        }

        if node.timestamp >= target_time {
            let is_closer = match best {
                Some(best_id) => node.seq < tree.node(best_id).seq,
                None => true,
            };

            if is_closer {
                best = Some(id)
            }
        }
    }

    best.or(newest)
}