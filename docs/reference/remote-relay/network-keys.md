---
description: Read when you change or call what tells a computer which others in its codync-networks are in the same account (`POST /v1/host/network-keys`, `networkKeys` in the host's state, `own` in `networkStatus`).
---
# Network keys: which computers are the user's own

A [codync-network](../../features/codync-network.md) may hold somebody else's computer. The cloud tells a host which public keys belong to its own account's computers. The host lets only those share a group, and checks it at every call ([groups across computers](../../features/groups-across-computers.md#which-computers-are-the-users-own)). The apps read `own` only in their rule for [which computers can share a new group](../../features/groups-across-computers/making-one.md#which-computers-can-share-a-group).

## In the cloud

`cloud/src/routes/network-keys.ts`; kept in D1 `computers.network_keys`.

- `POST /v1/host/network-keys` (Sig(host)) `{"keys":["<64 lowercase hex digits>"]}` → `{}`: all the public keys the calling computer has in its networks, one per network, at most 32. They replace the ones it sent before. Anything else → `400 badRequest`. A change sends `cloud.changed` to the account's other computers.
- `GET /v1/host/state` has `"networkKeys": {"mine": [...], "account": [...]}`: `mine` is what the computer last sent, `account` the keys of the account's other active computers (empty outside an account). Claiming or unclaiming a computer also sends the others `cloud.changed`.

## In the host

`host/src/remote/own_computers.rs`.

- It sends its keys when it joins or leaves a network or one comes up, and with any state pull whose `mine` differs. While one of its networks isn't up it sends nothing, so the cloud keeps what it has. In no account, joining or leaving a network sends nothing; a state pull made there still does, and the cloud lists those keys to nobody until the computer is in an account.
- A send that fails counts as `network_failed` with stage `own_keys`, stops nothing else, and is tried again with the next pull.
- `account` is stored, so it holds while the cloud is unreachable, and is dropped when the account changes. A cloud that sends no `networkKeys` changes nothing. When a key goes from the list, the groups that computer was let in with, their turns and the cards that wait for it go too.
- `networkStatus` gives each computer of a network `own`: whether its key is on that list. It is `false` for this computer itself (`me`).

## Limits

- The host doesn't hold to the cloud's 32 keys: one in more than 32 networks has every send refused, so the account's other computers don't learn its new keys. The rest of its state pull goes on.
- With *Reach from anywhere* off on a computer, none is `own` there, and it sends no keys. The account's other computers go on with those it last sent.
- A [private relay](../../../private-relay/README.md) has no accounts: on a computer that uses one, none is `own`.
- A computer whose Codync is too old to send keys is `own` for nobody.
