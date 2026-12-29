# AI agents

[Русский](ru/agents.md) · [All documents](README.md)

Coding agents such as Claude Code or Codex run **on your server**. Omnimea shows them, talks to them, and
tells you when one of them needs you. Omnimea has no AI of its own: you use your own agent and your own
account with its maker.

- [Two ways to work](#two-ways-to-work)
- [Starting an agent](#starting-an-agent)
- [The chat](#the-chat)
- [Permissions: what an agent may do](#permissions-what-an-agent-may-do)
- [Going back](#going-back)
- [Several agents and devices](#several-agents-and-devices)
- [Limits, waking up and schedules](#limits-waking-up-and-schedules)
- [What Omnimea leaves on the server](#what-omnimea-leaves-on-the-server)

## Two ways to work

| | **Chat (ACP)** | **Terminal (tmux)** |
|---|---|---|
| What it is | A chat window. The agent sends its steps, edits and questions as data. | The agent's usual text screen in a `tmux` session. |
| Best for | Phones, reading changes, answering questions | Everything the agent's own screen can do |
| Needs | An agent that supports ACP | `tmux` on the server |

ACP is the [Agent Client Protocol](https://agentclientprotocol.com), an open way for programs to talk to agents.

**Chat (ACP):** Antigravity CLI, Claude Code, Codex CLI, OpenCode, GitHub Copilot CLI, Qwen Code, Kimi Code, Cline,
Auggie, Grok Build, Kilo Code, Goose, Mistral Vibe.

**Terminal (tmux):** Claude Code, Codex, Antigravity, OpenCode, Aider, Gemini, Goose, Cline.

We do not test every version of every agent. If one behaves oddly, please
[tell us](https://github.com/dsavdevtr/omnimea/issues) its name and version.

## Starting an agent

1. Click a host. Omnimea connects and shows the agents and sessions running there.
2. Choose **New agent**, the agent, the project folder, and how it runs: chat or terminal.
3. If the agent is not installed, Omnimea shows the command that installs it, and puts it into the terminal if you
   like. It never installs anything by itself. Agents that come as npm packages need Node.js 22 or newer.
4. If the agent asks you to sign in, do that on the server, in the terminal. Omnimea does not see your password or
   token, and does not copy it.

For separate work in the same project, turn on **Create isolated Git Worktree**: the agent gets its own copy of
the folder on its own branch. If the project has an `.omnimea-setup.sh`, Omnimea shows the script and runs it only
after you approve it.

## The chat

<img src="images/en/desktop-agent.png" alt="An agent chat" width="720">

- **Steps** can be opened: the command and its output, the edit and its lines.
- **The plan** above the input shows what is done and what is left.
- **Questions** come with buttons. You can also type an answer of your own.
- **While the agent works**, Enter puts your message in the queue. **Now** (Alt+Enter) gives it to the agent without
  waiting.
- **Files and pictures**: attach, drop or paste them. They are copied to the project folder on the server.
- **Model and effort** are switched under the input field, if the agent offers a choice.
- **Goal**: the agent goes on until it is reached (agents that support it).
- **Continue in a copy** starts a second chat from the same conversation, also from an earlier message.
- **Quick actions** run your own snippets in the project folder and can hand the result to the agent.
- **Handoff** passes the task to another agent, with the branch, the state of the files and the last messages.

If the connection drops, the agent goes on working on the server. The chat catches up when you are back.

## Permissions: what an agent may do

An agent acts with the rights of the user you logged in as. It can do on the server what that user can do.

The mode under the input field sets when it must ask. The names depend on the agent, from "only plans" through
"asks about each command" to **Full access**, where it runs any command without asking.

> Use **Full access** only where nothing important can be broken: on a test server, in a container, or under a user
> with few rights. An agent can make mistakes, and text it reads on the web or in a file can mislead it.

Omnimea never gives a permission by itself.

## Going back

In a project under Git, open **Git Diff** in the chat's menu:

- see the changes file by file, and comment on lines; the comments go to the agent;
- **Checkpoints** are snapshots of the project. Omnimea makes one before each task you give to an idle agent, and
  you can add one yourself. The last 25 are kept. **Restore** brings the files back; before that, the present state
  is saved too.

A checkpoint holds only files that Git already tracks. New files you have not added to Git are not in it, and it
cannot undo what a command did elsewhere, for example in a database. Commit your work before a big task.

## Several agents and devices

**Agents** in the side menu is one list for all connected servers: who waits for an answer, who works, who is done.
Notifications are set in **Settings** → **Agent notifications**.

One chat can be open on several devices at once. All see the same messages, and any of them may write or answer.

## Limits, waking up and schedules

- **Limits** of your plan are shown as the agent itself reports them, or as it has saved them on the server. Omnimea
  does not ask the maker's service about them. Some agents tell nothing, then nothing is shown.
- **Wake later** sends a message at a set time, for example when the limit is back. The server does it, so your
  device may be off.
- **Start the limit on a schedule** sends the agent one short request at the times you choose, so that its usage
  window begins then. This uses `cron` on the server and a little of your limit. It is off until you turn it on. Check
  that the terms of your plan allow it.

## What Omnimea leaves on the server

There is no service to install and no port to open. These files appear only if you use the feature:

| Where | What it is |
|---|---|
| `~/.cache/omnimea/` | Running chats, a small helper script, wake-ups, the log of scheduled requests |
| `.omnimea-uploads/` in the project (or `/tmp/omnimea-uploads`) | Files you attached, handoff notes |
| `refs/omnimea/checkpoints/` in the project's Git | Checkpoints. They are not pushed by an ordinary `git push`. |
| `tmux` session `omnimea-actions` | Quick actions |
| Lines marked `# omnimea-nudge` in `crontab` | Scheduled requests |

To clean up: end the chats, turn off the schedules, then delete these files.

```sh
rm -rf ~/.cache/omnimea
crontab -l | grep -v '# omnimea-nudge' | crontab -
```

Agents and scripts on the server can use the chats too: see [the command line](cli.md#omnimea-acp-on-the-server).
