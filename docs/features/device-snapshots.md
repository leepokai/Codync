# Device snapshots

An iPhone can push a small snapshot of Apple data to the computer running Codync's host, so a bot
can read it without the host ever calling the phone. The host owns the storage and the access
rules; the phone owns the data and decides what to put in a snapshot.

The host stores one snapshot per `(device key, domain)`. A new push from that device replaces its
own row; a bot reading a domain gets the newest one across the authorized devices. Nothing about
the snapshot goes into the conversation unless the bot says it, and the host doesn't write Apple
data back.

## What a device may push

A paired device with the Control scope may call `pushDeviceSnapshot`,
`listDeviceSnapshots` and `clearDeviceSnapshot`. These methods are deliberately not in
`LOCAL_ONLY`, so a phone can use them over its encrypted channel. A device can name only its own
device key: it cannot list, replace or clear another device's snapshot. The computer itself may
also manage any authorized device's snapshots.

Domains are fixed: `calendar`, `reminders`, `health` and `contacts`. Any other name is refused.
A payload must be JSON and at most 1 MiB; a larger one is refused before it is stored. The host
keeps the payload verbatim and records the device's timestamp as `updated_at`.

`listDeviceSnapshots` returns each snapshot's domain, source device key, byte count and update
time, plus the host's 1 MiB limit. It never returns payload text. `clearDeviceSnapshot` takes an
optional `domain`; with none it clears all of that device's snapshots.

## What a bot may read

Every bot session gets a `codync-snapshots` built-in MCP server with four read-only tools:

- `get_health_snapshot`
- `get_calendar_snapshot`
- `get_reminders_snapshot`
- `get_contacts_snapshot`

They take no arguments and return the stored JSON with its domain and timestamp, or an error when
nothing has been pushed. A stored payload is shortened before it reaches a session, so one large
snapshot cannot flood a turn. There is no write, delete or refresh tool: to change a snapshot, the
user changes it on the device. The read-only tools are also allowed under a network rule's
[ceiling](codync-network.md#ceilings-auto-and-ask), because reading stored data cannot act on
another computer's behalf.

## Privacy

A snapshot may contain sensitive information, especially health data. It stays in the host's
local SQLite database, protected by the same `secure_delete` pragma and device authorization as
the rest of the store. The host's logs and analytics record only the domain, byte count and
success or failure: never the payload, a device identifier, a timestamp or any health detail.
Clear a snapshot from the device that pushed it, or from the computer itself, when it is no
longer needed.

This is the host half of Apple suite support. The iPhone pushers for EventKit/Contacts and
HealthKit are separate changes; they must ask for the relevant Apple permissions on the phone and
push only the minimum data the user agreed to share.
