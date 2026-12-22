# Use Quill with an AI agent

Agent access lets an AI agent on your computer, such as Claude Code, Codex, Claude Desktop or Cursor, use your Telegram account through the Quill that is already running. It's off by default, and while it's off the only trace is one switch in Settings > Advanced. Turn it on in Settings > Advanced > Agent access. That page shows setup commands with the path of your installed Quill, a setup prompt you can paste into any agent, and a Terminal command row that installs the `quill` command. The lines below assume Quill is where the one-line installer puts it. On a Mac where /Applications isn't writable, the installer uses ~/Applications instead.

**First, install the `quill` command** so a terminal can find it. Without it, `quill agent --help` says "command not found", because Quill's executable lives inside its app folder. Click Install under Settings > Agent access > Terminal command, or run the first line for your system below. On macOS it adds a link at `/usr/local/bin/quill` and asks for your password (Homebrew installs already have it). On Windows (experimental) it adds Quill's folder to your PATH for `quill-cli`, and the setup installer does that too. On Linux (experimental) the one-line installer already puts `quill` on your PATH. Then open a new terminal and run `quill agent --help` (`quill-cli agent --help` on Windows).

macOS (Terminal):

```sh
/Applications/Quill.app/Contents/MacOS/quill agent install-command                     # the quill command, first
claude mcp add --scope user quill -- /Applications/Quill.app/Contents/MacOS/quill mcp   # Claude Code
codex mcp add quill -- /Applications/Quill.app/Contents/MacOS/quill mcp                 # Codex
/Applications/Quill.app/Contents/MacOS/quill agent connect claude-desktop --yes         # or cursor
/Applications/Quill.app/Contents/MacOS/quill agent install-skill                        # Quill skill for Claude Code
```

Windows (PowerShell, experimental):

```powershell
& "$env:LOCALAPPDATA\Programs\Quill\quill-cli.exe" agent install-command              # quill-cli on PATH, first
claude mcp add --scope user quill -- "$env:LOCALAPPDATA\Programs\Quill\quill.exe" mcp   # Claude Code
codex mcp add quill -- "$env:LOCALAPPDATA\Programs\Quill\quill.exe" mcp                 # Codex
& "$env:LOCALAPPDATA\Programs\Quill\quill-cli.exe" agent connect claude-desktop --yes   # or cursor
& "$env:LOCALAPPDATA\Programs\Quill\quill-cli.exe" agent install-skill                  # Quill skill for Claude Code
```

Linux (experimental):

```sh
claude mcp add --scope user quill -- ~/.local/bin/quill mcp   # Claude Code
codex mcp add quill -- ~/.local/bin/quill mcp                 # Codex
~/.local/bin/quill agent connect claude-desktop --yes         # or cursor; Claude Desktop has no official Linux build
~/.local/bin/quill agent install-skill                        # Quill skill for Claude Code
```

`agent connect` merges Quill into the app's MCP config after a backup. Any other MCP app can run Quill as a stdio server: the executable, with the argument `mcp`. Scripts and agents that don't speak MCP use the same tools from the command line: `quill agent status`, `quill agent read --chat saved`, `quill agent send --chat @some_bot --text /start`, or `quill agent call <tool> --json '{…}'` for any tool. `quill agent --help` lists every command and exit code. On Windows, run these with `quill-cli` instead of `quill.exe`. `quill.exe` is a windowed program, so a terminal doesn't wait for it or get its exit code, and `quill-cli.exe` does both.

Agents can read the chats you grant (by default Saved Messages, bots and your own channels), search them, send and edit messages, react, and manage drafts and folders. They can also make raw TDLib calls under the same grants and, if you turn on a second switch, click and type in Quill's window. Quill asks you before an agent goes outside its grants. Every send shows in an activity log, can wait for your click, and is paced to stay inside Telegram's limits.

Some limits hold whatever the agent asks. Quill never sends your data to an AI service itself; the agent you run asks Quill for it. There's no network listener, only a local socket with a per-launch token. Read receipts, online status and typing are never hidden, there's no bulk export, and Telegram's terms don't allow training AI models on your chats. The [agent guide](../src/agent/guide.md) has the tools, recipes and errors.
