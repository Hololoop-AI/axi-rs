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
            let name = a.arg("name")?;
            if name == "bad" {
                return Err(AxiError::validation("bad name"));
            }
            if name == "gone" {
                return Err(AxiError::not_found("no thing gone"));
            }
            Ok(json!({"name": name}))
        })
        .add(add_spec(), |a| {
            Ok(json!({
                "name": a.arg("name")?, "note": a.get("note"), "kind": a.arg("kind")?,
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

fn argv(args: &[&str]) -> Vec<String> {
    args.iter().map(|s| s.to_string()).collect()
}

fn run(args: &[&str]) -> axi::cli::Outcome {
    app().execute(&argv(args))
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

// Review of 21 Dec 2026: help routing, `--=`, declaration checks, `Args::arg`.

#[test]
fn when_raw_command_help_then_summary_only_with_no_usage_line() {
    // Act
    let out = run(&["raw", "--help"]);

    // Assert
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.stdout.contains("t raw — raw args"), "{}", out.stdout);
    assert!(
        !out.stdout.contains("Usage:"),
        "a raw command's arguments are unknown, so no usage line: {}",
        out.stdout
    );
}

#[test]
fn when_help_word_follows_double_dash_then_it_is_a_positional() {
    // Act
    let long = run(&["say", "--", "--help"]);
    let short = run(&["say", "--", "-h"]);
    let version = run(&["say", "--", "-v"]);

    // Assert
    for (out, word) in [(&long, "--help"), (&short, "-h"), (&version, "-v")] {
        assert_eq!(out.code, 0, "{}", out.stderr);
        assert!(
            out.stdout.contains(&format!("words[1]: \"{word}\"")),
            "{word} should reach the handler: {}",
            out.stdout
        );
    }
}

#[test]
fn when_help_word_is_a_flags_value_then_it_is_the_value() {
    // Act
    let long = run(&["add", "x", "--kind", "--help"]);
    let short = run(&["add", "x", "--kind", "-h"]);

    // Assert
    for (out, word) in [(&long, "--help"), (&short, "-h")] {
        assert_eq!(out.code, 0, "{}", out.stderr);
        assert!(
            out.stdout.contains(&format!("kind: \"{word}\"")),
            "{word} should be --kind's value: {}",
            out.stdout
        );
    }
}

#[test]
fn when_help_is_a_switch_neighbour_then_it_is_still_help() {
    // `--force` takes no value, so the `--help` after it asks for help.
    let out = run(&["add", "x", "--force", "--help"]);

    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.stdout.contains("Usage: t add"), "{}", out.stdout);
}

fn global_app() -> axi::App {
    app().global_flag("db", "path", "the store file")
}

#[test]
fn when_global_flag_precedes_command_help_then_prints_that_commands_block() {
    // Act
    let out = global_app().execute(&argv(&["--db", "p", "show", "--help"]));
    let inline = global_app().execute(&argv(&["--db=p", "show", "--help"]));

    // Assert
    for out in [&out, &inline] {
        assert_eq!(out.code, 0, "{}", out.stderr);
        assert!(out.stdout.contains("Usage: t show <name>"), "{}", out.stdout);
    }
}

#[test]
fn when_global_flag_precedes_command_then_command_runs_and_reads_it() {
    // Arrange
    let app = global_app().add(Command::new("where", "where the store is"), |a| {
        Ok(json!({"db": a.get("db")}))
    });

    // Act
    let shown = app.execute(&argv(&["--db", "p", "show", "ada"]));
    let read = app.execute(&argv(&["--db", "p", "where"]));
    let raw = app.execute(&argv(&["--db", "p", "raw", "x"]));

    // Assert
    assert_eq!(shown.code, 0, "{}", shown.stderr);
    assert!(shown.stdout.contains("name: ada"), "{}", shown.stdout);
    assert_eq!(read.code, 0, "{}", read.stderr);
    assert!(read.stdout.contains("db: p"), "{}", read.stdout);
    assert_eq!(raw.code, 0, "{}", raw.stderr);
    assert!(
        raw.stdout.contains("raw[3]: \"--db\",p,x"),
        "a raw command still gets every word but its name: {}",
        raw.stdout
    );
}

#[test]
fn when_global_flag_declared_then_index_lists_it() {
    // Act
    let out = global_app().execute(&argv(&["--help"]));

    // Assert
    assert_eq!(out.code, 0);
    assert!(out.stdout.contains("--db <path>"), "{}", out.stdout);
    assert!(out.stdout.contains("the store file"), "{}", out.stdout);
}

#[test]
fn when_flag_name_is_empty_then_clear_validation_error() {
    // Act
    let out = run(&["add", "ada", "--kind", "x", "--=y"]);

    // Assert
    assert_eq!(out.code, 2);
    let e = &out.stderr;
    assert!(!e.contains("unknown flag --"), "{e}");
    assert!(e.contains("`--=y` names no flag"), "{e}");
}

#[test]
#[should_panic(expected = "optional <a> before required <b>")]
fn when_optional_positional_precedes_required_then_declaration_panics() {
    Command::new("c", "c").optional("a", "a").arg("b", "b");
}

#[test]
#[should_panic(expected = "<b> after the rest positional <a>")]
fn when_positional_follows_rest_then_declaration_panics() {
    Command::new("c", "c").rest("a", "a").optional("b", "b");
}

#[test]
#[should_panic(expected = "rest <b> after optional <a>")]
fn when_rest_follows_optional_then_declaration_panics() {
    Command::new("c", "c").optional("a", "a").rest("b", "b");
}

#[test]
#[should_panic(expected = "declares `a` twice")]
fn when_positional_name_repeats_then_declaration_panics() {
    Command::new("c", "c").arg("a", "a").arg("a", "again");
}

#[test]
#[should_panic(expected = "declares `f` twice")]
fn when_flag_name_repeats_then_declaration_panics() {
    Command::new("c", "c").flag("f", "v", "f").switch("f", "again");
}

#[test]
#[should_panic(expected = "declares `a` twice")]
fn when_positional_and_flag_share_a_name_then_declaration_panics() {
    Command::new("c", "c").arg("a", "a").flag("a", "v", "a flag");
}

#[test]
#[should_panic(expected = "names no flag")]
fn when_flag_name_is_empty_or_dashed_then_declaration_panics() {
    Command::new("c", "c").flag("--f", "v", "dashed");
}

#[test]
fn when_arg_reads_an_absent_optional_then_validation_error_not_a_panic() {
    // Arrange
    let app = App::new("t", "a test app", "0.0.1").add(
        Command::new("opt", "one optional").arg("a", "a").optional("b", "b"),
        |a| Ok(json!({"b": a.arg("b")?})),
    );

    // Act
    let out = app.execute(&argv(&["opt", "x"]));

    // Assert
    assert_eq!(out.code, 2, "{}", out.stderr);
    assert!(out.stderr.contains("missing <b>"), "{}", out.stderr);
    assert!(out.stderr.contains("usage: "), "{}", out.stderr);
}

#[test]
fn when_arg_reads_an_undeclared_name_then_server_error_not_a_panic() {
    // Arrange
    let spec = Command::new("opt", "one optional").arg("a", "a");
    let args = spec.parse(&argv(&["x"])).expect("parses");

    // Act
    let err = args.arg("nope").expect_err("nope was never declared");

    // Assert
    assert_eq!(err.code, axi::ErrorCode::Server);
    assert!(err.message.contains("nope"), "{}", err.message);
    assert_eq!(args.arg("a").expect("declared and given"), "x");
}
