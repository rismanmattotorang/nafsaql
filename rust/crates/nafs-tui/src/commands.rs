//! Slash commands: what exists, how a typed line is read, and what Tab offers.

/// One command as the help and the completion list show it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spec {
    pub name: &'static str,
    /// What may follow the name, as shown to the person (empty when nothing does).
    pub args: &'static str,
    pub help: &'static str,
}

pub const COMMANDS: &[Spec] = &[
    Spec {
        name: "new",
        args: "",
        help: "Start a new chat",
    },
    Spec {
        name: "chats",
        args: "[words]",
        help: "Open, rename, pin or delete chats; with words, search them",
    },
    Spec {
        name: "rename",
        args: "<title>",
        help: "Rename this chat",
    },
    Spec {
        name: "kb",
        args: "[name|off] [question]",
        help: "Answer from a knowledge base, or search one",
    },
    Spec {
        name: "memory",
        args: "[add <note>]",
        help: "See what is remembered, or add a note",
    },
    Spec {
        name: "files",
        args: "[nafs://…]",
        help: "Browse the context files",
    },
    Spec {
        name: "status",
        args: "",
        help: "Gateway, engines and models",
    },
    Spec {
        name: "model",
        args: "[engine]",
        help: "See the models, or switch the engine",
    },
    Spec {
        name: "mode",
        args: "[auto|quick|thorough]",
        help: "Who answers: routed, System 1 or System 2",
    },
    Spec {
        name: "theme",
        args: "[dark|light|none]",
        help: "Change the colours",
    },
    Spec {
        name: "retry",
        args: "",
        help: "Ask the last question again",
    },
    Spec {
        name: "details",
        args: "",
        help: "Show or hide the steps behind each answer",
    },
    Spec {
        name: "copy",
        args: "",
        help: "Copy the last answer to the clipboard",
    },
    Spec {
        name: "help",
        args: "",
        help: "Keys and commands",
    },
    Spec {
        name: "quit",
        args: "",
        help: "Leave",
    },
];

/// A typed command, read but not yet carried out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Slash {
    New,
    Chats(Option<String>),
    Rename(Option<String>),
    Kb(Option<String>),
    Memory(Option<String>),
    Files(Option<String>),
    Status,
    Model(Option<String>),
    Mode(Option<String>),
    Theme(Option<String>),
    Retry,
    Details,
    Copy,
    Help,
    Quit,
}

pub fn is_command(input: &str) -> bool {
    // "/" then a letter: a path such as "/etc/hosts is…" or a lone "/" in a sentence is still a question.
    let mut c = input.chars();
    c.next() == Some('/') && !input.contains('\n') && {
        let word = input[1..].split_whitespace().next().unwrap_or("");
        !word.contains('/')
    }
}

/// Reads a line that starts with `/`. The error is a sentence to show.
pub fn parse(input: &str) -> Result<Slash, String> {
    let body = input.trim().trim_start_matches('/');
    let (name, rest) = match body.split_once(char::is_whitespace) {
        Some((n, r)) => (n, r.trim()),
        None => (body, ""),
    };
    let arg = (!rest.is_empty()).then(|| rest.to_string());
    let name = name.to_ascii_lowercase();
    let no_arg = |s: Slash| {
        if arg.is_some() {
            Err(format!("/{name} takes nothing after it."))
        } else {
            Ok(s)
        }
    };
    match name.as_str() {
        "new" | "n" => no_arg(Slash::New),
        "chats" | "chat" | "open" | "history" => Ok(Slash::Chats(arg)),
        "rename" | "title" => Ok(Slash::Rename(arg)),
        "kb" | "knowledge" => Ok(Slash::Kb(arg)),
        "memory" | "mem" => Ok(Slash::Memory(arg)),
        "files" | "fs" | "ls" => Ok(Slash::Files(arg)),
        "status" | "system" => no_arg(Slash::Status),
        "model" | "models" | "engine" => Ok(Slash::Model(arg)),
        "mode" => Ok(Slash::Mode(arg)),
        "theme" => Ok(Slash::Theme(arg)),
        "retry" | "again" => no_arg(Slash::Retry),
        "details" | "steps" => no_arg(Slash::Details),
        "copy" => no_arg(Slash::Copy),
        "help" | "?" | "h" => no_arg(Slash::Help),
        "quit" | "exit" | "q" => no_arg(Slash::Quit),
        "" => Err("Type a command after the slash. /help lists them.".into()),
        other => Err(match nearest(other) {
            Some(n) => format!("There is no /{other}. Did you mean /{n}?"),
            None => format!("There is no /{other}. /help lists the commands."),
        }),
    }
}

fn nearest(word: &str) -> Option<&'static str> {
    COMMANDS
        .iter()
        .map(|c| (distance(word, c.name), c.name))
        .filter(|(d, n)| *d <= 2 && *d < n.len())
        .min()
        .map(|(_, n)| n)
}

fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut prev = row[0];
        row[0] = i;
        for j in 1..=b.len() {
            let cur = row[j];
            row[j] = (prev + usize::from(a[i - 1] != b[j - 1]))
                .min(row[j] + 1)
                .min(row[j - 1] + 1);
            prev = cur;
        }
    }
    row[b.len()]
}

/// One line of the completion list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    /// What the input becomes when this line is chosen.
    pub replacement: String,
    pub label: String,
    pub help: String,
    /// True when the command needs nothing more and can run at once.
    pub complete: bool,
}

/// Names the argument completion draws on.
#[derive(Debug, Clone, Copy, Default)]
pub struct Context<'a> {
    pub knowledge_bases: &'a [String],
    pub engines: &'a [String],
}

/// What Tab offers for the input so far. Empty when the input is not a command or nothing matches.
pub fn complete(input: &str, ctx: Context<'_>) -> Vec<Completion> {
    if !is_command(input) {
        return Vec::new();
    }
    let body = &input[1..];
    let Some((name, rest)) = body.split_once(' ') else {
        let typed = body.to_ascii_lowercase();
        let mut found: Vec<&Spec> = COMMANDS
            .iter()
            .filter(|c| c.name.starts_with(&typed))
            .collect();
        // A name typed in full comes first, so that Enter on "/mode" runs /mode and not /model.
        found.sort_by_key(|c| c.name != typed);
        return found
            .into_iter()
            .map(|c| Completion {
                replacement: format!("/{}", c.name),
                label: if c.args.is_empty() {
                    format!("/{}", c.name)
                } else {
                    format!("/{} {}", c.name, c.args)
                },
                help: c.help.to_string(),
                complete: c.args.is_empty() || c.args.starts_with('['),
            })
            .collect();
    };
    let fixed = |options: &[(&str, &str)]| -> Vec<(String, String)> {
        options
            .iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    };
    let options: Vec<(String, String)> = match name.to_ascii_lowercase().as_str() {
        "theme" => fixed(&[
            ("dark", "Light text on a dark window"),
            ("light", "Dark text on a light window"),
            ("none", "No colours"),
        ]),
        "mode" => fixed(&[
            ("auto", "Quick first; hard questions go to System 2"),
            ("quick", "System 1 only"),
            ("thorough", "System 2 only"),
        ]),
        "memory" | "mem" => fixed(&[("add ", "Keep a note")]),
        "kb" | "knowledge" => {
            let mut v: Vec<(String, String)> = ctx
                .knowledge_bases
                .iter()
                .map(|k| (k.clone(), "Knowledge base".to_string()))
                .collect();
            v.push(("off".into(), "Answer without a knowledge base".into()));
            v
        }
        "model" | "models" | "engine" => ctx
            .engines
            .iter()
            .map(|e| (e.clone(), "Engine".to_string()))
            .collect(),
        _ => Vec::new(),
    };
    let typed = rest.trim_start().to_lowercase();
    options
        .into_iter()
        .filter(|(o, _)| o.to_lowercase().starts_with(&typed) && o.to_lowercase() != typed)
        .map(|(o, help)| Completion {
            replacement: format!("/{name} {o}"),
            label: o.trim().to_string(),
            help,
            complete: !o.ends_with(' '),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_commands_and_their_arguments() {
        assert_eq!(parse("/new"), Ok(Slash::New));
        assert_eq!(parse("  /NEW  "), Ok(Slash::New));
        assert_eq!(parse("/kb"), Ok(Slash::Kb(None)));
        assert_eq!(
            parse("/kb papers what is a gate?"),
            Ok(Slash::Kb(Some("papers what is a gate?".into())))
        );
        assert_eq!(
            parse("/memory add  likes short answers "),
            Ok(Slash::Memory(Some("add  likes short answers".into())))
        );
        assert_eq!(
            parse("/files nafs://memory"),
            Ok(Slash::Files(Some("nafs://memory".into())))
        );
        assert_eq!(
            parse("/theme light"),
            Ok(Slash::Theme(Some("light".into())))
        );
        assert_eq!(parse("/q"), Ok(Slash::Quit));
        assert_eq!(parse("/?"), Ok(Slash::Help));
    }

    #[test]
    fn mistakes_get_a_sentence() {
        assert_eq!(
            parse("/statsu"),
            Err("There is no /statsu. Did you mean /status?".into())
        );
        assert_eq!(
            parse("/zzzzzz"),
            Err("There is no /zzzzzz. /help lists the commands.".into())
        );
        assert_eq!(
            parse("/quit now"),
            Err("/quit takes nothing after it.".into())
        );
        assert!(parse("/").is_err());
    }

    #[test]
    fn a_path_or_a_pasted_block_is_not_a_command() {
        assert!(is_command("/help"));
        assert!(is_command("/"));
        assert!(!is_command("/etc/hosts is empty, why?"));
        assert!(!is_command("/new\nline"));
        assert!(!is_command("what is /new?"));
        assert!(!is_command(""));
    }

    #[test]
    fn completes_names() {
        let ctx = Context::default();
        let all = complete("/", ctx);
        assert_eq!(all.len(), COMMANDS.len());
        let m: Vec<String> = complete("/m", ctx)
            .into_iter()
            .map(|c| c.replacement)
            .collect();
        assert_eq!(m, vec!["/memory", "/model", "/mode"]);
        let st = complete("/sta", ctx);
        assert_eq!(st.len(), 1);
        assert!(st[0].complete);
        assert!(!complete("/ren", ctx)[0].complete);
        assert!(complete("/zz", ctx).is_empty());
        let exact: Vec<String> = complete("/mode", ctx)
            .into_iter()
            .map(|c| c.replacement)
            .collect();
        assert_eq!(exact, vec!["/mode", "/model"]);
        assert!(complete("hello", ctx).is_empty());
    }

    #[test]
    fn completes_arguments() {
        let kbs = vec!["papers".to_string(), "Product notes".to_string()];
        let engines = vec!["smiley".to_string(), "peregrine".to_string()];
        let ctx = Context {
            knowledge_bases: &kbs,
            engines: &engines,
        };
        let r = |i: &str| {
            complete(i, ctx)
                .into_iter()
                .map(|c| c.replacement)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            r("/kb "),
            vec!["/kb papers", "/kb Product notes", "/kb off"]
        );
        assert_eq!(r("/kb p"), vec!["/kb papers", "/kb Product notes"]);
        assert_eq!(r("/theme l"), vec!["/theme light"]);
        assert_eq!(
            r("/mode "),
            vec!["/mode auto", "/mode quick", "/mode thorough"]
        );
        assert_eq!(r("/model pe"), vec!["/model peregrine"]);
        // Nothing is offered once the argument is complete, so Enter runs it.
        assert!(r("/theme light").is_empty());
        assert!(r("/new ").is_empty());
        assert_eq!(r("/memory "), vec!["/memory add "]);
    }

    #[test]
    fn every_command_has_help_and_parses() {
        for c in COMMANDS {
            assert!(!c.help.is_empty());
            assert!(parse(&format!("/{}", c.name)).is_ok(), "/{}", c.name);
        }
    }
}
