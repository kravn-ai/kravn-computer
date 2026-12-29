# Kravn on the computer: guide for agents

Lets a conversation use the programs of the computer. The design and what is left to do are
in `../kravn-local/docs/computer.md`. Read it before changing the permissions.

## Structure

- `src/desk.rs`: the tools, the permission for each program, the turn and the stop.
- `src/rules.rs`: what is forbidden, what is confirmed, and what counts as a terminal.
- `src/system.rs`: what each system has to know how to do. `src/mac/` is the only one today.
- `src/mac/trust.rs`: checks that whoever answers for the user is signed by the same team.
- `src/serve.rs`: the app's side. The desktop app runs it, because macOS gives the
  permission to the app.
- `src/mcp.rs` and `src/tools.json`: the model's side. `kravn-core computer <socket>` runs it,
  one for each conversation. It only passes orders to the app. It is all that `kravn-core` uses
  of this module, without the `app` feature.

## Rules

- Only the user gives permissions, in the Kravn conversation. The app asks there itself. Never
  accept an answer that comes from the MCP side.
- What `rules.rs` forbids stays forbidden in every mode, also in "No permissions".
- Text for a terminal is a command: it goes through `kravn/command`, never through
  `computer_write`. Opening a program that runs scripts is the same.
- Code editors can only be opened: Kravn's chat is inside them.
- Everything that is not about one system goes outside `src/mac/`, with its test.
- UI texts go through `say(…)` and in the thirteen languages of `../kravn-core/locales`.
- Documentation in English, code comments in Spanish, plain words.

## Tests

`cargo test`. They use a simulated system: they don't touch the computer or need permissions.
Using real programs needs the signed app with the Accessibility permission, which only the
user can give. Save test documents in a temporary folder and close only what the test opened.
