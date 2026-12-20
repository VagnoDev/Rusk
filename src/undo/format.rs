use std::time::SystemTime;

use crate::undo::apply::UndoOutcome;

fn format_relative_time(timestamp: SystemTime) -> String {
    let secs = timestamp.elapsed().unwrap_or_default().as_secs();

    match secs {
        0..=1 => "1 second ago".to_string(),
        2..=59 => format!("{secs} seconds ago"),
        60..=3599 => {
            let mins = secs / 60;
            if mins == 1 {
                "1 minute ago".to_string()
            } else {
                format!("{mins} minutes ago")
            }
        }
        3600..=86399 => {
            let hours = secs / 3600;
            if hours == 1 {
                "1 hour ago".to_string()
            } else {
                format!("{hours} hours ago")
            }
        }
        _ => {
            let days = secs / 86400;
            if days == 1 {
                "1 day ago".to_string()
            } else {
                format!("{days} days ago")
            }
        }
    }
}

pub fn format_outcome(outcome: &UndoOutcome) -> String {
    match outcome {
        UndoOutcome::AlreadyAtOldest => "Already at oldest change".to_string(),
        UndoOutcome::AlreadyAtNewest => "Already at newest change".to_string(),
        UndoOutcome::Applied {
            steps,
            line_delta,
            seq,
            timestamp,
            is_undo,
        } => {
            let action = if *is_undo { "before" } else { "after" };
            let changes = if *steps == 1 {
                "1 change".to_string()
            } else {
                format!("{steps} changes")
            };

            let lines = match line_delta {
                1 => "; 1 more line".to_string(),
                2.. => format!("; {line_delta} more lines"),
                -1 => "; 1 line less".to_string(),
                ..=-2 => format!("; {} lines less", line_delta.abs()),
                0 => String::new(),
            };

            let ago = format_relative_time(*timestamp);
            format!("{changes} ({action} #{seq}, {ago}){lines}")
        }
    }
}
