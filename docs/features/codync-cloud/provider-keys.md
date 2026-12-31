---
description: Read before you change how Codync Cloud takes, checks, stores or uses a user's provider API key, or when a key is refused or shown in red.
---
# Codync Cloud: provider keys

Part of [Codync Cloud](../codync-cloud.md). The user pastes one API key per provider once. `cloud/src/cloud-credentials.ts` keeps and uses it, `cloud/src/routes/cloud-credentials.ts` takes it, `cloud/src/secrets.ts` seals it.

## Contents

- [Where each secret lives](#where-each-secret-lives)
- [The key the user makes](#the-key-the-user-makes)
- [Saving it](#saving-it)
- [Storage](#storage)
- [Using it](#using-it)
- [When the provider refuses it](#when-the-provider-refuses-it)
- [What Codync can do with it](#what-codync-can-do-with-it)

## Where each secret lives

Rule: a secret lives in exactly one place, the one that has to use it while nobody is looking.

| Secret | Lives in | Why there | Never seen by |
|---|---|---|---|
| The provider's API key (Boat, InstaBox, E2B, boxd) | the Cloudflare Worker, sealed in D1 (`cloud_credentials`) | wakes for routines, webhooks and mailbox messages happen with every device closed and the machine stopped | the machine, the relay, the apps once it's saved, logs |
| Agent sign-ins and API keys (Claude Code, Codex…) | the cloud computer: the agent's own folders, or its [keeper](agents-and-secrets.md) | the agent uses them; they go there over the end-to-end channel | Codync's servers |
| Voice keys (OpenAI, Gemini) | the keeper on the cloud computer | the host reaches the provider through it | Codync's servers |
| Device keys | each device's Keychain / Keystore | they sign the device's requests | everyone else |

## The key the user makes

The steps and commands are the cloud's own words (`setup` of each entry in `PROVIDERS`), so the apps show what the Cloudflare Worker says.

- **Boat**: an environment `codync` marked safe for third parties, and a key limited to it that never expires, with only `sandbox.create`, `sandbox.read`, `sandbox.stop`, `sandbox.resume`, `sandbox.delete`, `snapshot.read` and `snapshot.write`. `--env` takes the environment's id: Boat answers `api_key_sandbox_forbidden` to its name. The key can't run commands, read or write files, use SSH or stream the desktop, reach sandboxes outside `codync`, read billing, or make keys and webhooks. Codync makes every Boat computer, a restore from a backup included, in that environment (`GROUP`), with `noEnv` and monitoring off.
- **InstaBox**: a key with `machines:read`, `machines:write` and `machines:delete` and no expiry. InstaBox can't limit a key to some machines: it reaches every machine of its workspace, and `machines:write` includes `exec`, which is how Codync installs the host. A user who wants it narrower makes it in a workspace of its own.
- **E2B**: a key belongs to one project and reaches every sandbox in it.
- **boxd**: a key reaches every machine of its organization, and can't make keys, pay or change the account.

A key without an expiry is a trade-off: an expiring one would leave the computer unable to wake with no warning, and revoking it at the provider takes effect at once.

## Saving it

`PUT /v1/cloud-credentials/:provider {key}`:

1. Only on a cloud that can seal keys, and at most 5 saves a minute per account (`CLOUD_KEY_LIMITER`), so the route can't be used to test other people's keys.
2. The key has its provider's shape (the driver's `keyPattern`).
3. A cheap read with it must succeed (`checkKey`).
4. It must not run the whole account (`checkAdmin`, `isAdmin`). Boat: `GET /webhooks` must be refused as out of the key's scope. InstaBox: reading the workspace's invites must be refused `missing_scope`. E2B's and boxd's keys can't, so there is nothing to ask. An answer that says nothing (429, 5xx) means the key isn't kept: `503 providerUnavailable`, try again.
5. With cloud computers on that provider already, reading each must succeed, so that a key from another account or environment can't lock them out. A machine it finds gone is accepted only when the saved key can't reach it either: nothing is lost, and the new key lets the user delete the computer here.

Then it is sealed and replaces the earlier one. Each refusal says what to fix, in a sentence the apps translate (`PROBLEMS`).

`DELETE /v1/cloud-credentials/:provider` is refused while a cloud computer runs on that provider: without the key Codync couldn't put it to sleep or delete it, and it would keep billing its owner. Deleting a cloud computer keeps the key.

## Storage

- `cloud_credentials`, one row per user and provider: the sealed key, the `key_id` that sealed it, its `hint` and its last `problem`.
- AES-256-GCM with a random 96-bit IV per seal, and the user id and provider as associated data, so a row copied to another account doesn't open. A D1 export or an SQL read gives ciphertext.
- The sealing keys are the Cloudflare Worker secret `CLOUD_SECRET_KEYS`, `id:base64` entries: the first seals, all open. Rotating one means putting a new one first. A row is sealed again only when its user saves their key again, so an old entry stays while any row's `key_id` names it. A Cloudflare secret can't be read back, and losing it leaves every key unopenable: keep each environment's value where [secrets](../../reference/secrets.md) says.
- The hint (`boat_…9abc`) is the only part ever returned or logged. `GET /v1/cloud-computers` lists each provider with its `credential`: `{hint, problem, blocking, updatedAt}` or `null`.

## Using it

- Every call goes out with the owner's key (`providerSend`), opened for that call only. A request to a machine's own endpoint (E2B's envd) goes without it.
- Each driver turns its provider's refusals into Codync's `Failure`s (`cloud/machines/src/types.ts`). `OWNER_FAILURES` are the ones only the account's owner can fix: the key was refused, expired, lacks an action or can't reach the machine, the environment is missing, the plan, the number of machines, the free hours. The rest (`busy`, `unavailable`, `notFound`…) aren't.

## When the provider refuses it

- An owner's failure is kept on the key the call used (`problem`), the apps show the computer and the key in red with what to fix, and wakes stop retrying.
- The next call that shows it fixed clears it: any call that works, except that a missing action, the plan or the account's limits are cleared only by a write that works, since a read says nothing about them.
- *Create* stays offered, and tries again, unless the key itself was refused (`blocking`: refused, expired, an admin's, or not a key): only another key fixes that, so its row leads to *Connect*.

A refused key also means that an idle computer can't be stopped and keeps billing its owner.

## What Codync can do with it

The Cloudflare Worker, and so whoever controls Codync's Cloudflare account, can open the key and create, stop, resume and delete sandboxes in the user's `codync` environment on Boat, including a new one from the backup with its own setup script: that is how it provisions. It can't reach their other Boat sandboxes or their account. On InstaBox, E2B and boxd it can do the same to every machine the key reaches, and run commands there. It also keeps each cloud computer's vault key, sealed: together with that access to the machine it could open the secrets that computer's keeper holds. The user manual and the privacy page say so.

The user answers to the provider for what they run there, and revoking the key at the provider ends Codync's access at once.
