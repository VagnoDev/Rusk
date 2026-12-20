use crate::undo::tree::UndoTree;

pub struct UndoLimits {
    pub undolevels: isize,
}

impl Default for UndoLimits {
    fn default() -> Self {
        Self { undolevels: 1000 }
    }
}

impl UndoLimits {
    pub fn is_enable(&self) -> bool {
        self.undolevels >= 0
    }

    pub fn enforce(&self, tree: &mut UndoTree) {
        if self.undolevels < 0 {
            return tree.reset_to_current();
        } else {
            let max_nodes = self.undolevels.saturating_add(1) as usize;

            if tree.node_count() > max_nodes {
                tree.reset_to_current();
            }
        }
    }
}
