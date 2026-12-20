#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Quit,
    ForceQuit,
    Write(Option<String>),
    WriteQuit(Option<String>),
    Edit(Option<String>),
    ForceEdit(Option<String>),
    Undo(usize),
    Wundo(Option<String>),
    Rundo(Option<String>),
    UndoList,
    Earlier(Option<String>),
    Later(Option<String>),
    Unknown,
}

pub fn parse(input: &str) -> Command {
    let mut parts = input.split_whitespace();

    let Some(name) = parts.next() else {
        return Command::Unknown;
    };

    let arg = parts.next().map(String::from);

    match name {
        "q" if arg.is_none() => Command::Quit,
        "q!" if arg.is_none() => Command::ForceQuit,
        "w" => Command::Write(arg),
        "wq" => Command::WriteQuit(arg),
        "e" => Command::Edit(arg),
        "e!" => Command::ForceEdit(arg),
        "undo" | "u" => match arg.and_then(|s| s.parse::<usize>().ok()) {
            Some(n) => Command::Undo(n),
            None => Command::Unknown,
        },
        "wundo" => Command::Wundo(arg),
        "rundo" => Command::Rundo(arg),
        "undolist" if arg.is_none() => Command::UndoList,
        "earlier" => Command::Earlier(arg),
        "later" => Command::Later(arg),
        _ => Command::Unknown,
    }
}
