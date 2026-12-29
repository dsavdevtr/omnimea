# Third-party notices

Omnimea is built on the work of many people. The complete list of the libraries in the app, with their licences, is in
[`app/src/licenses.txt`](app/src/licenses.txt) and in the app itself: **Settings** → **About** → licences. It is made by
`pnpm licenses` in `app/`.

Besides libraries, Omnimea follows these open specifications and formats:

- **Agent Client Protocol** (Apache-2.0), <https://agentclientprotocol.com>: chats with agents.
- **OSC 7501, Program Status Protocol**: the terminal escape sequence with which a program tells its status, proposed by
  Mitchell Hashimoto (2026).
- **Agent detection manifests**: `crates/sb-core/manifests/*.toml` were written for Omnimea and are compatible with the
  declarative manifest format of [`herdrdev/herdr`](https://github.com/herdrdev/herdr) (Apache-2.0).

Names of products and services (Claude Code, Codex, Nextcloud and others) belong to their owners. Omnimea is an independent
project: it is not made, sponsored or approved by them.
