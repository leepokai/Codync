# Sender profiles

Several people can share one computer's Codync: a VM or server that each of them reaches over SSH with the desktop
app or the terminal UI. They all talk to the same bots through the same loopback API and owner token, so by default a
bot can't tell who wrote a message. Sender profiles let the computer's owner name each person, and every message the
bot gets then starts with who wrote it.

This is **attribution, not authentication**: the person's client declares the login, and anyone with the owner
token can declare any login. It tells the bot who it is talking to; it grants nothing.

## Turning it on

The feature is off until `senders.json` exists in the host's data folder (`~/.codync/senders.json` for the
production host). It maps a login to a profile:

```json
{
  "alice": { "name": "Alice Martin", "notes": "Backend lead; prefers short answers" },
  "bob": { "name": "Bob" }
}
```

- `name` and `notes` are both optional. The file is read on every message, so edits apply to the next one.
- A login with no entry is still labeled, by its login alone.
- An empty file (`{}`) labels every message by login. A file that doesn't parse is reported in the host's log and
  labels by login, as if it were empty.
- A login is 1 to 64 characters of letters, digits, `.`, `_`, `@` or `-`; anything else labels nothing.

## Where the login comes from

Every loopback client sends a `Codync-User` header on its API calls; `api::http` copies it into `send`'s `sender`
field (a `sender` already in the body wins):

| Client | Login it declares |
| --- | --- |
| Desktop app (this computer or one over SSH) | `CODYNC_USER` in the app's environment, else the OS user running the app |
| Terminal UI (`codync-host tui`) | `CODYNC_USER`, else `USER` / `USERNAME` |

People who share one Unix account on the server (each running `codync-host tui` over SSH as that account) set
`CODYNC_USER` themselves, for example in the `~/.ssh/authorized_keys` entry of their key
(`environment="CODYNC_USER=alice"` with `PermitUserEnvironment` on) or in their own shell profile.

## What the bot sees

`send` resolves the profile once and stores it on the user message as `data.sender` (`login`, and `name` / `notes`
when the profile has them). `chat::prompt::of_entry` puts a `message_sender` element first inside the
message's `user_message`, before what it replies to and the words ([prompt format](../architecture/prompt-format.md));
a plain bot gets it first in the turn:

```xml
<user_message id="…">
<message_sender login="alice" name="Alice Martin">
Several people use Codync on this computer: this person wrote this message.
What the computer's owner noted about them:
Backend lead; prefers short answers
</message_sender>
ship it
</user_message>
```

A `/command` gets no element, so it still starts the prompt. With the feature off, messages carry no `sender` and the
prompt is unchanged.

## Limits

- Only a bot's own chat (`send`) is labeled. Messages to a task's thread, group rooms, the `codync-host send` CLI and
  phones (which reach the host over the E2E channel and declare no login) are not.
- No client shows the sender yet; it is in the entry's data for clients that want to.
- Memory and the per-turn reminders still speak of "the user".

Code: `host/src/chat/senders.rs` (file, login check, `data.sender`, prompt element), `host/src/api/http.rs`
(`declare_sender`), `host/src/api/bots.rs` (`send`), `host/src/tui/net.rs`, `apps/desktop/src/shared/codync-user.ts` and
`apps/desktop/src/main/host-proxy.ts`. Analytics: `message_sent.sender` (`profile` or `login`, never who).
