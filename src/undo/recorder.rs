use crate::{
    editor::buffer::{self, Buffer},
    undo::{
        entry::{CursorPos, LineDelta},
        tree::UndoTree,
    },
};

struct PendingBlock {
    cursor_before: CursorPos,
    deltas: Vec<LineDelta>,
}
#[derive(Default)]
pub struct UndoRecorder {
    pending: Option<PendingBlock>,
}

impl UndoRecorder {
    pub fn begin(&mut self, buffer: &Buffer) {
        if self.pending.is_none() {
            self.pending = Some(PendingBlock {
                cursor_before: CursorPos {
                    line: buffer.column,
                    col: buffer.row,
                },
                deltas: Vec::new(),
            });
        }
    }

    pub fn record_change(
        &mut self,
        buffer: &Buffer,
        start_line: usize,
        end_line_count: usize,
        new_line_count: usize,
    ) {
        let block = self.pending.get_or_insert_with(|| PendingBlock {
            cursor_before: CursorPos {
                line: buffer.column,
                col: buffer.row,
            },
            deltas: Vec::new(),
        });

        let start = start_line.min(buffer.lines.len());
        let end = (start + end_line_count).min(buffer.lines.len());
        let old_lines = buffer.lines[start..end].to_vec();
        block.deltas.push(LineDelta {
            start_line: start,
            new_line_count,
            old_line: old_lines,
        });
    }

    pub fn sync(&mut self, buffer: &Buffer, tree: &mut UndoTree) {
        let Some(block) = self.pending.take() else {
            return;
        };

        if block.deltas.is_empty() {
            return;
        } else {
            tree.push_node(
                block.deltas,
                block.cursor_before,
                CursorPos {
                    line: buffer.column,
                    col: buffer.row,
                },
            );
        }
    }
}
