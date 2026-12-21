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

use crate::args::{closest, Args, Command};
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

/// One agent-facing CLI built on the AXI protocol.
pub struct App {
    pub name: String,
    pub description: String,
    pub version: String,
    home: Box<dyn Fn() -> Value>,
    commands: Vec<Entry>,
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
            Dispatch::CommandHelp(entry) => Outcome::ok(entry.spec.help(&self.name)),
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
            Handler::Spec(f) => entry
                .spec
                .parse(rest)
                .and_then(|args| f(&args))
                .map_err(|e| entry.spec.explain(&self.name, e)),
        }
    }

    /// NOT_FOUND for an unknown command: what is close, then every command.
    fn unknown_command(&self, name: &str) -> AxiError {
        let names = self
            .commands
            .iter()
            .flat_map(|c| std::iter::once(&c.spec.name).chain(&c.spec.aliases));
        let mut err = AxiError::not_found(format!("unknown command: {name}"));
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
        self.commands
            .iter()
            .find(|c| c.spec.name == name || c.spec.aliases.iter().any(|a| a == name))
    }

    /// The slim `--help` index: name, description, and each command's summary.
    /// Deliberately excludes the fat ambient/home payload.
    fn help_text(&self) -> String {
        let mut out = format!("{} — {}\n", self.name, self.description);
        if self.commands.is_empty() {
            return out;
        }
        out.push_str("\nCommands:\n");
        let width = self
            .commands
            .iter()
            .map(|c| c.spec.name.len())
            .max()
            .unwrap_or(0);
        for cmd in &self.commands {
            out.push_str(&format!(
                "  {:width$}  {}\n",
                cmd.spec.name,
                cmd.spec.summary,
                width = width
            ));
        }
        out
    }

    fn parse<'a>(&'a self, argv: &'a [String]) -> Dispatch<'a> {
        // Flags short-circuit before any command runs: version, then help.
        if argv
            .iter()
            .any(|a| a == "--version" || a == "-v" || a == "-V")
        {
            return Dispatch::Version;
        }
        if argv.iter().any(|a| a == "--help" || a == "-h") {
            // `<bin> <cmd> --help` is that command's block; otherwise the index.
            let first = argv.iter().find(|a| !a.starts_with('-'));
            return match first.and_then(|name| self.lookup(name)) {
                Some(entry) => Dispatch::CommandHelp(entry),
                None => Dispatch::Help,
            };
        }
        // First non-flag token is the command; everything else (flags and later
        // positionals) passes through to the handler.
        match argv.iter().position(|a| !a.starts_with('-')) {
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
