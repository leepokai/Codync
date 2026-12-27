---
description: Read before you change how a bot asks another computer for a grant, the Allow card there, or what Allow gives.
---

# Asking another computer for a grant

A device that doesn't reach the [remote computer](../remote-computers.md) (the bot's Computer tab on the home computer,
`setBotComputer`) asks it with a `request` call (`host/src/remote_work/requests.rs`).

## What applies at once

Asking for no more than the bot has applies at once: a toggle lowered, a folder dropped, the sandbox turned back on.
The sandbox back on applies at once even when the same request also asks for more, which then waits. Anything more,
the sandbox turned off included, waits on an Allow card.

## The Allow card

The card is in the chat of that computer's lead bot, a stored action of kind `remoteGrant`, so every client shows it
and it survives a restart: "lead on laptop asks to use this computer: Files, Shell", with what each grant gives.

- A computer with no lead (its user [deleted it or took the role away](../lead-bot.md#what-makes-it-the-lead)) refuses the
  request and says to allow it there with `codync-host network grants set`.
- For a [cloud computer](cloud-computers.md)'s bot it opens with a warning about the provider. Every card ends by saying
  to allow only what you'd let that bot, and whoever runs its computer, do here.
- Each folder is shown as where it really is, so a link shows the place it leads to.
- With the sandbox off it says "No sandbox" and what that lets its commands reach.
- The bot's name is what its computer says it is, so allow only what you'd let every bot of that computer do.
- It waits up to a day; a new request from the same bot replaces the old one. At most 20 wait at once (a request is
  saved before it answers, so two quick ones never both wait).

## What Allow gives

Nothing is granted until someone allows it there: a computer never grants itself. Allow gives the folders the card
showed. It gives nothing, and the chat says why, when a folder leads elsewhere by then, or when the request is from
before an update that changed what a card says.

## Who may ask

A request is for one bot, by its address name (letters, digits, `-` and `_`; anything else is refused as `bad_name`).
A grant to all of a computer's bots (`*`) is only set there.
