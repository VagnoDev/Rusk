use std::io::stdout;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crossterm::execute;

use crate::app::context::EditorContext;
use crate::app::messages::MessageLevel;
use crate::gui::status_bar::send_message;
use crate::io::save::save;
use crate::normal::resolver::ResolveError;
use crate::undo::apply::{UndoOutcome, apply_plan};
use crate::undo::format::format_outcome;
use crate::undo::navigate::{
    find_by_next_seq, find_by_prev_seq, find_by_seq, find_earlier_by_duration,
    find_later_by_duration, plan_transition,
};
use crate::undo::persistence::{hash_buffer, load_undo, save_undo};
use crate::undo::tree::UndoTree;
use crate::{Buffer, Status};
use crate::{report, same_file};

use super::parser::Command;

enum JumpSec {
    Steps(usize),
    Duration(std::time::Duration),
}

pub fn execute(
    command: Command,
    buffer: &mut Buffer,
    context: &mut EditorContext,
    tree: &mut UndoTree,
) -> std::io::Result<Status> {
    match command {
        Command::Quit => {
            if buffer.modified {
                report(
                    context,
                    ResolveError::Failed,
                    "No write since last change (add ! to override)",
                );

                return Ok(Status::Continue);
            }
            Ok(Status::Quit)
        }

        Command::ForceQuit => Ok(Status::Quit),

        Command::Write(command_path) => {
            match command_path {
                Some(new_path) => save_as(buffer, context, &new_path)?,
                None => {
                    if let Some(path) = context.file_path.as_ref() {
                        save(buffer, path)?;
                    }
                }
            }
            execute!(stdout(), crossterm::cursor::Hide)?;
            Ok(Status::Continue)
        }

        Command::WriteQuit(command_path) => {
            match command_path {
                Some(new_path) => save_as(buffer, context, &new_path)?,
                None => {
                    if let Some(path) = context.file_path.as_ref() {
                        save(buffer, path)?;
                    }
                }
            }

            Ok(Status::Quit)
        }

        Command::Undo(seq) => {
            match find_by_seq(tree, seq) {
                Some(target) => {
                    let plan = plan_transition(tree, target);
                    let outcome = apply_plan(buffer, tree, &plan.undo, &plan.redo);
                    report(context, ResolveError::Failed, &format_outcome(&outcome));
                }
                None => {
                    report(context, ResolveError::Failed, "Undo state not found");
                }
            }
            Ok(Status::Continue)
        }

        Command::Earlier(arg) => {
            let mut outcome = UndoOutcome::AlreadyAtOldest;

            match parse_jump_spec(arg) {
                JumpSec::Steps(steps) => {
                    for _ in 0..steps {
                        let Some(target) = find_by_prev_seq(tree) else {
                            break;
                        };
                        let plan = plan_transition(tree, target);
                        outcome = apply_plan(buffer, tree, &plan.undo, &plan.redo);
                    }
                }
                JumpSec::Duration(d) => {
                    let find = find_earlier_by_duration(tree, d);

                    match find {
                        Some(target) => {
                            let plan = plan_transition(tree, target);
                            outcome = apply_plan(buffer, tree, &plan.undo, &plan.redo)
                        }
                        None => {
                            outcome = UndoOutcome::AlreadyAtOldest;
                        }
                    }
                }
            }

            report(context, ResolveError::Failed, &format_outcome(&outcome));
            Ok(Status::Continue)
        }

        Command::Later(arg) => {
            let mut outcome = UndoOutcome::AlreadyAtNewest;

            match parse_jump_spec(arg) {
                JumpSec::Steps(steps) => {
                    for _ in 0..steps {
                        let Some(target) = find_by_next_seq(tree) else {
                            break;
                        };
                        let plan = plan_transition(tree, target);
                        outcome = apply_plan(buffer, tree, &plan.undo, &plan.redo);
                    }
                }
                JumpSec::Duration(d) => {
                    let find = find_later_by_duration(tree, d);

                    match find {
                        Some(target) => {
                            let plan = plan_transition(tree, target);
                            outcome = apply_plan(buffer, tree, &plan.undo, &plan.redo)
                        }
                        None => {
                            outcome = UndoOutcome::AlreadyAtNewest;
                        }
                    }
                }
            }

            report(context, ResolveError::Failed, &format_outcome(&outcome));
            Ok(Status::Continue)
        }

        Command::UndoList => {
            let mut lines = Vec::new();
            for id in 0..tree.node_count() {
                let node = tree.node(id);
                let marker = if id == tree.current() { "*" } else { " " };
                lines.push(format!("{marker} #{}", node.seq));
            }
            report(context, ResolveError::Failed, &lines.join(" | "));
            Ok(Status::Continue)
        }

        Command::Wundo(arg) => {
            let path = arg
                .map(PathBuf::from)
                .or_else(|| context.file_path.as_ref().map(|p| default_undo_path(p)));

            match path {
                Some(p) => {
                    let hash = hash_buffer(buffer);
                    let save = save_undo(tree, &p, hash);

                    match save {
                        Ok(()) => {
                            send_message(
                                context,
                                format!("Wrote undo tree to {}", p.display()),
                                MessageLevel::Success,
                            );
                        }
                        Err(e) => {
                            send_message(
                                context,
                                format!("Cannot save undo tree: {e}"),
                                MessageLevel::Error,
                            );
                        }
                    }
                }
                None => {
                    report(context, ResolveError::Failed, "No file name for undo");
                }
            }
            Ok(Status::Continue)
        }

        Command::Rundo(arg) => {
            let path = arg
                .map(PathBuf::from)
                .or_else(|| context.file_path.as_ref().map(|p| default_undo_path(p)));

            match path {
                Some(p) => {
                    let hash = hash_buffer(buffer);
                    let load = load_undo(&p, hash);

                    match load {
                        Ok(loaded) => {
                            *tree = loaded;
                            buffer.modified = tree.is_modified();
                            send_message(
                                context,
                                format!("Loaded undo tree from {}", p.display()),
                                MessageLevel::Success,
                            );
                        }
                        Err(e) => {
                            send_message(
                                context,
                                format!("Cannot load undo tree: {e}"),
                                MessageLevel::Error,
                            );
                        }
                    }
                }
                None => {
                    report(context, ResolveError::Failed, "No file name for undo");
                }
            }
            Ok(Status::Continue)
        }

        Command::Edit(_) | Command::ForceEdit(_) | Command::Unknown => Ok(Status::Continue),
    }
}

fn default_undo_path(file_path: &Path) -> PathBuf {
    let mut path = file_path.as_os_str().to_os_string();
    path.push(".rusk-undo");
    PathBuf::from(path)
}

fn save_as(
    buffer: &mut Buffer,
    context: &mut EditorContext,
    new_path: &str,
) -> std::io::Result<()> {
    let path = Path::new(new_path);
    let modified = buffer.modified;
    save(buffer, path)?;

    match context.file_path.as_ref() {
        None => context.file_path = Some(path.to_path_buf()),
        Some(current) if !same_file(current, path) => buffer.modified = modified,
        Some(_) => {}
    }

    Ok(())
}

fn parse_jump_spec(arg: Option<String>) -> JumpSec {
    match arg {
        Some(s) => {
            let arg = s.trim();

            let multiplier: Option<u64> = match arg.chars().next_back() {
                Some('s') => Some(1),
                Some('m') => Some(60),
                Some('h') => Some(3600),
                Some('d') => Some(86400),
                _ => None,
            };

            match multiplier {
                Some(m) => {
                    let num_part = &arg[..arg.len() - 1];
                    match num_part.parse::<u64>() {
                        Ok(n) if n > 0 => JumpSec::Duration(Duration::from_secs(n * m)),
                        _ => JumpSec::Steps(1),
                    }
                }
                None => {
                    let steps = arg.parse::<usize>().ok().filter(|&n| n > 0).unwrap_or(1);
                    JumpSec::Steps(steps)
                }
            }
        }
        None => JumpSec::Steps(1),
    }
}
