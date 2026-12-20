use std::{io::stdout, path::PathBuf, time::Instant};

use crate::{
    Status::Continue,
    app::{
        messages::MessageLevel,
        mode::{Mode, set_command, set_normal, set_search},
    },
    commands::{executor, parser},
    editor::editing::{insert_backward, insert_newline, remove_char},
    explorer::tree::{Explorer, read_dir},
    gui::{display::Display, editor_view::update_viewport, status_bar::send_message},
    input::keyboard::keybinding,
    io::save::save,
    normal::apply::{join_lines, replace_chars},
    undo::{
        apply::{UndoOutcome, apply_plan, apply_redo_steps, apply_undo_steps},
        format::format_outcome,
        navigate::{find_by_next_seq, find_by_prev_seq, plan_redo, plan_transition, plan_undo},
        recorder::UndoRecorder,
        tree::UndoTree,
    },
};
use crossterm::{
    event::{
        self,
        Event::{self},
        KeyEventKind, MouseEventKind,
    },
    execute,
};

use std::path::Path;

use crate::normal::{
    apply::{apply, lines_target},
    motion::{Motion, MotionContext, Viewport},
    motions::{mark, search},
    operator::finalize_target,
    operator::{IndentDirection, Operator},
    parser::{Command, Key, Parsed, Parser, Scroll},
    resolver::{MotionResult, ResolveError, resolve},
    target::Target,
    target::{Position, cursor_after},
};
use crate::{
    app::actions::Action::{self},
    editor::buffer,
    editor::editing::{insert_char, insert_forward, open_line_above, open_line_below},
};
use crossterm::terminal;
use std::collections::VecDeque;

use crate::app::context::EditorContext;
use crate::editor::buffer::Buffer;

mod app;
mod commands;
mod editor;
mod explorer;
mod gui;
mod input;
mod io;
mod normal;
mod undo;

pub struct App {
    buffers: Vec<OpenBuffer>,
    explorer: Explorer,
    sidebar_visible: bool,
    active_buffer: usize,
}

pub struct OpenBuffer {
    pub path: Option<PathBuf>,
    pub buffer: Buffer,
    pub undo_tree: UndoTree,
    pub undo_recorder: UndoRecorder,
}

pub enum Status {
    Continue,
    Quit,
    OpenExplorer,
    CloseExplorer,
}

fn main() -> std::io::Result<()> {
    let path = std::env::args().nth(1);

    let mut app = match &path {
        Some(path) => match Path::new(&path).is_dir() {
            true => App {
                buffers: vec![OpenBuffer {
                    path: None,
                    buffer: Buffer {
                        lines: vec![String::new()],
                        row: 0,
                        column: 0,
                        modified: false,
                        ending: buffer::LineEnding::Lf,
                        final_newline: false,
                    },
                    undo_tree: UndoTree::new(true),
                    undo_recorder: UndoRecorder::default(),
                }],
                explorer: read_dir(&PathBuf::from(&path), 0),
                sidebar_visible: false,
                active_buffer: 0,
            },
            false => {
                let file_path = Path::new(&path);

                let parent = file_path
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .unwrap_or(Path::new("."));

                App {
                    buffers: vec![OpenBuffer {
                        path: Some(file_path.to_path_buf()),
                        buffer: buffer::fetch(path)?,
                        undo_tree: UndoTree::new(true),
                        undo_recorder: UndoRecorder::default(),
                    }],
                    explorer: read_dir(&PathBuf::from(parent), 0),
                    sidebar_visible: false,
                    active_buffer: 0,
                }
            }
        },
        None => App {
            buffers: vec![OpenBuffer {
                path: None,
                buffer: Buffer {
                    lines: vec![String::new()],
                    row: 0,
                    column: 0,
                    modified: false,
                    ending: buffer::LineEnding::Lf,
                    final_newline: false,
                },
                undo_tree: UndoTree::new(true),
                undo_recorder: UndoRecorder::default(),
            }],
            explorer: read_dir(&PathBuf::from("."), 0),
            sidebar_visible: false,
            active_buffer: 0,
        },
    };

    let mut context = EditorContext {
        mode: Mode::Normal,
        command_buffer: String::new(),
        file_path: app.buffers[app.active_buffer].path.clone(),
        current_message: None,
        savedialog: false,
        quit_after_save: false,
        viewport_top: 0,
        search_forward: None,
        motion_state: crate::normal::motion::MotionState::default(),
        parser: Parser::default(),
        pending_space: false,
        register: None,
        search_line: None,
        pending_keys: String::new(),
        counter: 0,
    };

    terminal::enable_raw_mode()?;
    execute!(
        stdout(),
        terminal::EnterAlternateScreen,
        terminal::DisableLineWrap,
        event::EnableMouseCapture,
        crossterm::terminal::Clear(crossterm::terminal::ClearType::All),
        crossterm::cursor::MoveTo(0, 0)
    )?;

    let mut display = Display::new()?;

    let mut queue = VecDeque::new();

    display.draw(
        &app.buffers[app.active_buffer].buffer,
        &context,
        &app.explorer,
        app.sidebar_visible,
        &app.buffers,
    )?;

    let mut needs_redraw = true;

    loop {
        if event::poll(std::time::Duration::from_millis(100))? {
            loop {
                match event::read()? {
                    Event::Key(key) => {
                        if key.kind == KeyEventKind::Press
                            && let Some(realbind) = keybinding(key, &context.mode)
                        {
                            queue.push_back(realbind);
                            needs_redraw = true;
                        }
                    }
                    Event::Mouse(mouse) => {
                        let up = match mouse.kind {
                            MouseEventKind::ScrollUp => Some(true),
                            MouseEventKind::ScrollDown => Some(false),
                            _ => None,
                        };
                        if let Some(up) = up {
                            if matches!(context.mode, Mode::Explorer) {
                                queue.push_back(if up {
                                    Action::ExplorerUp
                                } else {
                                    Action::ExplorerDown
                                });
                            } else {
                                wheel_scroll(
                                    &mut app.buffers[app.active_buffer].buffer,
                                    &mut context,
                                    up,
                                );
                            }
                            needs_redraw = true;
                        }
                    }
                    Event::Resize(width, height) => {
                        display.resize(width as u32, height as u32);
                        needs_redraw = true;
                    }
                    _ => {}
                }
                if !event::poll(std::time::Duration::ZERO)? {
                    break;
                }
            }
        }
        let expired = match &context.current_message {
            Some(message) => Instant::now() >= message.duration,
            None => false,
        };
        if expired {
            context.current_message = None;
            needs_redraw = true;
        }
        let status = manager(
            &mut queue,
            &mut app.buffers,
            &mut app.active_buffer,
            &mut context,
            &mut app.explorer,
            (display.height.saturating_sub(1)) as usize,
        )?;

        match status {
            Status::Continue => {}
            Status::OpenExplorer => {
                app.sidebar_visible = true;
                context.mode = Mode::Explorer
            }
            Status::CloseExplorer => {
                app.sidebar_visible = false;
                context.mode = Mode::Normal
            }
            Status::Quit => break,
        }
        if needs_redraw {
            display.draw(
                &app.buffers[app.active_buffer].buffer,
                &context,
                &app.explorer,
                app.sidebar_visible,
                &app.buffers,
            )?;

            needs_redraw = false;
        }
    }
    terminal::disable_raw_mode()?;
    execute!(
        stdout(),
        event::DisableMouseCapture,
        terminal::EnableLineWrap,
        terminal::LeaveAlternateScreen
    )?;
    Ok(())
}

fn apply_cursor(buffer: &mut Buffer, position: Position) {
    buffer.column = position.line;
    buffer.row = position.col;
}

fn sync_viewport(context: &mut EditorContext, editor_height: usize) {
    context.motion_state.viewport = Viewport {
        top: context.viewport_top,
        height: editor_height,
    };
}

pub fn report(context: &mut EditorContext, error: ResolveError, missing: &str) {
    if error == ResolveError::Failed {
        send_message(context, missing.to_string(), MessageLevel::Error);
    }
}

fn wheel_scroll(buffer: &mut Buffer, context: &mut EditorContext, up: bool) {
    let from = Position::new(buffer.column, buffer.row);
    let motion = if up { Motion::Up } else { Motion::Down };
    if let Ok(MotionResult::Cursor(target)) = resolve(
        buffer,
        from,
        motion,
        None,
        MotionContext::Standalone,
        &mut context.motion_state,
    ) {
        apply_cursor(buffer, target);
    }
}

fn scroll(
    buffer: &mut Buffer,
    context: &mut EditorContext,
    kind: Scroll,
    count: usize,
    editor_height: usize,
) {
    let last = buffer.line_count().saturating_sub(1);
    let half = (editor_height / 2).max(1);
    let line = buffer.column;
    let (top, target) = match kind {
        Scroll::PageDown => {
            let top = (context.viewport_top + editor_height * count).min(last);
            (top, top)
        }
        Scroll::PageUp => {
            let top = context.viewport_top.saturating_sub(editor_height * count);
            (top, (top + editor_height - 1).min(last).min(line))
        }
        Scroll::HalfDown => {
            let step = half * count;
            (
                (context.viewport_top + step).min(last),
                (line + step).min(last),
            )
        }
        Scroll::HalfUp => {
            let step = half * count;
            (
                context.viewport_top.saturating_sub(step),
                line.saturating_sub(step),
            )
        }
    };
    context.viewport_top = top;
    context.motion_state.desired = None;
    let len = buffer.lines[target].chars().count();
    apply_cursor(
        buffer,
        Position::new(target, buffer.row.min(len.saturating_sub(1))),
    );
}

fn run_command(
    buffer: &mut Buffer,
    context: &mut EditorContext,
    command: Command,
    editor_height: usize,
    recorder: &mut UndoRecorder,
    tree: &mut UndoTree,
) {
    sync_viewport(context, editor_height);
    let from = Position::new(buffer.column, buffer.row);

    match command {
        Command::Motion {
            count,
            operator: None,
            motion,
            ..
        } => match resolve(
            buffer,
            from,
            motion,
            count,
            MotionContext::Standalone,
            &mut context.motion_state,
        ) {
            Ok(MotionResult::Cursor(target)) => apply_cursor(buffer, target),
            Ok(MotionResult::Operator(_)) => {}
            Err(error) => match motion {
                Motion::Mark(_) | Motion::MarkLine(_) => report(context, error, "Mark not set"),
                Motion::SearchNext
                | Motion::SearchPrev
                | Motion::SearchWordForward
                | Motion::SearchWordBackward => report(context, error, "Pattern not found"),
                _ => {}
            },
        },
        Command::Motion {
            count,
            operator: Some(operator),
            direction,
            motion,
        } => {
            let result = resolve(
                buffer,
                from,
                motion,
                count,
                MotionContext::WithOperator(operator),
                &mut context.motion_state,
            );
            if let Ok(MotionResult::Operator(target)) = result
                && let Ok(target) = finalize_target(buffer, operator, target)
            {
                finish_operator(
                    buffer,
                    context,
                    OperatorExecution {
                        operator,
                        direction,
                        target,
                        from,
                    },
                    recorder,
                    tree,
                );
            }
        }
        Command::Lines {
            count,
            operator,
            direction,
        } => {
            let target = lines_target(buffer, from, count);
            finish_operator(
                buffer,
                context,
                OperatorExecution {
                    operator,
                    direction,
                    target,
                    from,
                },
                recorder,
                tree,
            );
        }
        Command::SetMark(name) => {
            if mark::set(&mut context.motion_state, name, from).is_err() {
                send_message(context, "Invalid mark".to_string(), MessageLevel::Error);
            }
        }
        Command::Search { forward } => {
            context.current_message = None;
            set_search(context, forward);
        }
        Command::Scroll { kind, count } => {
            scroll(buffer, context, kind, count.unwrap_or(1), editor_height)
        }
        Command::Undo { count } => {
            let steps = count.unwrap_or(1);
            let undo_plan = plan_undo(tree, steps);
            let modify = apply_undo_steps(buffer, tree, &undo_plan);
            let outcome = format_outcome(&modify);

            send_message(context, outcome, MessageLevel::Success);
        }
        Command::Redo { count } => {
            let steps = count.unwrap_or(1);
            let redo_plan = plan_redo(tree, steps);
            let modify = apply_redo_steps(buffer, tree, &redo_plan);
            let outcome = format_outcome(&modify);

            send_message(context, outcome, MessageLevel::Success);
        }
        Command::UndoPrev { count } => {
            let steps = count.unwrap_or(1);
            let mut outcome = UndoOutcome::AlreadyAtOldest;

            for _ in 0..steps {
                let Some(target) = find_by_prev_seq(tree) else {
                    break;
                };
                let plan = plan_transition(tree, target);
                outcome = apply_plan(buffer, tree, &plan.undo, &plan.redo);
            }

            let outcome = format_outcome(&outcome);
            send_message(context, outcome, MessageLevel::Success);
        }
        Command::UndoNext { count } => {
            let steps = count.unwrap_or(1);
            let mut outcome = UndoOutcome::AlreadyAtNewest;

            for _ in 0..steps {
                let Some(target) = find_by_next_seq(tree) else {
                    break;
                };
                let plan = plan_transition(tree, target);
                outcome = apply_plan(buffer, tree, &plan.undo, &plan.redo);
            }

            let outcome = format_outcome(&outcome);
            send_message(context, outcome, MessageLevel::Success);
        }
        Command::ReplaceChar { count, target } => {
            replace_chars(buffer, from, count, target);
        }
        Command::JoinLine { count } => {
            join_lines(buffer, from, count);
        }
    }
}

struct OperatorExecution {
    operator: Operator,
    direction: Option<IndentDirection>,
    target: Target,
    from: Position,
}

fn finish_operator(
    buffer: &mut Buffer,
    context: &mut EditorContext,
    exec: OperatorExecution,
    recorder: &mut UndoRecorder,
    tree: &mut UndoTree,
) {
    let applied = apply(
        buffer,
        &mut context.motion_state,
        exec.operator,
        exec.direction,
        exec.target,
        exec.from,
        recorder,
    );
    apply_cursor(buffer, applied.cursor);
    if applied.register.is_some() {
        context.register = applied.register;
    }
    if applied.insert {
        context.mode = Mode::Insert;
    } else {
        recorder.sync(buffer, tree);
    }
}

fn normal_key(
    buffer: &mut Buffer,
    context: &mut EditorContext,
    key: Key,
    editor_height: usize,
    recorder: &mut UndoRecorder,
    tree: &mut UndoTree,
) -> Option<Status> {
    if context.parser.is_idle() {
        if context.pending_space {
            context.pending_space = false;
            context.pending_keys.clear();
            if key == Key::Char('e') {
                return Some(Status::OpenExplorer);
            }
            return None;
        }
        match key {
            Key::Char(' ') => {
                context.pending_space = true;
                context.pending_keys = " ".to_string();
                return None;
            }
            Key::Char('a') => {
                insert_forward(buffer, context);
                recorder.begin(buffer);
                return None;
            }
            Key::Char('i') => {
                insert_backward(context);
                recorder.begin(buffer);
                return None;
            }
            Key::Char(':') => {
                context.current_message = None;
                set_command(context);
                return None;
            }
            _ => {}
        }
    }
    if let Key::Char(c @ ('o' | 'O')) = key
        && context.parser.accepts_open_line()
    {
        context.counter = context.parser.pending_count().unwrap_or(1);
        context.parser.reset();
        context.pending_keys.clear();
        if c == 'O' {
            open_line_above(buffer, context);
        } else {
            open_line_below(buffer, context);
        }
        return None;
    }
    match context.parser.feed(key) {
        Parsed::Incomplete => match key {
            Key::Char(c) => context.pending_keys.push(c),
            Key::Ctrl(c) => context
                .pending_keys
                .push_str(&format!("^{}", c.to_ascii_uppercase())),
            _ => {}
        },
        Parsed::Complete(command) => {
            context.pending_keys.clear();
            run_command(buffer, context, command, editor_height, recorder, tree);
        }
        _ => context.pending_keys.clear(),
    }
    None
}

fn run_search(
    buffer: &mut Buffer,
    context: &mut EditorContext,
    pattern: &str,
    forward: bool,
    editor_height: usize,
) {
    sync_viewport(context, editor_height);
    let position = Position::new(buffer.column, buffer.row);

    match search::start(
        buffer,
        position,
        pattern,
        forward,
        1,
        &mut context.motion_state,
    ) {
        Ok(output) => {
            mark::record_jump(&mut context.motion_state, position);
            apply_cursor(buffer, cursor_after(buffer, &output));
        }
        Err(error) => report(context, error, "Pattern not found"),
    }
}

fn same_file(first: &Path, second: &Path) -> bool {
    first == second
        || std::fs::canonicalize(first)
            .is_ok_and(|first| std::fs::canonicalize(second).is_ok_and(|second| first == second))
}

fn unsaved_changes(
    buffers: &[OpenBuffer],
    active_buffer: usize,
    context: &mut EditorContext,
) -> bool {
    if buffers[active_buffer].buffer.modified {
        report(
            context,
            ResolveError::Failed,
            "No write since last change (add ! to override)",
        );
        return true;
    }

    let Some(open) = buffers.iter().find(|open| open.buffer.modified) else {
        return false;
    };

    let name = open
        .path
        .as_ref()
        .map_or("[No Name]".to_string(), |path| path.display().to_string());
    report(
        context,
        ResolveError::Failed,
        &format!("No write since last change for buffer \"{name}\""),
    );
    true
}

fn file_info(path: &Path, buffer: &Buffer) -> String {
    match std::fs::metadata(path) {
        Ok(metadata) => format!(
            "\"{}\" {}L, {}B",
            path.display(),
            buffer.line_count(),
            metadata.len()
        ),
        Err(_) => format!("\"{}\" [New]", path.display()),
    }
}

fn open_file(
    buffers: &mut Vec<OpenBuffer>,
    active_buffer: &mut usize,
    context: &mut EditorContext,
    path: PathBuf,
) -> bool {
    let existing = buffers.iter().position(|open_buffer| {
        open_buffer
            .path
            .as_ref()
            .is_some_and(|open_path| same_file(open_path, &path))
    });

    let opened = match existing {
        Some(index) => {
            *active_buffer = index;
            true
        }
        None => match buffer::fetch(path.to_string_lossy().as_ref()) {
            Ok(buffer) => {
                buffers.push(OpenBuffer {
                    path: Some(path.clone()),
                    buffer,
                    undo_tree: UndoTree::new(true),
                    undo_recorder: UndoRecorder::default(),
                });
                *active_buffer = buffers.len() - 1;
                true
            }
            Err(error) => {
                send_message(
                    context,
                    format!("Cannot open file: {error}"),
                    MessageLevel::Error,
                );
                false
            }
        },
    };
    if opened {
        context.file_path = buffers[*active_buffer].path.clone();
    }
    opened
}

fn reload(buffer: &mut Buffer, path: &Path) -> std::io::Result<()> {
    let mut fresh = buffer::fetch(path.to_string_lossy().as_ref())?;
    fresh.column = buffer.column.min(fresh.line_count() - 1);
    fresh.row = buffer.row.min(
        fresh
            .char_count(fresh.column)
            .unwrap_or(0)
            .saturating_sub(1),
    );
    *buffer = fresh;
    Ok(())
}

fn edit(
    buffers: &mut Vec<OpenBuffer>,
    active_buffer: &mut usize,
    context: &mut EditorContext,
    path: Option<String>,
    force: bool,
    editor_height: usize,
) {
    set_normal(context);

    let current = buffers[*active_buffer].path.clone();
    let Some(target) = path.map(PathBuf::from).or_else(|| current.clone()) else {
        report(context, ResolveError::Failed, "No file name");
        return;
    };

    if buffers[*active_buffer].buffer.modified && !force {
        report(
            context,
            ResolveError::Failed,
            "No write since last change (add ! to override)",
        );
        return;
    }

    if current
        .as_ref()
        .is_some_and(|current| same_file(current, &target))
    {
        if let Err(error) = reload(&mut buffers[*active_buffer].buffer, &target) {
            send_message(
                context,
                format!("Cannot open file: {error}"),
                MessageLevel::Error,
            );
            return;
        }
        buffers[*active_buffer].undo_tree = UndoTree::new(true);
        buffers[*active_buffer].undo_recorder = UndoRecorder::default();
    } else {
        let previous = *active_buffer;
        if !open_file(buffers, active_buffer, context, target.clone()) {
            return;
        }
        if force
            && let Some(previous_path) = current
            && let Ok(fresh) = buffer::fetch(previous_path.to_string_lossy().as_ref())
        {
            buffers[previous].buffer = fresh;
            buffers[previous].undo_tree = UndoTree::new(true);
            buffers[previous].undo_recorder = UndoRecorder::default();
        }
    }

    let info = file_info(&target, &buffers[*active_buffer].buffer);
    send_message(context, info, MessageLevel::Success);
    update_viewport(&buffers[*active_buffer].buffer, context, editor_height);
}

fn manager(
    queue: &mut VecDeque<Action>,
    buffers: &mut Vec<OpenBuffer>,
    active_buffer: &mut usize,
    context: &mut EditorContext,
    explorer: &mut Explorer,
    editor_height: usize,
) -> std::io::Result<Status> {
    let Some(first) = queue.pop_front() else {
        return Ok(Continue);
    };

    match context.mode {
        Mode::Normal => {
            let open = &mut buffers[*active_buffer];
            if let Action::NormalKey(key) = first
                && let Some(status) = normal_key(
                    &mut open.buffer,
                    context,
                    key,
                    editor_height,
                    &mut open.undo_recorder,
                    &mut open.undo_tree,
                )
            {
                return Ok(status);
            }
        }
        Mode::Insert => {
            let open = &mut buffers[*active_buffer];
            match first {
                Action::InsertChar(char) => {
                    insert_char(char, &mut open.buffer, &mut open.undo_recorder)
                }
                Action::SetNormal => {
                    set_normal(context);
                    open.undo_recorder.sync(&open.buffer, &mut open.undo_tree);
                }
                Action::RemoveChar => remove_char(&mut open.buffer, &mut open.undo_recorder),
                Action::InserNewLine => insert_newline(&mut open.buffer, &mut open.undo_recorder),
                _ => {}
            }
        }
        Mode::Command => {
            let lines = &mut buffers[*active_buffer].buffer;
            match first {
                Action::EscCommand => set_normal(context),
                Action::InsertChar(char) => context.command_buffer.push(char),
                Action::RemoveChar => {
                    context.command_buffer.pop();
                }
                Action::SendCommand => {
                    if let Some(forward) = context.search_forward {
                        let pattern = context.command_buffer.clone();
                        let prefix = if forward { '/' } else { '?' };
                        set_normal(context);
                        context.search_line = Some(format!("{prefix}{pattern}"));
                        run_search(lines, context, &pattern, forward, editor_height);
                        return Ok(Status::Continue);
                    }

                    if context.savedialog {
                        let path = std::path::Path::new(&context.command_buffer);

                        match save(lines, path) {
                            Ok(()) => {
                                context.file_path = Some(path.to_path_buf());
                                buffers[*active_buffer].path = Some(path.to_path_buf());
                                buffers[*active_buffer].undo_tree.mark_saved();
                                context.command_buffer.clear();
                                context.savedialog = false;
                                set_normal(context);

                                if context.quit_after_save {
                                    context.quit_after_save = false;
                                    if unsaved_changes(buffers, *active_buffer, context) {
                                        return Ok(Status::Continue);
                                    }
                                    return Ok(Status::Quit);
                                }
                                send_message(
                                    context,
                                    "File Saved.".to_string(),
                                    MessageLevel::Success,
                                );
                                return Ok(Status::Continue);
                            }
                            Err(error) => {
                                send_message(
                                    context,
                                    format!("Cannot save file: {error}"),
                                    MessageLevel::Error,
                                );
                                return Ok(Status::Continue);
                            }
                        }
                    }

                    let command = match parser::parse(context.command_buffer.as_str()) {
                        parser::Command::Edit(path) => {
                            edit(buffers, active_buffer, context, path, false, editor_height);
                            return Ok(Status::Continue);
                        }
                        parser::Command::ForceEdit(path) => {
                            edit(buffers, active_buffer, context, path, true, editor_height);
                            return Ok(Status::Continue);
                        }
                        command => command,
                    };
                    let needs_filename = matches!(
                        &command,
                        parser::Command::Write(None) | parser::Command::WriteQuit(None)
                    );

                    if needs_filename && context.file_path.is_none() {
                        context.quit_after_save =
                            matches!(&command, parser::Command::WriteQuit(None));

                        context.savedialog = true;
                        context.command_buffer.clear();
                        return Ok(Status::Continue);
                    }

                    let is_write = matches!(&command, parser::Command::Write(_));
                    let is_saving = matches!(
                        &command,
                        parser::Command::Write(_) | parser::Command::WriteQuit(_)
                    );
                    let is_undo = matches!(
                        &command,
                        parser::Command::Undo(_)
                            | parser::Command::Earlier(_)
                            | parser::Command::Later(_)
                            | parser::Command::UndoList
                            | parser::Command::Wundo(_)
                            | parser::Command::Rundo(_)
                    );
                    let force = matches!(&command, parser::Command::ForceQuit);
                    let open = &mut buffers[*active_buffer];
                    let status = match executor::execute(
                        command,
                        &mut open.buffer,
                        context,
                        &mut open.undo_tree,
                    ) {
                        Ok(status) => status,
                        Err(error) => {
                            set_normal(context);
                            send_message(
                                context,
                                format!("Cannot save file: {error}"),
                                MessageLevel::Error,
                            );
                            return Ok(Status::Continue);
                        }
                    };

                    if is_undo {
                        set_normal(context);
                    }

                    if is_saving {
                        buffers[*active_buffer].path = context.file_path.clone();
                        if !buffers[*active_buffer].buffer.modified {
                            buffers[*active_buffer].undo_tree.mark_saved();
                        }
                    }

                    if is_write {
                        set_normal(context);
                        send_message(context, "File Saved.".to_string(), MessageLevel::Success);
                        buffers[*active_buffer].path = context.file_path.clone();
                    }

                    if matches!(status, Status::Quit)
                        && !force
                        && unsaved_changes(buffers, *active_buffer, context)
                    {
                        set_normal(context);
                        return Ok(Status::Continue);
                    }

                    return Ok(status);
                }
                _ => {}
            }
        }
        Mode::Explorer => match first {
            Action::SetNormal => {
                set_normal(context);
                return Ok(Status::CloseExplorer);
            }
            Action::ExplorerDown => explorer.explorer_down(),
            Action::ExplorerUp => explorer.explorer_up(),
            Action::EnterFile => {
                if explorer.entries[explorer.selected].is_dir {
                    explorer.explorer_toggle()
                } else {
                    let path = explorer.entries[explorer.selected].path.clone();
                    open_file(buffers, active_buffer, context, path);
                }
            }
            _ => {}
        },
    }
    update_viewport(&buffers[*active_buffer].buffer, context, editor_height);
    Ok(Continue)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(text: &[&str]) -> (Buffer, EditorContext) {
        let buffer = Buffer {
            lines: text.iter().map(|s| s.to_string()).collect(),
            row: 0,
            column: 0,
            modified: false,
            ending: crate::editor::buffer::LineEnding::Lf,
            final_newline: false,
        };
        let context = EditorContext {
            mode: Mode::Normal,
            command_buffer: String::new(),
            file_path: None,
            current_message: None,
            savedialog: false,
            quit_after_save: false,
            viewport_top: 0,
            search_forward: None,
            motion_state: crate::normal::motion::MotionState::default(),
            parser: Parser::default(),
            pending_space: false,
            register: None,
            search_line: None,
            pending_keys: String::new(),
            counter: 0,
        };
        (buffer, context)
    }

    fn keys(buffer: &mut Buffer, context: &mut EditorContext, input: &str) {
        let mut recorder = UndoRecorder::default();
        let mut tree = UndoTree::new(true);
        for c in input.chars() {
            normal_key(buffer, context, Key::Char(c), 10, &mut recorder, &mut tree);
        }
    }

    fn at(buffer: &Buffer) -> (usize, usize) {
        (buffer.column, buffer.row)
    }

    fn sample() -> Vec<&'static str> {
        vec!["alpha beta gamma", "  delta", "", "epsilon zeta", "eta"]
    }

    #[test]
    fn word_motions_move_cursor() {
        let (mut b, mut c) = setup(&sample());
        keys(&mut b, &mut c, "w");
        assert_eq!(at(&b), (0, 6));
        keys(&mut b, &mut c, "2w");
        assert_eq!(at(&b), (1, 2));
        keys(&mut b, &mut c, "b");
        assert_eq!(at(&b), (0, 11));
        keys(&mut b, &mut c, "e");
        assert_eq!(at(&b), (0, 15));
    }

    #[test]
    fn line_motions() {
        let (mut b, mut c) = setup(&sample());
        keys(&mut b, &mut c, "$");
        assert_eq!(at(&b), (0, 15));
        keys(&mut b, &mut c, "0");
        assert_eq!(at(&b), (0, 0));
        keys(&mut b, &mut c, "j");
        keys(&mut b, &mut c, "^");
        assert_eq!(at(&b), (1, 2));
    }

    #[test]
    fn vertical_keeps_desired_column() {
        let (mut b, mut c) = setup(&sample());
        keys(&mut b, &mut c, "$");
        keys(&mut b, &mut c, "j");
        assert_eq!(at(&b), (1, 6));
        keys(&mut b, &mut c, "j");
        assert_eq!(at(&b), (2, 0));
        keys(&mut b, &mut c, "j");
        assert_eq!(at(&b), (3, 11));
    }

    #[test]
    fn goto_motions() {
        let (mut b, mut c) = setup(&sample());
        keys(&mut b, &mut c, "G");
        assert_eq!(at(&b).0, 4);
        keys(&mut b, &mut c, "1G");
        assert_eq!(at(&b).0, 0);
        keys(&mut b, &mut c, "3G");
        assert_eq!(at(&b).0, 2);
    }

    #[test]
    fn double_backtick_toggles() {
        let (mut b, mut c) = setup(&sample());
        keys(&mut b, &mut c, "G");
        assert_eq!(at(&b).0, 4);
        keys(&mut b, &mut c, "``");
        assert_eq!(at(&b), (0, 0));
        keys(&mut b, &mut c, "``");
        assert_eq!(at(&b).0, 4);
    }

    #[test]
    fn find_repeat_and_reverse() {
        let (mut b, mut c) = setup(&["a-b-c-d"]);
        keys(&mut b, &mut c, "f-");
        assert_eq!(at(&b), (0, 1));
        keys(&mut b, &mut c, ";");
        assert_eq!(at(&b), (0, 3));
        keys(&mut b, &mut c, ",");
        assert_eq!(at(&b), (0, 1));
        keys(&mut b, &mut c, "t-");
        assert_eq!(at(&b), (0, 2));
    }

    #[test]
    fn marks_set_and_jump() {
        let (mut b, mut c) = setup(&sample());
        keys(&mut b, &mut c, "w");
        keys(&mut b, &mut c, "ma");
        keys(&mut b, &mut c, "G");
        keys(&mut b, &mut c, "'a");
        assert_eq!(at(&b), (0, 0));
        keys(&mut b, &mut c, "G`a");
        assert_eq!(at(&b), (0, 6));
    }

    #[test]
    fn missing_mark_reports() {
        let (mut b, mut c) = setup(&sample());
        keys(&mut b, &mut c, "`z");
        assert_eq!(at(&b), (0, 0));
        assert!(c.current_message.is_some());
    }

    #[test]
    fn delete_word() {
        let (mut b, mut c) = setup(&sample());
        keys(&mut b, &mut c, "dw");
        assert_eq!(b.lines[0], "beta gamma");
        assert_eq!(at(&b), (0, 0));
        assert!(b.modified);
        assert_eq!(c.register.as_ref().unwrap().text, "alpha ");
    }

    #[test]
    fn delete_line_and_count() {
        let (mut b, mut c) = setup(&sample());
        keys(&mut b, &mut c, "dd");
        assert_eq!(b.lines.len(), 4);
        assert_eq!(b.lines[0], "  delta");
        assert_eq!(at(&b), (0, 2));
        keys(&mut b, &mut c, "2dd");
        assert_eq!(b.lines, vec!["epsilon zeta", "eta"]);
    }

    #[test]
    fn delete_lines_clamped_at_end() {
        let (mut b, mut c) = setup(&["a", "b", "c"]);
        keys(&mut b, &mut c, "j");
        keys(&mut b, &mut c, "9dd");
        assert_eq!(b.lines, vec!["a"]);
        assert_eq!(at(&b).0, 0);
    }

    #[test]
    fn change_word_enters_insert() {
        let (mut b, mut c) = setup(&sample());
        keys(&mut b, &mut c, "cw");
        assert_eq!(b.lines[0], " beta gamma");
        assert!(matches!(c.mode, Mode::Insert));
        assert_eq!(at(&b), (0, 0));
    }

    #[test]
    fn yank_line_keeps_buffer() {
        let (mut b, mut c) = setup(&sample());
        keys(&mut b, &mut c, "w");
        keys(&mut b, &mut c, "yy");
        assert_eq!(b.lines.len(), 5);
        assert!(!b.modified);
        assert_eq!(at(&b), (0, 6));
        let r = c.register.as_ref().unwrap();
        assert!(r.linewise);
        assert_eq!(r.text, "alpha beta gamma\n");
    }

    #[test]
    fn indent_lines() {
        let (mut b, mut c) = setup(&["a", "b"]);
        keys(&mut b, &mut c, ">>");
        assert_eq!(b.lines[0], "    a");
        keys(&mut b, &mut c, "<<");
        assert_eq!(b.lines[0], "a");
        keys(&mut b, &mut c, "2>>");
        assert_eq!(b.lines, vec!["    a", "    b"]);
    }

    #[test]
    fn operator_failure_cancels() {
        let (mut b, mut c) = setup(&["abc"]);
        keys(&mut b, &mut c, "dfz");
        assert_eq!(b.lines[0], "abc");
        keys(&mut b, &mut c, "x");
        assert!(c.parser.is_idle());
    }

    #[test]
    fn scroll_moves_viewport_and_cursor() {
        let text: Vec<String> = (0..50).map(|i| format!("line {i}")).collect();
        let refs: Vec<&str> = text.iter().map(|s| s.as_str()).collect();
        let (mut b, mut c) = setup(&refs);
        let mut recorder = UndoRecorder::default();
        let mut tree = UndoTree::new(true);
        normal_key(&mut b, &mut c, Key::Ctrl('d'), 10, &mut recorder, &mut tree);
        assert_eq!(c.viewport_top, 5);
        assert_eq!(at(&b).0, 5);
        normal_key(&mut b, &mut c, Key::Ctrl('f'), 10, &mut recorder, &mut tree);
        assert_eq!(c.viewport_top, 15);
        assert_eq!(at(&b).0, 15);
        normal_key(&mut b, &mut c, Key::Ctrl('u'), 10, &mut recorder, &mut tree);
        assert_eq!(c.viewport_top, 10);
        assert_eq!(at(&b).0, 10);
        normal_key(&mut b, &mut c, Key::Ctrl('b'), 10, &mut recorder, &mut tree);
        assert_eq!(c.viewport_top, 0);
        assert!(at(&b).0 <= 9);
    }

    #[test]
    fn space_e_opens_explorer() {
        let (mut b, mut c) = setup(&["x"]);
        let mut recorder = UndoRecorder::default();
        let mut tree = UndoTree::new(true);
        assert!(normal_key(&mut b, &mut c, Key::Char(' '), 10, &mut recorder, &mut tree).is_none());
        assert!(matches!(
            normal_key(&mut b, &mut c, Key::Char('e'), 10, &mut recorder, &mut tree),
            Some(Status::OpenExplorer)
        ));
    }

    #[test]
    fn colon_and_slash_switch_mode() {
        let (mut b, mut c) = setup(&["x"]);
        keys(&mut b, &mut c, ":");
        assert!(matches!(c.mode, Mode::Command));
        let (mut b, mut c) = setup(&["x"]);
        keys(&mut b, &mut c, "/");
        assert!(matches!(c.mode, Mode::Command));
        assert_eq!(c.search_forward, Some(true));
    }

    #[test]
    fn search_line_persists_after_confirm() {
        let (mut b, mut c) = setup(&["one two", "three two"]);
        keys(&mut b, &mut c, "/");
        c.command_buffer = "two".to_string();
        let forward = c.search_forward.unwrap();
        let pattern = c.command_buffer.clone();
        set_normal(&mut c);
        c.search_line = Some(format!("/{pattern}"));
        run_search(&mut b, &mut c, &pattern, forward, 10);
        assert_eq!(c.search_line.as_deref(), Some("/two"));
        keys(&mut b, &mut c, ":");
        assert!(c.search_line.is_none());
    }

    #[test]
    fn real_search_moves_cursor() {
        let (mut b, mut c) = setup(&["one two", "three two"]);
        run_search(&mut b, &mut c, "two", true, 10);
        assert_eq!(at(&b), (0, 4));
    }

    #[test]
    fn pending_keys_track_and_clear() {
        let (mut b, mut c) = setup(&["one two", "three"]);
        keys(&mut b, &mut c, "2");
        assert_eq!(c.pending_keys, "2");
        keys(&mut b, &mut c, "d");
        assert_eq!(c.pending_keys, "2d");
        keys(&mut b, &mut c, "2");
        assert_eq!(c.pending_keys, "2d2");
        keys(&mut b, &mut c, "w");
        assert_eq!(c.pending_keys, "");
    }

    #[test]
    fn pending_keys_clear_on_cancel() {
        let (mut b, mut c) = setup(&["one two"]);
        let mut recorder = UndoRecorder::default();
        let mut tree = UndoTree::new(true);
        keys(&mut b, &mut c, "d");
        assert_eq!(c.pending_keys, "d");
        normal_key(&mut b, &mut c, Key::Esc, 10, &mut recorder, &mut tree);
        assert_eq!(c.pending_keys, "");
    }

    fn temp_file(name: &str, content: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("rusk_{}_{name}", std::process::id()));
        std::fs::write(&path, content).unwrap();
        path
    }

    fn open(path: &Path) -> (Vec<OpenBuffer>, EditorContext) {
        let (_, mut c) = setup(&[""]);
        c.file_path = Some(path.to_path_buf());
        let buffers = vec![OpenBuffer {
            path: Some(path.to_path_buf()),
            buffer: buffer::fetch(path.to_str().unwrap()).unwrap(),
            undo_tree: UndoTree::new(true),
            undo_recorder: UndoRecorder::default(),
        }];
        (buffers, c)
    }

    #[test]
    fn parse_edit_commands() {
        assert_eq!(parser::parse("e"), parser::Command::Edit(None));
        assert_eq!(
            parser::parse("e foo.txt"),
            parser::Command::Edit(Some("foo.txt".to_string()))
        );
        assert_eq!(parser::parse("e!"), parser::Command::ForceEdit(None));
    }

    #[test]
    fn edit_refuses_modified_buffer() {
        let path = temp_file("edit_refuses", "one\ntwo\n");
        let (mut buffers, mut c) = open(&path);
        let mut active = 0;
        buffers[0].buffer.lines[0] = "changed".to_string();
        buffers[0].buffer.modified = true;
        edit(&mut buffers, &mut active, &mut c, None, false, 10);
        assert_eq!(buffers[0].buffer.lines[0], "changed");
        assert!(buffers[0].buffer.modified);
        assert!(matches!(c.mode, Mode::Normal));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn force_edit_reloads_from_disk() {
        let path = temp_file("force_reload", "one\ntwo\n");
        let (mut buffers, mut c) = open(&path);
        let mut active = 0;
        buffers[0].buffer.lines.push("three".to_string());
        buffers[0].buffer.column = 2;
        buffers[0].buffer.row = 4;
        buffers[0].buffer.modified = true;
        edit(&mut buffers, &mut active, &mut c, None, true, 10);
        assert_eq!(buffers[0].buffer.lines, vec!["one", "two"]);
        assert!(!buffers[0].buffer.modified);
        assert_eq!(at(&buffers[0].buffer), (1, 2));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn edit_opens_other_file() {
        let path = temp_file("edit_first", "one\n");
        let other = temp_file("edit_other", "other\n");
        let (mut buffers, mut c) = open(&path);
        let mut active = 0;
        edit(
            &mut buffers,
            &mut active,
            &mut c,
            Some(other.to_string_lossy().to_string()),
            false,
            10,
        );
        assert_eq!(active, 1);
        assert_eq!(buffers[1].buffer.lines, vec!["other"]);
        assert_eq!(c.file_path, Some(other.clone()));
        edit(
            &mut buffers,
            &mut active,
            &mut c,
            Some(path.to_string_lossy().to_string()),
            false,
            10,
        );
        assert_eq!(active, 0);
        assert_eq!(buffers.len(), 2);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(other).unwrap();
    }

    #[test]
    fn force_edit_other_file_discards_changes() {
        let path = temp_file("force_first", "one\n");
        let other = temp_file("force_other", "other\n");
        let (mut buffers, mut c) = open(&path);
        let mut active = 0;
        buffers[0].buffer.lines[0] = "changed".to_string();
        buffers[0].buffer.modified = true;
        edit(
            &mut buffers,
            &mut active,
            &mut c,
            Some(other.to_string_lossy().to_string()),
            true,
            10,
        );
        assert_eq!(active, 1);
        assert_eq!(buffers[0].buffer.lines, vec!["one"]);
        assert!(!buffers[0].buffer.modified);
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(other).unwrap();
    }

    #[test]
    fn edit_without_file_name_fails() {
        let (b, mut c) = setup(&["text"]);
        let mut buffers = vec![OpenBuffer {
            path: None,
            buffer: b,
            undo_tree: UndoTree::new(true),
            undo_recorder: UndoRecorder::default(),
        }];
        let mut active = 0;
        edit(&mut buffers, &mut active, &mut c, None, false, 10);
        assert_eq!(buffers.len(), 1);
        assert_eq!(buffers[0].buffer.lines, vec!["text"]);
    }

    #[test]
    fn unsaved_changes_checks_every_buffer() {
        let path = temp_file("unsaved_first", "one\n");
        let other = temp_file("unsaved_other", "other\n");
        let (mut buffers, mut c) = open(&path);
        buffers.push(OpenBuffer {
            path: Some(other.clone()),
            buffer: buffer::fetch(other.to_str().unwrap()).unwrap(),
            undo_tree: UndoTree::new(true),
            undo_recorder: UndoRecorder::default(),
        });
        assert!(!unsaved_changes(&buffers, 0, &mut c));
        buffers[1].buffer.modified = true;
        assert!(unsaved_changes(&buffers, 0, &mut c));
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(other).unwrap();
    }

    #[test]
    fn write_other_file_keeps_modified() {
        let path = temp_file("write_first", "one\n");
        let other = temp_file("write_other", "");
        let (mut buffers, mut c) = open(&path);
        buffers[0].buffer.modified = true;
        let command = parser::Command::Write(Some(other.to_string_lossy().to_string()));
        let open = &mut buffers[0];
        executor::execute(command, &mut open.buffer, &mut c, &mut open.undo_tree).unwrap();
        assert!(buffers[0].buffer.modified);
        assert_eq!(c.file_path, Some(path.clone()));
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(other).unwrap();
    }

    #[test]
    fn write_names_unnamed_buffer() {
        let other = temp_file("write_unnamed", "");
        let (mut b, mut c) = setup(&["text"]);
        let mut tree = UndoTree::new(true);
        b.modified = true;
        let command = parser::Command::Write(Some(other.to_string_lossy().to_string()));
        executor::execute(command, &mut b, &mut c, &mut tree).unwrap();
        assert!(!b.modified);
        assert_eq!(c.file_path, Some(other.clone()));
        std::fs::remove_file(other).unwrap();
    }

    #[test]
    fn write_error_keeps_buffer() {
        let (mut b, mut c) = setup(&["text"]);
        let mut tree = UndoTree::new(true);
        b.modified = true;
        let command = parser::Command::Write(Some("/rusk_missing_dir/file".to_string()));
        assert!(executor::execute(command, &mut b, &mut c, &mut tree).is_err());
        assert!(b.modified);
    }
}
