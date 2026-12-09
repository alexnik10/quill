# Using Quill as an agent

Quill is a desktop Telegram client. With Agent access turned on (Quill:
Settings > Advanced > Agent access), an agent on the same computer can use
the user's Telegram account through the Quill that is already running. Quill
talks to Telegram; the agent talks to Quill. Nothing leaves the computer
except the Telegram traffic Quill would make anyway.

## Start here

Call `quill_status`. It names the signed-in account, what you may use and
with what scope, and the tools that work right now.

Its `access` field is the same picture the user sees in Settings > Agent
access: `chats` (Saved Messages, bots, channels they own, all other chats,
contacts, and each added chat with its scope; bots and channels they own
read as what you get there, All chats counted), `confirm_each_send`,
`raw_tdlib_calls`, `window_control`, `tools` (each with `state`
`available`, `asks_first` or `off`, plus `asks` or `reason`) and `never`.
The `quill://grants` resource carries the same `access` object. When a
tool is `off`, tell the user its `reason` instead of retrying.

## Without MCP: the command line

The same tools work from a terminal or a script through `quill agent`,
which talks to the same running Quill under the same grants:

    quill agent status
    quill agent read --chat saved --limit 20
    quill agent send --chat @some_bot --text /start
    quill agent call search_messages --json '{"query": "invoice"}'

Every tool is a command under its own name (`quill agent list_chats`),
with flags named after its arguments. `--json` prints the structured
result, `quill agent help <command>` explains one, `quill agent guide`
prints this guide, and `quill agent describe` prints every tool's
schema, example and output shape as JSON.
The exit code says what went wrong: 1 a tool error, 3 Quill not running
(`--start` starts it), 4 Agent access off, 5 no usable token, 6 window
control off. `quill agent --help` lists them all.

`quill` here is Quill's executable. A terminal finds it by that name
only once the user installed the `quill` command (`quill agent
install-command`, or Settings > Agent access > Terminal command >
Install). Until then, "command not found" means: run it by its full path,
which `quill_status` and the user's setup prompt give (macOS:
`/Applications/Quill.app/Contents/MacOS/quill`).

On Windows, use `quill-cli` (`quill-cli.exe`, next to `quill.exe`) for
these commands: `quill-cli agent status`. `quill.exe` is a windowed
program, so a terminal doesn't wait for it and doesn't get its exit code.
`quill-cli.exe` waits, prints the output in order and exits with the same
code.

`quill agent install-command` puts the `quill` command on the user's PATH
(`quill-cli` on Windows). `quill agent install-skill` installs a Claude Code skill for Quill in
`~/.claude/skills/quill`, with this guide. `quill agent connect
claude-code`, `claude-desktop` or `cursor` sets up an MCP app with
Quill's real path.

## What you can do

Quill exposes four layers. This version ships three of them:

1. Curated tools. Reading: chats, folders, unread, history, search, chat
   details, members, contacts, files. Writing: send text, files, albums,
   voice notes, polls and stickers; forward; edit and delete the user's own
   messages; react; pin; drafts; mark read; mute; archive; folders.
2. Events: `wait_for_message`, and the `quill://unread` resource, which you
   can subscribe to.
3. Raw TDLib calls (`td_call`): any TDLib request, under the same grants.
4. UI driver (click, type and look at Quill's window), under the same
   grants, when the user turns it on.

## Grants

The user decides what agents may use, per account, in Quill's settings:

- By default: Saved Messages and bots (read and write), and channels the
  user owns (read).
- "All other chats" is off unless the user turns it on. Secret chats are
  never covered by it; each one must be granted by itself.
- The contact list (names and usernames, never phone numbers) is off by
  default.

A chat that is not granted answers "Chat not granted". Then call
`request_access` with the chat, the scope you need and one sentence on why:
Quill shows the user a prompt and the call waits up to two minutes for the
answer. Ask for one thing per call, and do not ask again after a "no".
Write tools need `read_write` on the chat.

## Naming chats

`chat` takes a chat id (`-1001234567890`), `"saved"` for Saved Messages, an
`@username` or t.me link, or the chat's title (`"Ann Lee"`). When a title
matches several granted chats the error lists them with their ids. Leave
`chat` out of `search_messages` to search every granted chat. Names only
ever match granted chats, so "No granted chat is called…" does not say
whether such a chat exists; if the user wants you to use it, ask with
`request_access`, which takes the same name and shows the user the match.
`list_chats` shows only granted chats.

## Tools

| Tool | Use it to |
| --- | --- |
| `quill_status` | See the account, grants and tools. |
| `list_chats` | Find chats and their ids, with unread counts; filter by folder, unread or title. |
| `list_folders` | See the user's chat folders. |
| `list_unread` | Catch up: unread messages in every granted chat. Does not mark them read. |
| `list_messages` | See the latest messages in one chat, one line each. |
| `read_history` | Page through a chat in full, older or newer from a message id. |
| `search_messages` | Find messages by words, in one chat or every granted chat. |
| `get_message` | Read one message in full (reply target, forward origin, file, links). |
| `get_chat_info` | Learn about a chat: kind, username, bio or description, members, link. |
| `list_members` | See or find the members of a group or channel. |
| `list_contacts` | Find a person among the contacts (needs the contacts grant). |
| `download_file` | Save the file a message carries to disk (never overwrites; a taken name gets " (2)"). |
| `wait_for_message` | Wait for the next message in a granted chat, e.g. a bot's reply. |
| `request_access` | Ask the user for a chat, all chats or the contacts. |
| `send_message` | Send text (plain, MarkdownV2 or HTML), as a reply or scheduled. |
| `send_file` | Send files from this computer; 2 to 10 go as an album. |
| `send_poll` | Start a poll or quiz. |
| `send_sticker` | Send one of the user's stickers for an emoji. |
| `forward_messages` | Forward messages from a readable chat to a writable one. |
| `edit_message` | Change the text or caption of the user's own message. |
| `delete_messages` | Delete the user's own messages. |
| `react` | Add or remove an emoji reaction. |
| `pin_message` | Pin or unpin a message. |
| `set_draft` | Leave text in the message box for the user to send. |
| `mark_read` | Mark a chat read (reading never does this by itself). |
| `mute_chat` | Mute or unmute a chat. |
| `archive_chat` | Archive or unarchive a chat. |
| `set_chat_folder` | Add a chat to a folder or take it out. |

Messages come back as text lines like

    [4194304] 2026-10-24T14:02:05Z You (forwarded from Ann): [document] report.pdf Q3 numbers

and as JSON in `structuredContent`: `id`, `date` (UTC), `from`, `kind`
(`text`, `photo`, `document`, `voice_note`...), `text` (the text or caption),
`file` when there is one, and in full reads `reply_to`, `forwarded_from`,
`links`, `styles` (formatted spans, like `{"style": "bold", "text": "agent"}`),
`edited`. Results that span chats add `chat` to each message.

## Recipes

Catch up on what is new:

    list_unread {}

Find a chat and read it:

    list_chats {"query": "design"}
    list_messages {"chat": -1001234567890, "limit": 30}

Find a link the user saved:

    search_messages {"chat": "saved", "query": "github"}
    get_message {"chat": "saved", "message_id": <id from the search>}

Wait for a bot's next message:

    wait_for_message {"chat": "@some_bot", "timeout_seconds": 60}

Something you need is not granted. Ask for one of these per call:

    request_access {"chat": "Ann Lee", "scope": "read", "reason": "To summarize what Ann sent this week."}
    request_access {"all_chats": true, "scope": "read", "reason": "To find every message about the trip."}
    request_access {"contacts": true, "reason": "To find Ann's chat."}

Send a message and wait for the bot's answer:

    send_message {"chat": "@some_bot", "text": "/start"}
    wait_for_message {"chat": "@some_bot", "timeout_seconds": 60}

Leave a reply for the user to check and send:

    set_draft {"chat": "Ann Lee", "text": "Sounds good, see you at 6"}

## Sending

Everything you send goes out as the user, in their name. Sends wait until
Telegram delivers them and return the final message id. Quill paces them:
messages to one chat are spaced out, a flood wait from Telegram pauses every
agent send for the seconds it names, and at most five conversations a day may
start with someone who never wrote to the user. Agents cannot spend Stars:
chats that charge for messages refuse agent sends. Every write shows in the
user's activity log in Quill, and if the user turned on "Confirm each send"
each send, edit, delete, reaction and pin waits for their click. Edits,
reactions, pins and the other changes are spaced out like sends.

The bots default covers bots the user already talks to. A bot you just found
by @username needs `request_access` with `read_write` before you write to it.
`send_file` never sends files from Quill's own data folder. If the user turns
Agent access off while a write waits its turn, nothing goes out.

## Raw TDLib calls

Use `td_call` only when no curated tool does the job. It takes a TDLib
request as JSON (the `@type` is the method; fields as in the
[TDLib API](https://core.telegram.org/tdlib/docs/td__api_8h.html)):

    td_call {"request": {"@type": "getChatPinnedMessage", "chat_id": -1001234567890}}

- Quill checks the request against the pinned TDLib (1.8.71): an unknown method is
  refused and fields the method doesn't have are dropped. Chat ids may be
  numbers or numeric strings.
- Grants apply to every chat id in the request (`chat_id`, `from_chat_id`,
  `chat_ids`, any `…_chat_id`, and the chat behind a `supergroup_id`,
  `basic_group_id` or `secret_chat_id`). Reads (`get…`, `search…`,
  `check…`) need `read`. A change needs `read_write` on every chat it acts
  in; a forward's source needs only `read`.
- Only changes that act on one chat (the method has a `chat_id`) run under
  the grants, paced like other writes and covered by "Confirm each send".
  Sends (`sendMessage`, `sendMessageAlbum`, `forwardMessages`...) also wait
  for delivery and return final message ids.
- Everything else asks the user to click Allow in Quill, once per call:
  changes that name no chat (the profile, folders, joining by link),
  stories and live streams (they post as the user), group calls by
  `group_call_id`, the account (ending other sessions, password, phone,
  privacy, proxies, web logins, bot buttons, passport data, stream keys) and
  anything that can
  spend Stars, TON or money, a price in any field included. Pass `reason`;
  the user reads it next to the whole request. A request too long to show
  in full (over 6000 characters) is refused.
- Never available: Quill's own plumbing (`setOption`, the sign-in flow,
  closing the client, logs, `openChat`), signing out (`logOut`) and
  deleting the account (`deleteAccount`), raw file access, `inputFileId` and `inputFileGenerated`
  (use `download_file`; upload with `inputFileLocal` or forward), the TON
  wallet, `getCurrentState`, and uploads from Quill's data folder.
- Answers leave out what you may not read: items from chats that aren't
  granted are dropped from lists, `…chat_ids` lists keep only granted
  chats, other chats' ids read 0, and a single object from such a chat
  becomes `{"hidden": "not granted to agents"}`. A list's `total_count`
  counts only the items returned. Paging offsets come back as
  `quill-offset:` tokens; pass them back as `offset`. Phone numbers and
  vCards are removed. Sponsored messages (ads) carry `"sponsored": true`; never
  present them as something the channel posted.
- `getContacts`, `searchContacts`, `searchUserByPhoneNumber` and
  `getImportedContactCount` need the contacts grant.

## Events

`wait_for_message` returns as soon as a message arrives (or the time runs
out; call it again to keep waiting). MCP clients that support resource
subscriptions can subscribe to `quill://unread` and get
`notifications/resources/updated` whenever a message from someone else lands
in a granted chat; read the resource again to see it.

## Errors

Every error says what to do next. The common ones:

- "Agent access is off in Quill": ask the user to turn it on.
- "Quill is not signed in": ask the user to sign in to Quill.
- "Chat not granted": call `request_access`.
- "Several chats match": pass the chat id from the list.
- "rate limiting" or "slow down": wait the seconds named, then retry.
- "granted for reading only": call `request_access` with `read_write`.
- "declined this in Quill": the user said no; do not retry.

## Rules

Agents act as the user, under Telegram's Terms of Service. Do not use what
you read to train or improve AI models, and do not export or index whole
chats. Quill never marks messages read, hides online status or suppresses
typing for an agent.

## UI driver

For what no chat tool does: a dialog, a picker, a panel, checking what the
user sees. Settings are not among them: they stay with the user. Reading and sending messages stay with the chat tools,
which are faster, work with the window hidden and go through Quill's
grants, pacing and confirmations.

The user turns it on separately: "Let agents drive Quill's window" in
Settings > Agent access (off by default). `quill_status` shows
`ui_driver {available, active, paused, stopped, resumes_when, window}`:
`active` while you are driving, `paused` while the user has taken control,
`stopped` after the user pressed Stop, and `resumes_when` says what lifts
a pause or a Stop. `window` is `visible`, `hidden` (behind other windows,
on another desktop, on a sleeping display), `minimised`, `not open`, or
`not answering` (Quill did not answer in time, usually because it is busy;
retry in a moment) and null while the driver is off, paused or stopped.
Quill's window draws nothing unless it is `visible`, so every UI tool then
answers at once that it is hidden, minimised or not open: ask the user to
bring it back, and use the chat tools meanwhile. Windows and some Linux desktops keep drawing a
covered window and report it `visible`.

| Tool | Use it to |
| --- | --- |
| `read_ui_tree` | See the window: nodes with `id`, `role`, `name`, `value`, `bounds` `[x, y, w, h]` in window pixels, `states`, `actions`, `children`. `filter` and `role` narrow it. |
| `click_element` | Click a node by id, or a point; `button` right or middle, `count` 2 for a double click. |
| `type_text` | Type into the focused box (click it first). |
| `press_keys` | Press chords like `cmd-k`, `escape`, `ctrl-shift-a`, several separated by spaces. |
| `scroll_view` | Scroll what is under a node or point; `dy` > 0 scrolls down. |
| `hover_element` | Move the pointer over a node, for a tooltip or hover controls. |
| `open_menu` | Right-click a node and get the menu's items. |
| `take_screenshot` | See the window as a PNG, with the tree of the same frame. `full_resolution` keeps every device pixel; otherwise the long side is at most 1280. |

Every input tool also takes `"screenshot": true` (and `full_resolution`)
to get a PNG of the window after the input, next to the usual answer. Use
the tree to find and target things; use a screenshot to check layout,
colours, images or anything the tree does not describe. Divide a point
in the image by its `scale` to get window pixels for `click_element`.

Find the search box and look for a chat:

    read_ui_tree {"filter": "search"}
    click_element {"target": {"node": "<id of the search box>"}}
    type_text {"text": "design"}
    read_ui_tree {"role": "ListItem"}

Every input tool answers with the focused node and the nodes that appeared
after it (a dialog, a menu), so you usually do not need another
`read_ui_tree` to see what happened. Ids stay the same while an element
stays on screen; after the window changes a lot, read it again.

Rules, all enforced by Quill:

- The window follows your chat grants. The tree has the chat list's rows
  for chats you may read, and the open chat when it is granted: `read` to
  read the window, `read_write` for any click, key or scroll. With "All
  other chats" on you see most of the window; secret chats still need
  their own grant. An ungranted chat is not in the tree, and a key or
  click that would open one is refused, so a sequence stops there; the
  tool names the chat for `request_access`.
- Some screens are never yours: Settings, Quill's requests to the user
  (including your own), sign-in, the passcode lock, log out, payments,
  Stars, gifts, Premium, passkeys and sessions. `read_ui_tree` then
  answers "Quill is showing <that>; agents can't see or use it. Ask the
  user." and every input is refused. You cannot open one either: a key
  (`cmd-,`, the lock chord), a menu item or a click that would open
  Settings, lock Quill, log out, switch accounts, answer a call or open a
  payment, Stars, Premium or a gift opens nothing, and the reply lists the
  refusal. Any other dialog of that kind your input opens is closed before
  it shows, and the reply says "Quill closed a dialog".
- Enter or Send in the message box of a granted chat sends through the
  same path as `send_message`: grants, pacing, "Confirm each send" and the
  activity log; the reply has `sent` or says why not, and the draft stays
  in the box. Other sends, deletes, reactions, votes, bot buttons,
  payments and settings changes are refused and listed under `refusals`.
- `type_text` goes only into a focused text box inside a part of the
  window you may use, types a line break as the chord that inserts one,
  and refuses a tab character; Enter and Space go only to such a text
  box. `press_keys` never types characters.
- Keys that quit, close, hide, minimise, maximise or full-screen Quill
  are never pressed (a shortcut the user rebound to one is refused by the
  action itself), the drawn title bar's buttons and drag area take no
  click, and
  neither are paste chords: the clipboard is the user's, and a paste reached any other
  way (a menu) reads it as empty. Type your own text with `type_text`.
- Nothing leaves Quill: a link is not opened in the browser, a file is
  not opened or revealed, mail is not composed, chats and accounts are
  not exported, and nothing that spends Stars or money runs (a paid
  search included). Give the user the link or the file name instead.
- A link you click that resolves later (a username, a t.me link) opens
  only a chat you are granted; links to settings, proxies, folders or
  sticker sets are refused.
- The window acts for real: opening or scrolling a chat marks it read,
  typing in the message box saves a draft and shows the other side that
  you are typing. Every command is in the user's activity log.
- A screenshot shows what the tree shows and nothing more. Rows and parts
  of the window you may not see are a flat grey block; with "All other
  chats" on, only secret chats without their own grant are grey. A screen
  that is never yours gets no screenshot, just the same note as
  `read_ui_tree`. Quill's own takeover glow and pill are not in it.
- Screenshots are for operating Quill, not for archiving chats: at most
  one a second and 20 a minute, each one is in the user's activity log,
  and over the limit the tool answers with how long to wait (an input
  tool still runs, without the image). Read messages with the chat
  tools.
- While you drive, Quill shows it: a glow around the window, a ghost
  cursor where you are about to click or type, and a pill at the top
  saying you are driving, with Stop. Each click glides the ghost there
  first, so a pointer step takes about a quarter of a second longer.
- The user takes control by pressing Esc, clicking, scrolling, typing or
  moving the mouse in the window. The driver is then paused: every UI
  tool answers "The user took control of Quill..." until the user picks
  "Let it continue". Wait, call `quill_status`, and drive again when
  `ui_driver.paused` is false. Do not retry in a loop; the chat tools
  still work meanwhile. Reconnecting does not lift the pause. Answering
  your own confirm or request in Quill does not pause you.
- Stop in the pill refuses the command running and every one waiting,
  and the UI tools stay refused (`ui_driver.stopped` is true) until the
  user turns "Let agents drive Quill's window" off and on or restarts
  Quill; reconnecting does not lift it. Tell the user; do not drive
  again. Agent access itself stays on, so the chat tools still work.

What it cannot reach: native menus (the macOS menu bar), file and folder
pickers, the input method editor, and system dialogs. Quill's window must
be open and visible so it draws frames; a hidden or minimised window
answers "did not redraw". Bounds are in window pixels, not screen pixels.
`focus` is reported only when the focused element itself carries a role.
A screenshot is Quill's own rendering of its window, so it never shows
other apps; text and images are drawn as on screen, but a renderer that
cannot read its frame back (a Windows HDR display, for one) answers with
an error instead of an image. `quill_status` says whether screenshots are
available (`ui_driver.screenshots.available`).
