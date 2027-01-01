# Verdigris

Fast, parse-only lint pass for `.ox` files. Warnings only; never blocks a build.

    oxidized lint [--json] [--deny-warnings] <file.ox>...

It also runs inside `oxidized lsp`, so findings appear in the editor next to
`oxidized check`'s errors. Rules live in `src/verdigris.rs`:

| id | detects |
|---|---|
| `unused-variable` | `let` never read (`_` prefix silences) |
| `unreachable-code` | statements after `return`/`break`/`continue` |
| `self-assign` | `x = x` |
| `constant-condition` | `if true`, `if false`, `while false` |
| `shadowed-variable` | `let x` twice in one scope |

Design: one server, not two. Verdigris is a library module the existing LSP
calls; it needs only the lexer and parser, so it stays cheap per keystroke and
is independent of typecheck/transpiler internals. Syntax errors are left to
`oxidized check` (a parse failure yields no lint output).
