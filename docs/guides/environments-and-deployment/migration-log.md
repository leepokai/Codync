---
description: Read before you apply or roll back a D1 migration, or when you ask when one ran and which restore point was taken before it.
---

# Migration log

| Migration | dev (`codync-dev`) | main (`codync`) | Restore point taken just before |
| --- | --- | --- | --- |
| `0001_init.sql` | applied | applied | — |
| `0002_windows_computers.sql` | 2026-10-07 | 2026-10-07 | dev `00000b79-00000000-000050fc-e6cb8fa431592b1c3d7824f3cf64afb9`, main `0000041d-0000085c-000050fc-fda9fcdf91e3498c08fa7c332a989e24` |
| `0003_desktop_devices.sql` | 2026-10-07 | 2026-10-07 | dev `00000cb2-00000002-000050fd-8600044ac4775783e20c8ff9b4d5fa14`, main `00000420-000012d2-000050fd-12871b6db16548f336c1c9221d28c556` |
| `0004_android_devices.sql` | 2026-11-01 | 2026-11-01 | dev `00003428-00000000-00005115-cc5e0e1311eab7918b2c9470a0e71611`, main `00000509-00063149-00005115-8caa0ba65c5566a0616c65bafa82e27f` |
| `0005_pairing_codes.sql` | 2026-11-01 | 2026-11-02 | dev not recorded, main `00000519-0005d251-00005117-8acfe05ed62b5a5d6a6a8e47e17c98b9` (also before `0006`) |
| `0006_signed_out_devices.sql` | 2026-11-02 | 2026-11-02 | dev not recorded, main as `0005` |
| `0007_cloud_machines.sql` | 2026-11-09 | 2026-11-09 | dev not recorded, main `0000055e-0001fe5a-0000511e-b86080df83e6b9cbcbf226d32764ed40` (also before `0008` and `0009`) |
| `0008_app_versions.sql` | 2026-11-09 | 2026-11-09 | as `0007` |
| `0009_cloud_credentials.sql` | 2026-11-09 | 2026-11-09 | as `0007` |
| `0010_cloud_analytics.sql` | 2026-11-10 | 2026-11-11 | dev not recorded, main `0000056e-0000efb2-00005120-aea6bef89bac4652c5b06937eba57a47` |

`0010` adds `cloud_machines.analytics`, whether a cloud computer's owner shares usage analytics (additive). On main, right after the 2.44.1 merge, the counts were unchanged (6 cloud machines, 3938 devices, 4728 computers) with a clean `foreign_key_check`; after `deploy:main`, `POST /v1/host/analytics` and `/v1/host/sleep` answered 401 without a host signature.

`0007`–`0009` add Codync Cloud: the `cloud_machines`, `cloud_credentials` and `host_releases` tables, and `devices.app_version`, `min_host` and `app_seen_at`; all additive (`0009` rebuilds only the new `cloud_machines`). On main, right after the 2.43.1 merge, the counts were unchanged (3803 devices, 4570 computers, 828 grants, 1130 access requests) with a clean `foreign_key_check`. The main Cloudflare Worker got its own `CLOUD_SECRET_KEYS` (copy in `.env.production`) before `deploy:main`; every new route then answered 401 without credentials.

`0005` adds the `pairing_codes` table (short codes like `QRTX-4821`) and `0006` adds `devices.signed_out_at`; both are additive. On main, right after the 2.36.0 merge, the counts were unchanged (2381 devices, 3233 computers, 534 grants, 739 access requests) with a clean `foreign_key_check`. The main Cloudflare Worker got its `DEVICE_CERT_KEY` secret (from `.env.production`, the public half matching `host/src/environment.rs`) before `deploy:main`; every new route then answered 401 without credentials.

`0002` lets `computers.platform` be `windows` (Windows hosts register with `std::env::consts::OS`). SQLite can't change a CHECK, so it rebuilds `computers` together with `access_requests` and `grants`, the tables that reference it: dropping a referenced table while foreign keys are enforced would count every referencing row as a violation. Live schemas matched `0001` beforehand; row counts were unchanged afterwards (dev 24 computers, 8 grants, 14 access requests; main 101, 38, 48) with no orphaned rows. A signed `POST /v1/host/register` with `platform: "windows"` returned 200 on both (the probe rows were deleted). Main's Cloudflare Worker answered with the previous version for about 20 seconds after `deploy`.

`0004` lets `devices.platform` be `android`, rebuilding `devices` with `grants` and `access_requests` the same way. Until it ran, every signed-in Android phone's `POST /v1/devices` failed with a CHECK constraint (`internal`), so it saw no account computers. On dev the live schema matched `0003` beforehand. Afterwards the row counts were unchanged (70 devices, 12 grants, 22 access requests, 232 computers), with no orphaned rows and a clean `foreign_key_check`. An Android emulator then registered, was approved and revoked through the account. On main (right after the 2.34.0 merge) the live schema also matched `0003`, and the counts were unchanged (1968 devices, 435 grants, 627 access requests, 2687 computers) with a clean `foreign_key_check`.

The Cloudflare Worker accepting `windows` was deployed to both environments from the `windows` branch on 2026-10-07, ahead of its merge; its cloud code differed from `main` only in that platform list.

`0003` lets `devices.platform` be `linux` or `windows`. Accounts were built when only the iPhone and the SwiftUI Mac app signed in; the Electron app brought sign-in to Linux (and later Windows), whose device registration the cloud rejected (`400 Invalid platform`), so main held no Linux devices at all. It rebuilds `devices` with `access_requests` and `grants` the same way as `0002`. Row counts were unchanged (dev 14 devices, 8 grants, 14 access requests; main 128, 41, 53) with no orphaned rows; a `windows` device row inserted on dev was accepted and removed. The Cloudflare Worker accepting both platforms was deployed to dev and main the same day from the `device-platforms` branch, which differed from `main` only there. Windows apps up to 2.9.0 register as `linux`; later ones send `windows`.

A `0004_computer_order.sql` (an account-wide computer order) reached only dev before ordering became device-local. On 2026-10-11 its column was dropped from `codync-dev` and its row deleted from `d1_migrations` (restore point `00001447-00000002-00005101-ce9dbb4b6e3847fef79f63887a5d89af`), and the file was removed, so both environments match `0001`–`0003`.

Rolling back a migration restores the whole database to that point, losing every write since: `wrangler d1 time-travel restore <db> --bookmark=<restore point>`.

A healthy HTTP endpoint proves Cloudflare Worker reachability only. It does not prove host registration, encrypted channel traffic, account approval, notification delivery or background reconnection.
