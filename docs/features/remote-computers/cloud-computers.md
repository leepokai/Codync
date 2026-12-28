---
description: Read before you change what someone is told before a cloud computer's bot gets files, shell or the screen of another computer, or how a host knows which members are cloud computers.
---

# Cloud computers and access to other computers

A cloud computer is a machine its provider runs: whoever runs it can use whatever its bots may. So before one of its
bots gets files, shell or the screen of another computer, Codync says so, names the provider when it is known, and goes
on once the user allows it. It is a warning, never a limit: a trusted provider's computer can have every grant, and
grants given before stay as they are. What bots may do by messages is the [access
rules](../codync-network.md#access-rules)', the same for a cloud computer as for any other.

## Where it shows

| Place | How |
|---|---|
| The Allow card on the computer asked (every app, the terminal) | its first line (`remote_work::requests::detail`); the last line of every other computer's card also says to allow only what you'd let whoever runs that computer do |
| The bot's Other computers, on a bot that lives on a cloud computer (desktop, iPhone, Android, terminal) | a toggle turned on, or the sandbox turned off, asks first; the prompt for a folder, which also turns a computer on, carries the same words |
| `codync-host network grants set`, for one bot or `*` | asks `[y/N]`; `--yes` answers it, and without a terminal nothing is given unless it is there |

`setRemoteGrants` itself answers `{confirm: <the warning>}` and sets nothing until the call comes with
`confirmCloud: true`, so a new client can't skip it by mistake. Lowering a grant, or setting the same again, needs no
word.

## How a computer is known for one

From the user's own side first; what a cloud computer says of itself only adds to that:

1. *Add to the network* makes an invite for a cloud computer (`networkInviteCloud {providerName?}`,
   `Node::invite_cloud`; the app sends the provider's name from the account's list). Whoever joins with it is known for
   one by the computer that made the invite.
2. That computer tells the other members in its hellos (`Offer::clouds`), and each keeps what it heard.
3. A cloud computer also says it of itself, for one that joined before this or with a pasted invite. That can only add
   the warning: its word about other members, or about who its provider is, isn't taken.

What is known is kept with the saved network (`Saved::clouds`), so it holds while either computer is offline or signed
out of the account. On the bot's page the app goes by the account's list, or else by what the host says
(`botComputers`' `cloud`).

## Limits

- A computer that joined before this, or with a pasted invite, and doesn't say what it is can't be told from a computer
  of the user's own. The last line of its card covers it.
- Without the provider's name (such a computer, or an app that isn't signed in) the warning says "its provider".
- On the iPhone the question has no Cancel button: a tap outside it cancels.
- A server the user rents and set up over SSH isn't a Codync Cloud computer: only the card's last line speaks of it.

## Analytics

`remote_grant_changed` says whether what is given now goes to a cloud computer (`cloud`, false on a revoke);
`network_failed` has the stage `keep_clouds`. A warning cancelled in an app isn't counted.
E2e: `host/tests/cloud_computer_e2e.rs`, `apps/desktop/e2e/cloud-access.spec.ts`.
