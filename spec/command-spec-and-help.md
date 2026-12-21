# Command spec, per-command help, usage-carrying errors, did-you-mean
status: in-progress

Each command declares its arguments once. That declaration drives three
things: `x cmd --help` prints that command's block, the library parses the
command's arguments, and every validation error carries the command's usage
line and a command that works. Unknown commands and flags get "did you mean".

Ruled by the driver on 20 Dec 2026 (the research page on agent guidance and
axi CLIs, "What axi-rs does today, and what to change", gaps 1 to 4). Gap 5
(next-step hints on success) comes later. Errors stay on stderr (the driver
agreed on that page).

## A. Declaring a command

`axi::Command::new(name, summary)` with builder methods:

- `.arg(name, help)`: a required positional, in order.
- `.optional(name, help)`: an optional positional, after the required ones.
- `.rest(name, help)`: one or more trailing words (required, at least one).
- `.flag(name, value, help)`: `--name <value>`, optional, at most once.
- `.required_flag(name, value, help)`: `--name <value>`, must be given once.
- `.repeated_flag(name, value, help)`: `--name <value>`, any number of times.
- `.flag_default(name, value, help, default)`: optional, at most once; reads
  as `default` when absent, and help shows the default.
- `.switch(name, help)`: `--name`, takes no value.
- `.example(command_line, what)`: 1 to 3 per command, shown in help and used
  as the "a call that works" suggestion on a validation error.
- `.alias(name)`: a hidden alias for the command; it dispatches, it is not
  listed in any help.

Declarations are checked as they are built; a mistake is a programmer
error and panics with a message naming the command: a name declared twice
(positionals and flags share one namespace); a flag name that is empty,
starts with `-` or holds `=`; a required positional after an optional or
rest one; a rest positional after an optional one; anything after the rest
positional.

`App::add(command, handler)` registers it; the handler receives parsed
`axi::Args` instead of raw strings. `App::command(name, summary, handler)`
(raw args) stays for callers that parse their own.

## B. Parsing

`Command::parse(&self, argv) -> Result<Args, AxiError>` (public, so callers
can parse in-process without the App):

- `--name value` and `--name=value`; a value is taken verbatim, even `-` or a
  word starting with `-`.
- `--` ends flags: every later word is positional.
- A word that is not `--…` is positional (`-` included).
- Refused, all VALIDATION_ERROR: a word `--=…` (``` `--=x` names no flag ```,
  with a suggestion to put `--` before a literal); an unknown flag; a flag with no value; a
  once-only flag given twice; a value given to a switch with `=`; a missing
  required positional or required flag; an extra positional.

`Args`: `arg(name) -> Result<&str, AxiError>` (a required positional or
required flag, always `Ok` after a successful parse; a declared name that
was not given is a VALIDATION_ERROR `missing <name>` / `--f <v> is
required`, which the App gives the usage line; a name never declared is a
SERVER_ERROR; it never panics), `get(name) ->
Option<&str>` (default applied), `all(name) -> Vec<&str>` (repeated flag or
rest), `on(name) -> bool` (switch).

## C. Help

- `x --help` (and `-h`) stays the slim index: name, description, each
  command's summary. Aliases are not listed. Byte-for-byte as before for the
  same summaries.
- `x cmd --help` for a known command (or alias) prints that command's block
  (global flags and their values before `cmd` are skipped when finding it):
  `<bin> <cmd> — <summary>`, `Usage: <bin> <cmd> <usage>`, then `Arguments:`,
  `Flags:` (value placeholder, help, `(default: …)`, `(repeatable)`,
  `(required)`), and `Examples:`. A command registered raw prints its summary
  only (`<bin> <cmd> — <summary>`, no usage line: its arguments are unknown).
- `--help`/`-h` (and `--version`/`-v`/`-V`) count only where a flag can
  stand: not after `--`, and not as the value of a flag that takes one (a
  global flag, or the command's own flag when it has a spec). So
  `t say -- --help` and `t add x --kind --help` pass the word through.
- `x nope --help` (unknown command) prints the index, as before.

The usage line: required positionals `<name>`, optional `[<name>]`, rest
`<name>...`, required flags `--f <v>`, optional `[--f <v>]`, repeated
`[--f <v>]...`, switches `[--s]`.

## D. Errors

`AxiError` gains `usage: Option<String>`, encoded after `code` as
`usage: <bin> <cmd> …` when set.

- A parse error, or a VALIDATION_ERROR from the handler with no usage set,
  gets the command's usage line. When the command has an example, its first
  example is appended as a suggestion: ``Example: `<example>` ``. No
  "see --help" suggestion on a known command.
- Unknown flag: message `unknown flag --x for <cmd>`; a suggestion
  ``Did you mean `--y`?`` when one is close; then either the command's flags
  (``<cmd> takes: --a <v>, --b``) or `<cmd> takes no flags`.
- Unknown command: NOT_FOUND, exit 3, message `Unknown command: <name>` (the wording it had before); a
  suggestion ``Did you mean `<bin> <cmd>`?`` when one is close (aliases count,
  the canonical name is suggested); then ``Commands: a, b, c``; then
  ``Run `<bin> --help` for what each does``.
- Close means Levenshtein distance at most 1 for names of up to 4
  characters, at most 2 otherwise, or one name a prefix of the other; at most
  3 suggestions, nearest first.

Not-found classes for a handler's own lookups stay the caller's job (qadre maps
its store's not-found to NOT_FOUND).

### Test contract — `crates/axi-rs/tests/command_spec.rs`

An app `t` with:
`show <name>` (summary "show one thing", example `t show ada`),
`add <name> [<note>] --kind <k> (required) [--tag <t>]... [--by <who>, default hand] [--force]`,
`say <words>...`, hidden alias `ls` for `list`, and a raw `raw` command.

- `when_command_help_then_prints_that_commands_block_not_the_index`:
  `t add --help` shows `Usage: t add <name> [<note>] --kind <k> [--tag <t>]... [--by <who>] [--force]`,
  each flag with its help, `(default: hand)`, `(repeatable)`, `(required)`, the
  examples; not other commands' summaries; exit 0, stderr empty.
- `when_index_help_then_unchanged_and_aliases_hidden`: `t --help` lists `show`
  and `list`, not `ls`.
- `when_args_parse_then_handler_gets_positionals_flags_defaults_and_switches`:
  `t add ada --kind x --tag a --tag=b --force` gives the handler
  `name=ada`, `kind=x`, tags `[a,b]`, `by=hand`, force on, note absent.
- `when_double_dash_then_later_words_are_positional`: `t say -- --not-a-flag`
  passes `--not-a-flag` as a word.
- `when_unknown_flag_then_validation_with_usage_did_you_mean_and_valid_flags`:
  `t add ada --kind x --tagg a` exits 2; stderr has `unknown flag --tagg`,
  ``Did you mean `--tag`?``, the `usage:` line, and `--kind`, `--by`.
- `when_flag_on_command_without_flags_then_says_it_takes_none`:
  `t show ada --x 1` says `show takes no flags`.
- `when_missing_positional_or_required_flag_then_usage_and_example`:
  `t show` exits 2 with `missing <name>`, `usage: t show <name>`,
  ``Example: `t show ada` ``, and no `--help` suggestion; `t add ada` says
  `--kind <k> is required`.
- `when_extra_positional_or_flag_twice_then_validation`: `t show a b`
  (`unexpected argument b`); `t add a --kind x --kind y` (`--kind given twice`).
- `when_handler_returns_validation_then_usage_is_attached`: a handler's
  `AxiError::validation("bad kind")` reaches stderr with the usage line; a
  NOT_FOUND from the handler does not get one.
- `when_unknown_command_is_close_then_did_you_mean_and_command_list`:
  `t shwo` exits 3 with ``Did you mean `t show`?``, `Commands:`, and `--help`.
- `when_alias_used_then_dispatches_to_command`: `t ls` runs `list`.
- `when_raw_command_then_args_pass_through_unparsed`: `t raw --anything x`
  still reaches the handler as raw strings.
- `when_parse_called_directly_then_same_errors_without_app`:
  `Command::parse` on the `show` spec with `[]` is a validation error naming
  `<name>`.

Added after the review of 21 Dec 2026:

- `when_raw_command_help_then_summary_only_with_no_usage_line`:
  `t raw --help` prints `t raw — raw args`, no `Usage:`.
- `when_help_word_follows_double_dash_then_it_is_a_positional`:
  `t say -- --help` (and `-h`, `-v`) passes the word to the handler.
- `when_help_word_is_a_flags_value_then_it_is_the_value`:
  `t add x --kind --help` (and `-h`) gives `kind` that word.
- `when_help_is_a_switch_neighbour_then_it_is_still_help`:
  `t add x --force --help` prints add's block.
- `when_global_flag_precedes_command_help_then_prints_that_commands_block`:
  with global `--db <path>`, `t --db p show --help` and `t --db=p show --help`
  print show's block.
- `when_global_flag_precedes_command_then_command_runs_and_reads_it`:
  `t --db p show ada` runs show; a spec handler reads `db` with `get`; a raw
  command gets `--db p x`.
- `when_global_flag_declared_then_index_lists_it`.
- `when_flag_name_is_empty_then_clear_validation_error`: `--=y` names no flag.
- Declaration panics: optional before required, anything after rest, rest
  after optional, a positional or flag name twice, a positional and a flag
  sharing a name, a dashed flag name.
- `when_arg_reads_an_absent_optional_then_validation_error_not_a_panic`:
  `arg("b")?` on an absent optional exits 2 with `missing <b>` and the usage.
- `when_arg_reads_an_undeclared_name_then_server_error_not_a_panic`.

Unit tests in `src/`: Levenshtein distance and the "close" rule.

## Notes

- Help text stays plain text, as the index already is; results and errors
  stay TOON.
- Global flags: `App::global_flag(name, value, help)` declares a
  `--name <value>` that may come before the command word. The App skips it
  and its value when finding the command; the index lists it under
  `Global flags:` (only when one is declared, so the index is otherwise
  unchanged). A spec command's handler reads it with `Args::get` (taken out
  of the words before parsing, unless the command declares a flag of that
  name itself); a raw command still gets every word but its name. Callers
  that strip their own (qadre's `--db`) can keep doing so.
- Short flags (`-x`) are not supported; `-h`/`-v` are handled by the App.

## Tests

`crates/axi-rs/tests/command_spec.rs` (the contract above), plus unit tests in
`crates/axi-rs/src/args.rs`. The locked `tests/cli_dispatch.rs` still passes
unchanged.

## Changes

- 2026-12-20: created and built (gaps 1 to 4 of the research page of 20 Dec).
- 2026-12-21: review fixes: raw command help is its summary only; help and
  version words are found only where a flag can stand; global flags;
  `--=x`; declaration checks; `Args::arg` returns a `Result`.
