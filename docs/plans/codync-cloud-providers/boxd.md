---
description: Read before you change the boxd driver or its setup, or when a cloud computer on boxd doesn't start, sleep, wake or stay closed to the public.
---

# boxd as the fourth BYOC provider (built 2026-12-25)

Part of [Codync Cloud providers](../codync-cloud-providers.md). `cloud/machines/src/boxd.ts` and `grpc-web.ts`, fetch
only, checked against the live API with a new account that has no payment method. The idea came from the provider
(#1019); this is our own version.

## The API

- gRPC (`boxd.api.v1.BoxdApi`), also answered as gRPC-Web over plain HTTPS at `https://boxd.sh:9443` (Frankfurt; New York
  has its own endpoint, and each lists only its own machines). Codync uses Frankfurt. The key, `bxd_` and 43 letters and
  digits, goes in `Authorization: Bearer` as it is.
- **Every answer is HTTP 200**: how the call went is in the trailer after the messages (`grpc-status`), so nothing may
  decide from the HTTP status. `sendWith` reads `application/grpc…` into a `GrpcAnswer`; its `status` is null when the
  answer was cut off before saying, which the driver reads as "unknown, try again", never as done. A request that only
  reads is a POST too, so it says so (`HttpRequest.reads`): a read that works doesn't clear a problem about writes.
- boxd's docs suggest its SDK where a gRPC-Web library exists. The drivers send nothing themselves and have no
  dependencies, and eight calls need a few numbers and strings, so `grpc-web.ts` reads and writes just those.
- Codes: 16 is a refused key, 5 a machine that isn't there, 8 a limit, 9 a precondition; the text tells a missing
  payment method, spent credits and a taken name apart (`BY_TEXT`).

## The machine

- Ubuntu 24.04 with systemd, user `boxd` with passwordless sudo, a 100 GB disk, billed for what is written. Sizes are
  fixed pairs: 1 vCPU/4 GiB, 2/8, 4/16, 8/32.
- `CreateVm` answers in about half a second with the machine running. Names are taken once across boxd; there is no
  idempotency key, so a create sent twice is refused rather than made twice.
- Made `isolated`: it reaches none of the organization's other machines, and boxd's CLI and sign-in aren't on it.
- `HibernateVm` keeps memory and processes; the answer comes before it is done (the state says `running` for a moment).
  `WakeVm` takes about a second. After four hours without traffic boxd hibernates a machine itself. Its other sleep
  (standby, `suspended` in the API) is off on the machines Codync makes: one left alone for 150 s never paused.

## What needed care

- **Public address.** Every machine answers at `<name>.boxd.sh`, open to anyone, passes requests to whatever listens on a
  common web port, and wakes for them; certificates put the names in public logs. The create can't set the sign-in of
  that address (a proxy without a name is refused), so `Driver.protect` turns it on (`SetProxyAuth`) before the setup is
  sent, and the setup waits until that worked. A request without a sign-in then neither reaches nor wakes the machine
  (checked). A machine the user adds keeps its own setting.
- **`Exec` has its own mount namespace.** What is mounted after a command starts, such as `/run/user/<uid>` of the user
  the setup makes, never shows up in it, and `systemctl --user` fails with "Permission denied". The setup runs in
  process 1's mount namespace (`nsenter`).
- **boxd's own desktop.** The image has a desktop (`boxd-desktop`, xpra on loopback port 14500) of the user with sudo,
  which asks for no password. It starts when the owner opens it in boxd's console. `codync-desktop-guard` keeps the
  agents' user off that port, and the desktop starts only while that is up
  ([the provider's own desktop](../../features/remote-screen/cloud-computers.md#the-providers-own-desktop)).
- **A sleep faster than the answer.** The machine can freeze before the cloud's answer to `POST /v1/host/sleep` reaches the
  host. The host then finds a broken request on waking: unless the cloud refused, it asks whether it was woken and
  reconnects (`may_have_slept` in `managed.rs`, `cloud_sleep_asked` with `outcome` `unanswered`). A wake at the same cloud address no longer keeps the old relay
  connection for ten seconds either, which every provider that pauses gains from. Measured with a real machine: a message
  arrives 6 to 8 seconds after it is sent, a new computer is ready in 70 to 105.

## Account and price (2026-12-25)

- A new account gets $5 (or €5) of usage without a payment method and up to two machines; $25 more once one is added.
  A further organization needs a payment method, so the key steps use the one the account came with, and say the key
  reaches every machine in it.
- A new account's console shows nothing but its setup until boxd's CLI has signed in once, which is why the first step
  says to finish it.
- 2 vCPU/8 GiB costs about $0.04 an hour while awake (active vCPU $0.047, memory in use $0.014 per GiB) and only its
  written disk while hibernated ($0.000096 per GiB and hour).
- A key can't make keys, pay or change the account ("fenced to one org"), so there is no admin check.
- boxd's terms (18 September 2026, Azin Tech Operating Company B.V., Amsterdam) let individuals and businesses run their
  own workloads; Codync drives the user's own account for them, as with [E2B](../codync-cloud-providers.md#e2b-as-the-third-byoc-provider-built-2026-12-07).
