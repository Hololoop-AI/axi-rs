//! Command-first CLI dispatch — the `runAxiCli` equivalent.
//!
//! Shape: `<bin> <command> [args...] [--flags]`. With no command, the home view
//! prints (the ambient/discovery output). `--help`/`--version` are handled up
//! front. An unknown command returns a structured [`AxiError`], not a panic.
//!
//! The testable seam is [`App::execute`], which computes an [`Outcome`]
//! (`stdout`, `stderr`, `code`) without touching the process streams. [`App::run`]
//! is a thin printer over it, so behavior can be asserted without spawning a
//! subprocess.
//!
//! We deliberately reserve NO `update` self-update command: the AXI JS framework
//! shipped one for free; we do not.

use serde_json::Value;

use crate::args::{closest, push_rows, Args, Command};
use crate::error::{exit_code_for, AxiError};
use crate::toon;

/// A command handler: receives the args that follow the command name, returns a
/// value to encode or a structured error.
pub type CommandFn = Box<dyn Fn(&[String]) -> Result<Value, AxiError>>;

/// A handler for a command with a declared spec: receives the parsed args.
pub type SpecFn = Box<dyn Fn(&Args) -> Result<Value, AxiError>>;

/// How a registered command takes its arguments.
enum Handler {
    /// Raw words; the handler parses its own.
    Raw(CommandFn),
    /// Parsed against the declared spec first.
    Spec(SpecFn),
}

/// A registered command: its spec (name, one-line summary for the slim
/// `--help` index, arguments) and its handler.
struct Entry {
    spec: Command,
    handler: Handler,
}

/// The computed result of an invocation: what would go to stdout, to stderr, and
/// the process exit code — without actually writing to those streams.
pub struct Outcome {
    pub stdout: String,
    pub stderr: String,
    pub code: i32,
}

impl Outcome {
    /// A successful outcome: `stdout` only, empty stderr, exit 0.
    fn ok(stdout: String) -> Self {
        Outcome {
            stdout,
            stderr: String::new(),
            code: 0,
        }
    }

    /// A failed outcome: the structured error TOON-encoded to stderr, exit
    /// mapped from the error's class.
    fn err(err: AxiError) -> Self {
        Outcome {
            stdout: String::new(),
            stderr: toon::encode(&err.to_value()),
            code: exit_code_for(&err),
        }
    }
}

/// A `--name <value>` that may come before the command word.
struct GlobalFlag {
    name: String,
    value: String,
    help: String,
}

/// One agent-facing CLI built on the AXI protocol.
pub struct App {
    pub name: String,
    pub description: String,
    pub version: String,
    home: Box<dyn Fn() -> Value>,
    commands: Vec<Entry>,
    globals: Vec<GlobalFlag>,
}

/// The words that ask for help or the version, wherever a flag can stand.
fn is_help(word: &str) -> bool {
    word == "--help" || word == "-h"
}

fn is_version(word: &str) -> bool {
    word == "--version" || word == "-v" || word == "-V"
}

/// What a parsed invocation resolves to, before any handler runs.
enum Dispatch<'a> {
    Version,
    Help,
    CommandHelp(&'a Entry),
    Home,
    Command(&'a str, Vec<String>),
}

impl App {
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        version: impl Into<String>,
    ) -> Self {
        App {
            name: name.into(),
            description: description.into(),
            version: version.into(),
            home: Box::new(|| Value::Null),
            commands: Vec::new(),
            globals: Vec::new(),
        }
    }

    /// Set the home/ambient view printed when no command is given.
    pub fn home(mut self, f: impl Fn() -> Value + 'static) -> Self {
        self.home = Box::new(f);
        self
    }

    /// Register a command handler with a one-line summary for the slim help index.
    pub fn command(
        mut self,
        name: impl Into<String>,
        summary: impl Into<String>,
        f: impl Fn(&[String]) -> Result<Value, AxiError> + 'static,
    ) -> Self {
        self.commands.push(Entry {
            spec: Command::new(name, summary),
            handler: Handler::Raw(Box::new(f)),
        });
        self
    }

    /// Register a command with a declared spec: `<bin> <cmd> --help` prints
    /// its block, its arguments are parsed before `f` runs, and a validation
    /// error carries its usage line (`spec/command-spec-and-help.md`).
    pub fn add(
        mut self,
        spec: Command,
        f: impl Fn(&Args) -> Result<Value, AxiError> + 'static,
    ) -> Self {
        self.commands.push(Entry {
            spec,
            handler: Handler::Spec(Box::new(f)),
        });
        self
    }

    /// Declare a global `--name <value>`: it may come before the command
    /// word (the App skips it and its value when finding the command), the
    /// index lists it, and a spec command's handler reads it with
    /// [`Args::get`]. A raw command still gets every word but its name.
    pub fn global_flag(mut self, name: &str, value: &str, help: &str) -> Self {
        self.globals.push(GlobalFlag {
            name: name.into(),
            value: value.into(),
            help: help.into(),
        });
        self
    }

    fn is_global(&self, name: &str) -> bool {
        self.globals.iter().any(|g| g.name == name)
    }

    /// Register the opt-in `setup hooks` command wired to the hook installer.
    pub fn setup_hooks(self) -> Self {
        self.command(
            "setup",
            "install opt-in session-start hooks (setup hooks)",
            crate::hooks::setup_command,
        )
    }

    /// Compute the [`Outcome`] for an invocation without touching stdout/stderr.
    pub fn execute(&self, argv: &[String]) -> Outcome {
        match self.parse(argv) {
            Dispatch::Version => Outcome::ok(format!("{} {}", self.name, self.version)),
            Dispatch::Help => Outcome::ok(self.help_text()),
            Dispatch::CommandHelp(entry) => Outcome::ok(match entry.handler {
                Handler::Raw(_) => entry.spec.summary_help(&self.name),
                Handler::Spec(_) => entry.spec.help(&self.name),
            }),
            Dispatch::Home => Outcome::ok(encode_value(&(self.home)())),
            Dispatch::Command(name, rest) => match self.lookup(name) {
                Some(entry) => match self.call(entry, &rest) {
                    Ok(value) => Outcome::ok(encode_value(&value)),
                    Err(err) => Outcome::err(err),
                },
                None => Outcome::err(self.unknown_command(name)),
            },
        }
    }

    /// Run one entry's handler: parse first when it has a spec, and give a
    /// validation error the command's usage line.
    fn call(&self, entry: &Entry, rest: &[String]) -> Result<Value, AxiError> {
        match &entry.handler {
            Handler::Raw(f) => f(rest),
            Handler::Spec(f) => self
                .take_globals(&entry.spec, rest)
                .and_then(|(globals, words)| {
                    let mut args = entry.spec.parse(&words)?;
                    for (name, value) in globals {
                        args.push_global(name, value);
                    }
                    Ok(args)
                })
                .and_then(|args| f(&args))
                .map_err(|e| entry.spec.explain(&self.name, e)),
        }
    }

    /// Take the global flags (those `spec` does not declare itself) out of
    /// a spec command's words, up to `--`: the values, and the words left.
    fn take_globals<'a>(
        &'a self,
        spec: &Command,
        rest: &[String],
    ) -> Result<(Vec<(&'a str, String)>, Vec<String>), AxiError> {
        let mut globals = Vec::new();
        let mut words = Vec::new();
        let mut it = rest.iter();
        while let Some(word) = it.next() {
            if word == "--" {
                words.push(word.clone());
                words.extend(it.by_ref().cloned());
                break;
            }
            let body = word.strip_prefix("--").unwrap_or("");
            let (name, inline) = match body.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (body, None),
            };
            let global = self
                .globals
                .iter()
                .find(|g| g.name == name && spec.flag_takes_value(name).is_none());
            let Some(global) = global else {
                words.push(word.clone());
                continue;
            };
            let value = match inline {
                Some(v) => v,
                None => it.next().cloned().ok_or_else(|| {
                    let label = format!("--{} <{}>", global.name, global.value);
                    AxiError::validation(format!("{label} needs a value"))
                })?,
            };
            globals.push((global.name.as_str(), value));
        }
        Ok((globals, words))
    }

    /// NOT_FOUND for an unknown command: what is close, then every command.
    fn unknown_command(&self, name: &str) -> AxiError {
        let names = self
            .commands
            .iter()
            .flat_map(|c| std::iter::once(&c.spec.name).chain(&c.spec.aliases));
        let mut err = AxiError::not_found(format!("Unknown command: {name}"));
        let mut offered: Vec<&str> = Vec::new();
        for near in closest(name, names.map(String::as_str)) {
            let canonical = self.lookup(near).map_or(near, |e| e.spec.name.as_str());
            if !offered.contains(&canonical) {
                offered.push(canonical);
                err = err.suggest(format!("Did you mean `{} {canonical}`?", self.name));
            }
        }
        if !self.commands.is_empty() {
            let all: Vec<&str> = self.commands.iter().map(|c| c.spec.name.as_str()).collect();
            err = err.suggest(format!("Commands: {}", all.join(", ")));
        }
        err.suggest(format!("Run `{} --help` for what each does", self.name))
    }

    /// Run against argv (excluding the binary name); prints the outcome and
    /// returns the process exit code. Thin printer over [`App::execute`].
    pub fn run(&self, argv: &[String]) -> i32 {
        let outcome = self.execute(argv);
        if !outcome.stdout.is_empty() {
            println!("{}", outcome.stdout);
        }
        if !outcome.stderr.is_empty() {
            eprintln!("{}", outcome.stderr);
        }
        outcome.code
    }

    fn lookup(&self, name: &str) -> Option<&Entry> {
        self.commands.iter().find(|c| c.spec.answers_to(name))
    }

    /// The slim `--help` index: name, description, each command's summary,
    /// then the global flags when any are declared. Deliberately excludes
    /// the fat ambient/home payload.
    fn help_text(&self) -> String {
        let mut out = format!("{} — {}\n", self.name, self.description);
        let commands: Vec<(String, &str)> = self
            .commands
            .iter()
            .map(|c| (c.spec.name.clone(), c.spec.summary.as_str()))
            .collect();
        push_rows(&mut out, "Commands", &commands);
        let globals: Vec<(String, &str)> = self
            .globals
            .iter()
            .map(|g| (format!("--{} <{}>", g.name, g.value), g.help.as_str()))
            .collect();
        push_rows(&mut out, "Global flags", &globals);
        out
    }

    /// The index of the command word: the first word that is not a flag,
    /// skipping each global flag's value.
    fn command_word(&self, argv: &[String]) -> Option<usize> {
        let mut i = 0;
        while i < argv.len() {
            let word = &argv[i];
            if !word.starts_with('-') {
                return Some(i);
            }
            if word.strip_prefix("--").is_some_and(|name| self.is_global(name)) {
                i += 1;
            }
            i += 1;
        }
        None
    }

    /// The words standing where a flag can: up to `--`, and not the value
    /// of a flag that takes one (a global flag anywhere, or after the
    /// command word, a flag the command's spec declares with a value).
    fn flag_words<'a>(
        &self,
        argv: &'a [String],
        command: Option<(usize, &Entry)>,
    ) -> Vec<&'a str> {
        let spec = command.and_then(|(_, e)| match e.handler {
            Handler::Spec(_) => Some(&e.spec),
            Handler::Raw(_) => None,
        });
        let takes_value = |i: usize, name: &str| match (command, spec) {
            (Some((at, _)), Some(spec)) if i > at => spec
                .flag_takes_value(name)
                .unwrap_or_else(|| self.is_global(name)),
            _ => self.is_global(name),
        };
        let mut out = Vec::new();
        let mut i = 0;
        while i < argv.len() {
            let word = argv[i].as_str();
            if word == "--" {
                break;
            }
            if command.is_some_and(|(at, _)| at == i) || !word.starts_with('-') {
                i += 1;
                continue;
            }
            out.push(word);
            if word.strip_prefix("--").is_some_and(|name| takes_value(i, name)) {
                i += 1;
            }
            i += 1;
        }
        out
    }

    fn parse<'a>(&'a self, argv: &'a [String]) -> Dispatch<'a> {
        // The first word that is not a flag (nor a global flag's value) is
        // the command; everything else passes through to the handler.
        let at = self.command_word(argv);
        let entry = at.and_then(|i| self.lookup(&argv[i]));
        // Flags short-circuit before any command runs: version, then help.
        let flags = self.flag_words(argv, at.zip(entry));
        if flags.iter().any(|w| is_version(w)) {
            return Dispatch::Version;
        }
        if flags.iter().any(|w| is_help(w)) {
            // `<bin> <cmd> --help` is that command's block; otherwise the index.
            return match entry {
                Some(entry) => Dispatch::CommandHelp(entry),
                None => Dispatch::Help,
            };
        }
        match at {
            None => Dispatch::Home,
            Some(idx) => {
                let mut rest: Vec<String> = Vec::with_capacity(argv.len() - 1);
                rest.extend_from_slice(&argv[..idx]);
                rest.extend_from_slice(&argv[idx + 1..]);
                Dispatch::Command(&argv[idx], rest)
            }
        }
    }
}

/// Encode a value as TOON, treating null as empty output (no home/result to show).
fn encode_value(value: &Value) -> String {
    if value.is_null() {
        return String::new();
    }
    toon::encode(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn app() -> App {
        App::new("axi", "test app", "0.0.1")
            .home(|| json!({"ready": true}))
            .command("echo", "echo the args back", |args| {
                Ok(json!({"args": args}))
            })
    }

    #[test]
    fn no_args_is_home() {
        assert!(matches!(app().parse(&[]), Dispatch::Home));
    }

    #[test]
    fn version_flag_short_circuits() {
        let a = app();
        assert!(matches!(a.parse(&["--version".into()]), Dispatch::Version));
        assert!(matches!(a.parse(&["-v".into()]), Dispatch::Version));
    }

    #[test]
    fn help_flag_dispatches_to_help() {
        let a = app();
        assert!(matches!(a.parse(&["--help".into()]), Dispatch::Help));
        assert!(matches!(a.parse(&["-h".into()]), Dispatch::Help));
    }

    #[test]
    fn command_first_with_passthrough_args() {
        let a = app();
        let argv = vec![
            "echo".to_string(),
            "hello".to_string(),
            "--loud".to_string(),
        ];
        match a.parse(&argv) {
            Dispatch::Command(name, rest) => {
                assert_eq!(name, "echo");
                assert_eq!(rest, vec!["hello".to_string(), "--loud".to_string()]);
            }
            _ => panic!("expected a command dispatch"),
        }
    }

    #[test]
    fn unknown_command_is_not_found() {
        let outcome = app().execute(&["nope".to_string()]);
        assert_eq!(outcome.code, 3);
        assert!(outcome.stderr.contains("code: NOT_FOUND"));
    }

    #[test]
    fn known_command_succeeds() {
        let outcome = app().execute(&["echo".to_string(), "hi".to_string()]);
        assert_eq!(outcome.code, 0);
        assert_eq!(outcome.stdout.trim(), "args[1]: hi");
    }

    #[test]
    fn help_lists_commands_without_home_payload() {
        let outcome = app().execute(&["--help".to_string()]);
        assert_eq!(outcome.code, 0);
        assert!(outcome.stdout.contains("echo the args back"));
        assert!(!outcome.stdout.contains("ready"));
    }
}
