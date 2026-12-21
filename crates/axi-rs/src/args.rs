//! A command's declared arguments: one spec that parses the command line,
//! prints the command's own help, and gives every validation error the
//! command's usage line and a call that works (`spec/command-spec-and-help.md`).

use crate::error::AxiError;

/// How a flag takes its value.
#[derive(Debug, Clone, PartialEq, Eq)]
enum FlagKind {
    /// `--name <value>`, at most once.
    Once,
    /// `--name <value>`, exactly once.
    Required,
    /// `--name <value>`, any number of times.
    Repeated,
    /// `--name <value>`, at most once, reading as the default when absent.
    Default(String),
    /// `--name`, no value.
    Switch,
}

#[derive(Debug, Clone)]
struct Flag {
    name: String,
    value: String,
    help: String,
    kind: FlagKind,
}

impl Flag {
    /// How the flag reads in a usage line.
    fn usage(&self) -> String {
        match self.kind {
            FlagKind::Switch => format!("[--{}]", self.name),
            FlagKind::Required => format!("--{} <{}>", self.name, self.value),
            FlagKind::Repeated => format!("[--{} <{}>]...", self.name, self.value),
            FlagKind::Once | FlagKind::Default(_) => format!("[--{} <{}>]", self.name, self.value),
        }
    }

    /// The flag's name and value placeholder, as listed in help and errors.
    fn label(&self) -> String {
        match self.kind {
            FlagKind::Switch => format!("--{}", self.name),
            _ => format!("--{} <{}>", self.name, self.value),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Arity {
    Required,
    Optional,
    Rest,
}

#[derive(Debug, Clone)]
struct Positional {
    name: String,
    help: String,
    arity: Arity,
}

/// One command's declaration: its name, summary, positionals, flags,
/// examples and hidden aliases. Build it with the chained methods.
#[derive(Debug, Clone)]
pub struct Command {
    pub(crate) name: String,
    pub(crate) summary: String,
    pub(crate) aliases: Vec<String>,
    positionals: Vec<Positional>,
    flags: Vec<Flag>,
    examples: Vec<(String, String)>,
}

impl Command {
    pub fn new(name: impl Into<String>, summary: impl Into<String>) -> Self {
        Command {
            name: name.into(),
            summary: summary.into(),
            aliases: Vec::new(),
            positionals: Vec::new(),
            flags: Vec::new(),
            examples: Vec::new(),
        }
    }

    /// Refuse a name this command already declares: positionals and flags
    /// share one namespace, since `Args::get` reads both.
    fn declare(&self, name: &str) {
        let taken = self.positionals.iter().any(|p| p.name == name)
            || self.flags.iter().any(|f| f.name == name);
        if taken {
            panic!("axi: command `{}` declares `{name}` twice", self.name);
        }
    }

    fn positional(mut self, name: &str, help: &str, arity: Arity) -> Self {
        self.declare(name);
        if let Some(last) = self.positionals.last() {
            let order = match (last.arity, arity) {
                (Arity::Rest, _) => Some(format!(
                    "<{name}> after the rest positional <{}>",
                    last.name
                )),
                (Arity::Optional, Arity::Required) => Some(format!(
                    "optional <{}> before required <{name}>",
                    last.name
                )),
                (Arity::Optional, Arity::Rest) => {
                    Some(format!("rest <{name}> after optional <{}>", last.name))
                }
                _ => None,
            };
            if let Some(order) = order {
                panic!(
                    "axi: command `{}` declares {order}; a word could not tell which it is",
                    self.name
                );
            }
        }
        self.positionals.push(Positional {
            name: name.into(),
            help: help.into(),
            arity,
        });
        self
    }

    fn with_flag(mut self, name: &str, value: &str, help: &str, kind: FlagKind) -> Self {
        if name.is_empty() || name.starts_with('-') || name.contains('=') {
            panic!(
                "axi: command `{}`: `{name}` names no flag; declare it without the leading `--`",
                self.name
            );
        }
        self.declare(name);
        self.flags.push(Flag {
            name: name.into(),
            value: value.into(),
            help: help.into(),
            kind,
        });
        self
    }

    /// A required positional, in order.
    pub fn arg(self, name: &str, help: &str) -> Self {
        self.positional(name, help, Arity::Required)
    }

    /// An optional positional, after the required ones.
    pub fn optional(self, name: &str, help: &str) -> Self {
        self.positional(name, help, Arity::Optional)
    }

    /// One or more trailing words, last.
    pub fn rest(self, name: &str, help: &str) -> Self {
        self.positional(name, help, Arity::Rest)
    }

    /// `--name <value>`, optional, at most once.
    pub fn flag(self, name: &str, value: &str, help: &str) -> Self {
        self.with_flag(name, value, help, FlagKind::Once)
    }

    /// `--name <value>`, given exactly once.
    pub fn required_flag(self, name: &str, value: &str, help: &str) -> Self {
        self.with_flag(name, value, help, FlagKind::Required)
    }

    /// `--name <value>`, any number of times.
    pub fn repeated_flag(self, name: &str, value: &str, help: &str) -> Self {
        self.with_flag(name, value, help, FlagKind::Repeated)
    }

    /// `--name <value>`, optional, reading as `default` when absent.
    pub fn flag_default(self, name: &str, value: &str, help: &str, default: &str) -> Self {
        self.with_flag(name, value, help, FlagKind::Default(default.into()))
    }

    /// `--name`, taking no value.
    pub fn switch(self, name: &str, help: &str) -> Self {
        self.with_flag(name, "", help, FlagKind::Switch)
    }

    /// A complete example call and what it does; the first one is offered
    /// on a validation error.
    pub fn example(mut self, command_line: &str, what: &str) -> Self {
        self.examples.push((command_line.into(), what.into()));
        self
    }

    /// A hidden alias: it dispatches to this command but is never listed.
    pub fn alias(mut self, name: &str) -> Self {
        self.aliases.push(name.into());
        self
    }

    /// The command's name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Whether `word` names this command: its name or a hidden alias.
    pub fn answers_to(&self, word: &str) -> bool {
        self.name == word || self.aliases.iter().any(|a| a == word)
    }

    /// The arguments part of the usage line, without the binary and name.
    pub fn usage(&self) -> String {
        let pos = self.positionals.iter().map(|p| match p.arity {
            Arity::Required => format!("<{}>", p.name),
            Arity::Optional => format!("[<{}>]", p.name),
            Arity::Rest => format!("<{}>...", p.name),
        });
        let flags = self.flags.iter().map(Flag::usage);
        pos.chain(flags).collect::<Vec<_>>().join(" ")
    }

    /// The full usage line for `bin`: `<bin> <name> <args>`.
    pub(crate) fn usage_line(&self, bin: &str) -> String {
        let args = self.usage();
        if args.is_empty() {
            format!("{bin} {}", self.name)
        } else {
            format!("{bin} {} {args}", self.name)
        }
    }

    /// This command's help block for `bin`.
    pub(crate) fn help(&self, bin: &str) -> String {
        let mut out = format!(
            "{bin} {} — {}\n\nUsage: {}\n",
            self.name,
            self.summary,
            self.usage_line(bin)
        );
        let rows: Vec<(String, String)> = self
            .positionals
            .iter()
            .map(|p| (format!("<{}>", p.name), p.help.clone()))
            .collect();
        push_rows(&mut out, "Arguments", &rows);
        let rows: Vec<(String, String)> = self
            .flags
            .iter()
            .map(|f| (f.label(), flag_help(f)))
            .collect();
        push_rows(&mut out, "Flags", &rows);
        if !self.examples.is_empty() {
            out.push_str("\nExamples:\n");
            for (line, what) in &self.examples {
                out.push_str(&format!("  {line}\n      {what}\n"));
            }
        }
        out
    }

    /// Attach this command's usage line and first example to a validation
    /// error that has no usage yet.
    pub(crate) fn explain(&self, bin: &str, mut err: AxiError) -> AxiError {
        if err.code != crate::ErrorCode::Validation || err.usage.is_some() {
            return err;
        }
        err.usage = Some(self.usage_line(bin));
        if let Some((line, _)) = self.examples.first() {
            err = err.suggest(format!("Example: `{line}`"));
        }
        err
    }

    fn find_flag(&self, name: &str) -> Option<&Flag> {
        self.flags.iter().find(|f| f.name == name)
    }

    /// Whether this command declares `--name`, and if so whether it takes a
    /// value (`Some(true)`) or is a switch (`Some(false)`).
    pub(crate) fn flag_takes_value(&self, name: &str) -> Option<bool> {
        self.find_flag(name).map(|f| f.kind != FlagKind::Switch)
    }

    /// The summary-only help of a command whose arguments are not declared.
    pub(crate) fn summary_help(&self, bin: &str) -> String {
        format!("{bin} {} — {}\n", self.name, self.summary)
    }

    /// What `Args::arg` says when `name` was not given, for each name it
    /// may read; `None` for names read with `all` or `on` instead.
    fn declared(&self) -> Vec<(String, Option<String>)> {
        let pos = self.positionals.iter().map(|p| {
            let missing = (p.arity != Arity::Rest).then(|| format!("missing <{}>", p.name));
            (p.name.clone(), missing)
        });
        let flags = self.flags.iter().map(|f| {
            let single = !matches!(f.kind, FlagKind::Repeated | FlagKind::Switch);
            (f.name.clone(), single.then(|| format!("{} is required", f.label())))
        });
        pos.chain(flags).collect()
    }

    /// An unknown flag: name it, say what is close, list what the command takes.
    fn unknown_flag(&self, given: &str) -> AxiError {
        let mut err = AxiError::validation(format!("unknown flag --{given} for {}", self.name));
        let names = self.flags.iter().map(|f| f.name.as_str());
        for near in closest(given, names) {
            err = err.suggest(format!("Did you mean `--{near}`?"));
        }
        if self.flags.is_empty() {
            err.suggest(format!("{} takes no flags", self.name))
        } else {
            let all = self
                .flags
                .iter()
                .map(Flag::label)
                .collect::<Vec<_>>()
                .join(", ");
            err.suggest(format!("{} takes: {all}", self.name))
        }
    }

    /// Parse `argv` (the words after the command name) against this spec.
    pub fn parse(&self, argv: &[String]) -> Result<Args, AxiError> {
        let mut args = Args {
            declared: self.declared(),
            ..Args::default()
        };
        let mut words: Vec<String> = Vec::new();
        let mut it = argv.iter();
        while let Some(word) = it.next() {
            if word == "--" {
                words.extend(it.by_ref().cloned());
                break;
            }
            let Some(body) = word.strip_prefix("--") else {
                words.push(word.clone());
                continue;
            };
            let (name, inline) = match body.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (body, None),
            };
            if name.is_empty() {
                return Err(AxiError::validation(format!("`{word}` names no flag"))
                    .suggest(format!("To pass `{word}` as a word, put `--` before it")));
            }
            let flag = self
                .find_flag(name)
                .ok_or_else(|| self.unknown_flag(name))?;
            if flag.kind == FlagKind::Switch {
                if inline.is_some() {
                    return Err(AxiError::validation(format!("--{name} takes no value")));
                }
                args.switches.push(name.into());
                continue;
            }
            let value = match inline {
                Some(v) => v,
                None => it.next().cloned().ok_or_else(|| {
                    AxiError::validation(format!("{} needs a value", flag.label()))
                })?,
            };
            if flag.kind != FlagKind::Repeated && args.flags.iter().any(|(k, _)| k == name) {
                return Err(AxiError::validation(format!("--{name} given twice")));
            }
            args.flags.push((name.into(), value));
        }
        self.bind(words, &mut args)?;
        for flag in &self.flags {
            match &flag.kind {
                FlagKind::Required if !args.flags.iter().any(|(k, _)| *k == flag.name) => {
                    return Err(AxiError::validation(format!(
                        "{} is required",
                        flag.label()
                    )));
                }
                FlagKind::Default(d) if !args.flags.iter().any(|(k, _)| *k == flag.name) => {
                    args.flags.push((flag.name.clone(), d.clone()));
                }
                _ => {}
            }
        }
        Ok(args)
    }

    /// Bind positional words to the declared positionals, in order.
    fn bind(&self, words: Vec<String>, args: &mut Args) -> Result<(), AxiError> {
        let mut words = words.into_iter();
        for p in &self.positionals {
            match p.arity {
                Arity::Rest => {
                    let rest: Vec<String> = words.by_ref().collect();
                    if rest.is_empty() {
                        return Err(AxiError::validation(format!("missing <{}>", p.name)));
                    }
                    args.rest = Some((p.name.clone(), rest));
                }
                Arity::Required => {
                    let w = words
                        .next()
                        .ok_or_else(|| AxiError::validation(format!("missing <{}>", p.name)))?;
                    args.positionals.push((p.name.clone(), w));
                }
                Arity::Optional => {
                    if let Some(w) = words.next() {
                        args.positionals.push((p.name.clone(), w));
                    }
                }
            }
        }
        match words.next() {
            Some(extra) => Err(AxiError::validation(format!("unexpected argument {extra}"))),
            None => Ok(()),
        }
    }
}

fn flag_help(f: &Flag) -> String {
    let note = match &f.kind {
        FlagKind::Required => " (required)".to_string(),
        FlagKind::Repeated => " (repeatable)".to_string(),
        FlagKind::Default(d) => format!(" (default: {d})"),
        FlagKind::Once | FlagKind::Switch => String::new(),
    };
    format!("{}{note}", f.help)
}

/// A titled block of aligned `label  help` rows; nothing when there are none.
pub(crate) fn push_rows(out: &mut String, title: &str, rows: &[(String, impl AsRef<str>)]) {
    if rows.is_empty() {
        return;
    }
    let width = rows.iter().map(|(l, _)| l.len()).max().unwrap_or(0);
    out.push_str(&format!("\n{title}:\n"));
    for (label, help) in rows {
        let help = help.as_ref();
        out.push_str(&format!("  {label:width$}  {help}\n"));
    }
}

/// A command line parsed against its [`Command`].
#[derive(Debug, Default, Clone)]
pub struct Args {
    positionals: Vec<(String, String)>,
    rest: Option<(String, Vec<String>)>,
    flags: Vec<(String, String)>,
    switches: Vec<String>,
    /// Each declared name and what `arg` says when it is absent.
    declared: Vec<(String, Option<String>)>,
}

impl Args {
    /// A positional or a once-only flag (default applied), if given.
    pub fn get(&self, name: &str) -> Option<&str> {
        let pos = self.positionals.iter().find(|(k, _)| k == name);
        pos.or_else(|| self.flags.iter().find(|(k, _)| k == name))
            .map(|(_, v)| v.as_str())
    }

    /// A required positional or required flag; parsing already refused a
    /// call without one, so for those this is always `Ok`. A declared
    /// positional or once-only flag that was not given is a VALIDATION_ERROR
    /// (`missing <name>`); a name never declared, or one read with
    /// [`Args::all`] or [`Args::on`], is a SERVER_ERROR. It never panics.
    pub fn arg(&self, name: &str) -> Result<&str, AxiError> {
        if let Some(value) = self.get(name) {
            return Ok(value);
        }
        match self.declared.iter().find(|(k, _)| k == name) {
            Some((_, Some(missing))) => Err(AxiError::validation(missing.clone())),
            Some((_, None)) => Err(AxiError::server(format!(
                "axi: `{name}` takes many words or none; read it with `all` or `on`"
            ))),
            None => Err(AxiError::server(format!(
                "axi: `{name}` is not an argument of this command"
            ))),
        }
    }

    /// Record a global flag's value, read with [`Args::get`].
    pub(crate) fn push_global(&mut self, name: &str, value: String) {
        self.flags.push((name.into(), value));
    }

    /// Every value of a repeated flag, or the words of the rest positional.
    pub fn all(&self, name: &str) -> Vec<&str> {
        if let Some((k, words)) = &self.rest {
            if k == name {
                return words.iter().map(String::as_str).collect();
            }
        }
        self.flags
            .iter()
            .filter(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
            .collect()
    }

    /// Whether a switch was given.
    pub fn on(&self, name: &str) -> bool {
        self.switches.iter().any(|s| s == name)
    }
}

/// Edit distance between two names: insertions, deletions, substitutions
/// and swaps of two neighbouring characters each count one (optimal string
/// alignment), so `shwo` is one edit from `show`.
pub(crate) fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    d[0] = (0..=b.len()).collect();
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1)
                .min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = best;
        }
    }
    d[a.len()][b.len()]
}

/// Whether `candidate` is close enough to `given` to suggest.
pub(crate) fn is_close(given: &str, candidate: &str) -> bool {
    if given.is_empty() || candidate.is_empty() {
        return false;
    }
    let limit = if given.chars().count() <= 4 { 1 } else { 2 };
    distance(given, candidate) <= limit
        || candidate.starts_with(given)
        || given.starts_with(candidate)
}

/// Up to three close candidates, nearest first, each once.
pub(crate) fn closest<'a>(
    given: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Vec<&'a str> {
    let mut hits: Vec<(usize, &str)> = candidates
        .into_iter()
        .filter(|c| is_close(given, c))
        .map(|c| (distance(given, c), c))
        .collect();
    hits.sort_by_key(|(d, _)| *d);
    let mut out: Vec<&str> = Vec::new();
    for (_, c) in hits {
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out.truncate(3);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_counts_edits() {
        assert_eq!(distance("tool", "tools"), 1);
        assert_eq!(distance("shwo", "show"), 1, "a swap is one edit");
        assert_eq!(distance("", "abc"), 3);
        assert_eq!(distance("same", "same"), 0);
    }

    #[test]
    fn close_scales_with_length_and_takes_prefixes() {
        assert!(is_close("nod", "node"));
        assert!(!is_close("ab", "xy"));
        assert!(is_close("tagg", "tag"));
        assert!(is_close("verison", "version"));
        assert!(is_close("prof", "profiles"), "a prefix is close");
        assert!(!is_close("show", "list"));
    }

    #[test]
    fn a_command_answers_to_its_name_and_aliases() {
        let c = Command::new("nodes", "list").alias("ls");
        assert!(c.answers_to("nodes") && c.answers_to("ls") && !c.answers_to("node"));
        assert_eq!(c.name(), "nodes");
    }

    #[test]
    fn closest_is_nearest_first_and_at_most_three() {
        let names = ["node", "nodes", "note", "notes", "none"];
        let got = closest("node", names);
        assert_eq!(got.len(), 3);
        assert_eq!(got[0], "node");
    }
}
