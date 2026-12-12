# Sender profiles

Several people can share one computer's Codync: a VM or server that each of them reaches over SSH with the desktop
app or the terminal UI, and from the phones paired with it. They all talk to the same bots, so by default a bot can't
tell who wrote a message. Sender profiles let the computer's owner name each person, with every client they use (a
laptop and a phone), and every message the bot gets then says who wrote it.

On loopback this is **attribution, not authentication**: the person's client declares the login, and anyone with the
owner token can declare any login. A paired device is known by the key its E2E channel proved, so it can't pass
itself off as another person. Either way it tells the bot who it is talking to; it grants nothing.

## Turning it on

The feature is off until `senders.json` exists in the host's data folder (`~/.codync/senders.json` for the
production host). It maps a login to a profile:

```json
{
  "alice": {
    "name": "Alice Martin",
    "notes": "Backend lead; prefers short answers",
    "logins": ["amartin"],
    "devices": ["<key of Alice's iPhone, from codync-host devices>"]
  },
  "bob": { "name": "Bob" }
}
```

- Every field is optional. The file is read on every message, so edits apply to the next one.
- `logins`: other logins that are the same person (their laptop's OS user when it differs from the key). A profile
  whose key is the login wins over another profile's `logins`.
- `devices`: the paired devices that are this person, by the key `codync-host devices` prints first on each line.
  One person can list several (a phone and a tablet).
- A login in two profiles' `logins`, or a device key in two profiles' `devices`, belongs to neither: the host
  logs a warning naming both profiles and labels it as if no profile listed it, rather than guess the person.
- A login with no entry is still labeled, by its login alone; a device no profile lists, by its own name.
- An empty file (`{}`) labels every message by login. A file that doesn't parse is reported in the host's log and
  labels by login, as if it were empty.
- A login is 1 to 64 characters of letters, digits, `.`, `_`, `@` or `-`; anything else labels nothing.

## Where the identity comes from

Every loopback client sends a `Codync-User` header on its API calls; `api::http` copies it into `send`'s `sender`
field (a `sender` already in the body wins):

| Client | Login it declares |
| --- | --- |
| Desktop app (this computer or one over SSH) | `CODYNC_USER` in the app's environment, else the OS user running the app |
| Terminal UI (`codync-host tui`) | `CODYNC_USER`, else `USER` / `USERNAME` |
| `codync-host send` and other scripts | none: their messages carry no sender (an agent on the host may run them) |

Clients that reach the host over the E2E channel (the iPhone and Android apps, a desktop app using a Codync Cloud computer
through the relay) declare nothing: `send` looks up the device by the key its channel proved, and takes the profile
whose `devices` lists it. A `sender` in such a device's request is ignored. No client change is needed: pairing
already gave each device its key and name.

People who share one Unix account on the server (each running `codync-host tui` over SSH as that account) set
`CODYNC_USER` themselves, for example in the `~/.ssh/authorized_keys` entry of their key
(`environment="CODYNC_USER=alice"` with `PermitUserEnvironment` on) or in their own shell profile.

## What the bot sees

`send` resolves the profile once (`senders::of_caller`) and stores it on the user message as `data.sender`: `login`
(the profile's key), `profile: true` when a profile matched (analytics counts it, whatever the profile holds),
`name` / `notes` when the profile has them, and `device`, the device's name, for a message from a
paired device. `chat::prompt::of_entry` puts a `message_sender` element first inside the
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

- Only a bot's own chat (`send`) is labeled. Messages to a task's thread, group rooms and the `codync-host send` CLI
  are not.
- There is no web client to label: the website only documents Codync, and outside apps over MCP (`outside_app`) are
  apps, not people.
- No client shows the sender yet; it is in the entry's data for clients that want to.
- Memory and the per-turn reminders still speak of "the user".

Code: `host/src/chat/senders.rs` (file, login check, device lookup, `data.sender`, prompt element),
`host/src/api/http.rs` (`declare_sender`), `host/src/api/bots.rs` (`send`), `host/src/tui/net.rs`,
`apps/desktop/src/shared/codync-user.ts` and `apps/desktop/src/main/host-proxy.ts`. Analytics: `message_sent.sender`
(`profile`, `login` or `device`, never who).
