# Command spec, per-command help, usage-carrying errors, did-you-mean
status: built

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
- Refused, all VALIDATION_ERROR: an unknown flag; a flag with no value; a
  once-only flag given twice; a value given to a switch with `=`; a missing
  required positional or required flag; an extra positional.

`Args`: `arg(name) -> &str` (a required positional or required flag; panics
only if the name was never declared so, a programmer error), `get(name) ->
Option<&str>` (default applied), `all(name) -> Vec<&str>` (repeated flag or
rest), `on(name) -> bool` (switch).

## C. Help

- `x --help` (and `-h`) stays the slim index: name, description, each
  command's summary. Aliases are not listed. Byte-for-byte as before for the
  same summaries.
- `x cmd --help` for a known command (or alias) prints that command's block:
  `<bin> <cmd> — <summary>`, `Usage: <bin> <cmd> <usage>`, then `Arguments:`,
  `Flags:` (value placeholder, help, `(default: …)`, `(repeatable)`,
  `(required)`), and `Examples:`. A command registered raw prints its summary
  only.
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

Unit tests in `src/`: Levenshtein distance and the "close" rule.

## Notes

- Help text stays plain text, as the index already is; results and errors
  stay TOON.
- Global flags (qadre's `--db`) are stripped by the caller before dispatch, so
  they do not appear in per-command help. Worth a later slice.
- Short flags (`-x`) are not supported; `-h`/`-v` are handled by the App.

## Tests

`crates/axi-rs/tests/command_spec.rs` (the contract above), plus unit tests in
`crates/axi-rs/src/args.rs`. The locked `tests/cli_dispatch.rs` still passes
unchanged.

## Changes

- 2026-12-20: created and built (gaps 1 to 4 of the research page of 20 Dec).
