//! Command spec, per-command help, usage-carrying errors, did-you-mean.
//!
//! Source of truth: `spec/command-spec-and-help.md` § "Test contract".

use axi::{App, AxiError, Command};
use serde_json::json;

fn add_spec() -> Command {
    Command::new("add", "add a thing")
        .arg("name", "the thing's name")
        .optional("note", "a note on it")
        .required_flag("kind", "k", "what kind of thing")
        .repeated_flag("tag", "t", "a tag for it")
        .flag_default("by", "who", "who adds it", "hand")
        .switch("force", "replace one already there")
        .example("t add ada --kind person", "add a person")
}

fn show_spec() -> Command {
    Command::new("show", "show one thing")
        .arg("name", "the thing's name")
        .example("t show ada", "show ada")
}

fn app() -> App {
    App::new("t", "a test app", "0.0.1")
        .add(show_spec(), |a| {
            if a.arg("name") == "bad" {
                return Err(AxiError::validation("bad name"));
            }
            if a.arg("name") == "gone" {
                return Err(AxiError::not_found("no thing gone"));
            }
            Ok(json!({"name": a.arg("name")}))
        })
        .add(add_spec(), |a| {
            Ok(json!({
                "name": a.arg("name"), "note": a.get("note"), "kind": a.arg("kind"),
                "tags": a.all("tag"), "by": a.get("by"), "force": a.on("force"),
            }))
        })
        .add(
            Command::new("say", "say words").rest("words", "what to say"),
            |a| Ok(json!({"words": a.all("words")})),
        )
        .add(Command::new("list", "list things").alias("ls"), |_| {
            Ok(json!({"listed": true}))
        })
        .command("raw", "raw args", |args| Ok(json!({"raw": args})))
}

fn run(args: &[&str]) -> axi::cli::Outcome {
    app().execute(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
}

#[test]
fn when_command_help_then_prints_that_commands_block_not_the_index() {
    // Act
    let out = run(&["add", "--help"]);

    // Assert
    assert_eq!(out.code, 0);
    assert!(out.stderr.is_empty(), "{}", out.stderr);
    let help = &out.stdout;
    assert!(
        help.contains(
            "Usage: t add <name> [<note>] --kind <k> [--tag <t>]... [--by <who>] [--force]"
        ),
        "{help}"
    );
    for line in [
        "the thing's name",
        "what kind of thing",
        "a tag for it",
        "replace one already there",
    ] {
        assert!(help.contains(line), "{line} missing: {help}");
    }
    assert!(help.contains("(default: hand)"), "{help}");
    assert!(help.contains("(repeatable)"), "{help}");
    assert!(help.contains("(required)"), "{help}");
    assert!(help.contains("t add ada --kind person"), "{help}");
    assert!(
        !help.contains("show one thing"),
        "another command's summary leaked: {help}"
    );
}

#[test]
fn when_index_help_then_unchanged_and_aliases_hidden() {
    // Act
    let out = run(&["--help"]);

    // Assert
    assert_eq!(out.code, 0);
    assert!(
        out.stdout.contains("show one thing") && out.stdout.contains("list things"),
        "{}",
        out.stdout
    );
    assert!(!out.stdout.contains("ls"), "alias listed: {}", out.stdout);
}

#[test]
fn when_args_parse_then_handler_gets_positionals_flags_defaults_and_switches() {
    // Act
    let out = run(&[
        "add", "ada", "--kind", "x", "--tag", "a", "--tag=b", "--force",
    ]);

    // Assert
    assert_eq!(out.code, 0, "{}", out.stderr);
    let s = &out.stdout;
    for line in [
        "name: ada",
        "note: null",
        "kind: x",
        "tags[2]: a,b",
        "by: hand",
        "force: true",
    ] {
        assert!(s.contains(line), "{line} missing: {s}");
    }
}

#[test]
fn when_double_dash_then_later_words_are_positional() {
    // Act
    let out = run(&["say", "hi", "--", "--not-a-flag"]);

    // Assert
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.stdout.contains("--not-a-flag"), "{}", out.stdout);
}

#[test]
fn when_unknown_flag_then_validation_with_usage_did_you_mean_and_valid_flags() {
    // Act
    let out = run(&["add", "ada", "--kind", "x", "--tagg", "a"]);

    // Assert
    assert_eq!(out.code, 2);
    let e = &out.stderr;
    assert!(e.contains("unknown flag --tagg"), "{e}");
    assert!(e.contains("Did you mean `--tag`?"), "{e}");
    assert!(
        e.contains("usage: \"t add <name> [<note>]"),
        "the usage line, TOON-quoted for its brackets: {e}"
    );
    assert!(e.contains("--kind") && e.contains("--by"), "{e}");
    assert!(out.stdout.is_empty());
}

#[test]
fn when_flag_on_command_without_flags_then_says_it_takes_none() {
    // Act
    let out = run(&["show", "ada", "--x", "1"]);

    // Assert
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("show takes no flags"), "{}", out.stderr);
}

#[test]
fn when_missing_positional_or_required_flag_then_usage_and_example() {
    // Act
    let missing = run(&["show"]);
    let no_kind = run(&["add", "ada"]);

    // Assert
    assert_eq!(missing.code, 2);
    let e = &missing.stderr;
    assert!(e.contains("missing <name>"), "{e}");
    assert!(e.contains("usage: t show <name>"), "{e}");
    assert!(e.contains("Example: `t show ada`"), "{e}");
    assert!(
        !e.contains("--help"),
        "a known command's error points at --help: {e}"
    );
    assert_eq!(no_kind.code, 2);
    assert!(
        no_kind.stderr.contains("--kind <k> is required"),
        "{}",
        no_kind.stderr
    );
}

#[test]
fn when_extra_positional_or_flag_twice_then_validation() {
    // Act
    let extra = run(&["show", "a", "b"]);
    let twice = run(&["add", "a", "--kind", "x", "--kind", "y"]);

    // Assert
    assert_eq!(extra.code, 2);
    assert!(
        extra.stderr.contains("unexpected argument b"),
        "{}",
        extra.stderr
    );
    assert_eq!(twice.code, 2);
    assert!(
        twice.stderr.contains("--kind given twice"),
        "{}",
        twice.stderr
    );
}

#[test]
fn when_handler_returns_validation_then_usage_is_attached() {
    // Act
    let bad = run(&["show", "bad"]);
    let gone = run(&["show", "gone"]);

    // Assert
    assert_eq!(bad.code, 2);
    assert!(
        bad.stderr.contains("bad name") && bad.stderr.contains("usage: t show <name>"),
        "{}",
        bad.stderr
    );
    assert_eq!(gone.code, 3);
    assert!(!gone.stderr.contains("usage:"), "{}", gone.stderr);
}

#[test]
fn when_unknown_command_is_close_then_did_you_mean_and_command_list() {
    // Act
    let out = run(&["shwo", "ada"]);

    // Assert
    assert_eq!(out.code, 3);
    let e = &out.stderr;
    assert!(e.contains("Unknown command: shwo"), "{e}");
    assert!(e.contains("Did you mean `t show`?"), "{e}");
    assert!(e.contains("Commands: show, add, say, list, raw"), "{e}");
    assert!(e.contains("--help"), "{e}");
}

#[test]
fn when_alias_used_then_dispatches_to_command() {
    // Act
    let out = run(&["ls"]);

    // Assert
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.stdout.contains("listed: true"), "{}", out.stdout);
}

#[test]
fn when_raw_command_then_args_pass_through_unparsed() {
    // Act
    let out = run(&["raw", "--anything", "x"]);

    // Assert
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(
        out.stdout.contains("raw[2]:") && out.stdout.contains("--anything"),
        "{}",
        out.stdout
    );
}

#[test]
fn when_parse_called_directly_then_same_errors_without_app() {
    // Act
    let err = show_spec()
        .parse(&[])
        .expect_err("no name should be refused");

    // Assert
    assert_eq!(err.code, axi::ErrorCode::Validation);
    assert!(err.message.contains("<name>"), "{}", err.message);
}
