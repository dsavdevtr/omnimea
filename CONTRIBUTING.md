# Contributing to Omnimea

Thank you for helping. Reports, translations, documents and code are all welcome. По-русски тоже можно.

## Reports and ideas

- Something does not work: open an [issue](https://github.com/dsavdevtr/omnimea/issues/new/choose). Remove addresses, names and
  secrets first.
- A larger change: open an issue before writing the code, so that no work is lost.
- A vulnerability: **not** in a public issue, see [SECURITY.md](SECURITY.md).

## Code

[Building](docs/building.md) and [architecture](docs/architecture.md) tell how to start. Before a pull request:

- `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test`;
- in `app/`: `pnpm check` and `pnpm test:ui`;
- a new or updated dependency: `pnpm licenses` in `app/` rewrites the list of licences. GPL-compatible licences only;
- every text in the interface exists in English **and** Russian (`app/src/i18n.ts`). If you do not know one of them, say so, and
  we will help;
- a new behaviour comes with a test, where that is possible;
- a change to the vault format starts in `docs/sbvault-format.md`, then the code. Files written by earlier versions must stay
  readable. Cryptography uses existing, reviewed primitives only.

Checks on GitHub are started by the maintainer by hand, so they do not run at once.

One pull request, one subject. In the description say what changes for the user and how you checked it.

## Licence of contributions

By contributing you agree that your contribution is licensed under GPL-3.0-or-later together with the additional permission
for app stores in `LICENSE-EXCEPTION.md`, and, for code in `crates/sbvault` and the format documents
`docs/sbvault-format.md` and `docs/records.md`, under Apache-2.0 OR MIT.

## Developer Certificate of Origin

Every commit must be signed off (`git commit -s`), which adds a line

    Signed-off-by: Your Name <your@email>

and certifies the [Developer Certificate of Origin 1.1](https://developercertificate.org/): that you wrote the change or
otherwise have the right to submit it under the licences above.
