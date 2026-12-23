---
description: Read before you change or release `cloud/`, `relay/` or `discord/`, or when an app and its computer are on different environments.
---

# Environments and deployment

Reviewed against repository configuration on 2026-09-26; migration log updated 2026-10-07. Checked-in configuration does not prove that a deployment is healthy or that an external dashboard is configured.

See [side-by-side Dev and production apps](dev-app.md) for schemes, identifiers, data isolation and the running-host/Offline troubleshooting checklist.

## Contents

- [Configuration ownership](#configuration-ownership)
- [Checked-in readiness](#checked-in-readiness)
- [Troubleshooting: a running host appears offline on another computer](#troubleshooting-a-running-host-appears-offline-on-another-computer)
- [Deployment procedure](#deployment-procedure)
- [Releasing cloud changes](#releasing-cloud-changes)
- [Releasing Cloudflare Worker changes](#releasing-cloudflare-worker-changes)
- [Deploying from CI](#deploying-from-ci)
- [The deploy script](#the-deploy-script)
- [Secrets audit](#secrets-audit)
- [Migration log](#migration-log)

## Configuration ownership

| Layer | Source | Selection |
| --- | --- | --- |
| Apple app | `apps/shared/Config/dev.plist`, `main.plist` | `project.yml` copies the selected file to bundled `AccountConfig.plist`; `iOS Dev` uses dev; `iOS` uses main |
| Account SDK | `apps/ios/App/AccountSession.swift` | Public Clerk configuration; development environment overrides are supported |
| Host | `host/src/remote/cloud_url.rs` | `CODYNC_CLOUD=off` or stored disable wins; then `CODYNC_CLOUD_URL`, then a saved relay address (`cloud_url`), then the build's cloud (`CODYNC_ENV` at compile time) |
| `cloud/` Cloudflare Worker / D1 / DO | `cloud/wrangler.toml` | Root production, `dev`, or `local` environment |
| APNs Cloudflare Worker | `relay/wrangler.toml` | Separate deployment and secrets; see [relay README](../../relay/README.md) |

The environment is chosen when building, never stored: the host compiles in its cloud from `CODYNC_ENV` (`main` → `https://api.codync.dev`, unset or anything else → `https://dev-api.codync.dev`, debug or release alike), and the host saves only two cloud settings: on/off (**Reach from anywhere**, `codync-host cloud --enable|--disable`) and an optional [private relay](../../private-relay/README.md) (kv `cloud_url` and its registration token `cloud_relay_token`, set with **Relay address** and **Relay token** on the Computers page or `codync-host cloud --url … --token`). `CODYNC_CLOUD_URL` points a host at a Codync cloud you're developing or run yourself (https, or http to this computer); `CODYNC_CLOUD_TOKEN` beside it gives that URL a private relay's token and marks it as one (the saved token is never sent to an env URL). A private relay has no accounts: the host skips the state pull there, so account devices are kept but stay out until the Codync cloud renews them, and claims, approval, access requests, public webhooks and relayed screen are refused (`cloud_url.rs` `RelayKind`). `npm run dist:<platform>:dev` / `dist:<platform>:main` build the bundled host for the app's environment, so the script name picks the environment of a whole desktop build ([desktop app](../architecture/desktop-app.md#development)); the release workflows set `CODYNC_ENV=main`.

## Checked-in readiness

- **Development:** app configuration and Cloudflare Worker configuration target `https://dev-api.codync.dev`; dev Clerk issuer and D1 binding are configured in source. Exercise the live path before claiming readiness.
- **Production:** `main.plist` targets `https://api.codync.dev` with the Clerk production instance (`clerk.codync.dev`, Google sign-in through the `codync-auth` Google Cloud project, published; GitHub sign-in not enabled yet: it needs its GitHub OAuth App before the release that ships the button, see [GitHub sign-in](accounts-and-ssh.md#github-sign-in)). The root Cloudflare Worker is deployed with D1 `codync`, `CLERK_SECRET_KEY` and `CLERK_WEBHOOK_SECRET` (Clerk webhook endpoint `https://api.codync.dev/v1/webhooks/clerk`, `user.deleted`), and `RELEASE_GATE_TOKEN` (dispatches the release gate; renewal in the [cloud README](../../cloud/README.md)).
- **Cloud assistants (MCP connector):** the Cloudflare Worker also serves `mcp.codync.dev` (main) and `dev-mcp.codync.dev` (dev), deployed 2026-10-26. Each Clerk instance lists its URL under Agents → MCP server (public checks pass) with CIMD on and DCR off, and the zone's "no Browser Integrity Check" rule covers both hosts ([cloud assistants](../features/cloud-assistants.md)).
- **Push relay:** `relay/` (one Cloudflare Worker, `codync-relay`, for both environments) is served at `push.codync.dev`, a custom domain because `*.workers.dev` is blocked in mainland China (#570); its `workers.dev` address stays on for older phones. The zone's "no Browser Integrity Check" rule must cover it, since hosts call it from `reqwest`.
- **Local:** Wrangler's `local` environment supports the isolated integration test and its test issuer. It is not a real Google sign-in test.
- **Dev release channel:** `dev-releases.codync.dev` serves the R2 bucket `codync-releases-dev` (public read, custom domain), which CI fills from `dev` ([dev release channel](development/releases.md#dev-release-channel)); the zone's "no Browser Integrity Check" rule covers it, since hosts and `curl` download from it.
- **Host names:** a dev host is the production name with a `dev-` prefix (`api` → `dev-api`, `mcp` → `dev-mcp`), never a `-dev` suffix: the suffix position is for regions (`relay-na`, so its dev host is `dev-relay-na`). Keep every host one level under `codync.dev` (a hyphen, not `dev.api.codync.dev`) so Cloudflare's universal certificate for `*.codync.dev` covers it.

## Troubleshooting: a running host appears offline on another computer

Check the environment before resetting keys, pairing again, or removing an account computer. A healthy local host and an active relay connection only prove connectivity to **that host's configured cloud**. Development and production have separate account directories, grants and presence; signing in with the same Apple account does not join those environments.

Observed on 2026-10-09: a MacBook ran a local development build connected to `dev-api.codync.dev`, while the Mac mini ran a production build connected to `api.codync.dev`. Both hosts reported `registered: true` and `connected: true`. The MacBook's same `computerId` was online in development D1 and offline in production D1. The Mac mini's account list therefore correctly showed the old production record as **Offline**. This was an environment mismatch, not evidence of a stopped host or a duplicate identity.

Before testing account discovery or access approval:

1. Run `codync-host cloud` on each computer and compare `url`, `registered`, `connected`, and `last error`. Use the installed app's bundled executable if the shell's host binary is not the one being tested.
2. Check `http://127.0.0.1:19222/health` (or the configured development port) for the running binary path, version and `computerId`.
3. Verify the desktop app and its host target the same environment, and the iPhone build targets that environment too. An identical version number or Apple login is not sufficient.
4. Use matching builds across the devices participating in the test, then refresh the account list. Local or SSH access working does not establish that their account clouds match.

### Separate Codync Dev app

Development and production now use separate app identities, data directories,
ports, service labels, URL schemes and notification destinations. They can run
side by side without sharing credentials, pairing grants or host keys. See
[Dev app isolation](dev-app.md) for build commands, resource names and signing
requirements. Use matching environments on every device in a cross-device test.

## Deployment procedure

Use [cloud/README.md](../../cloud/README.md) for exact Wrangler commands and binding names. Select the environment before changing anything:

1. Confirm the intended Cloudflare account, Cloudflare Worker, route, D1 database and Clerk issuer.
2. Create the database only if it does not exist; use its actual ID in the correct environment.
3. Apply migrations from `cloud/migrations/` to that environment.
4. Run cloud unit tests, type checking and the local integration test.
5. Merging deploys it: a push to `dev` deploys `deploy:dev`, a push to `main` `deploy:main`, both from CI ([deploying from CI](environments-and-deployment/deploying-from-ci.md#deploying-from-ci)); nobody runs them by hand.
6. Check the deployed health endpoint, then complete the device scenarios in [Cloudflare testing](cloudflare-testing.md).

Production also needs completed Apple native application registrations in Clerk and populated main app configuration. Publishable keys are public configuration; Clerk secret keys and APNs credentials do not belong in app bundles or documentation. Configure APNs using the separate relay guide.

A migration that changes what the database accepts goes out before the Cloudflare Worker code that relies on it, in each environment: dev first, then main. `wrangler d1 migrations list <db> --remote` shows what an environment still lacks. Before applying one to main, note the restore point (`wrangler d1 time-travel info codync`) and compare the live schema with `cloud/migrations/`.

## Releasing cloud changes

`RELAY_NEEDS_ACCOUNT` is on for dev and off for main. It keeps the relay and public webhooks to computers in an account ([optional sign-in](../plans/optional-sign-in.md#compatibility-and-rollout)). Turn it on for main with a `[vars]` entry in `wrangler.toml` once both stores have the apps from 2.41.0.

A change to `cloud/` (routes, bindings, migrations, secrets) goes out in this order:

1. On its branch, it runs only on that worktree's local Cloudflare Worker ([which cloud](cloudflare-testing.md#which-cloud-a-change-is-tested-on)).
2. What the change needs that a deploy can't make is created in dev before it merges: an R2 bucket, a rate limit namespace, a secret (`wrangler secret put … --env dev`, only from a value the docs say where to find; one only the owner can make is said in the PR). Migrations are not on this list: the deploy applies them.
3. Merged into `dev`, CI deploys it to `dev-api.codync.dev` ([deploying from CI](environments-and-deployment/deploying-from-ci.md#deploying-from-ci)): pending D1 migrations first (a restore point before), then `deploy:dev`, then every route of `cloud/src/index.ts` is probed. `dev-api` therefore always runs what `dev` has, so every worktree that uses the dev cloud meets the code it was branched from.
4. Before a dev → main PR that changes `cloud/` merges: test the changed flows end to end against `dev-api.codync.dev` with the dev apps, and create the same bindings and secrets for main (`wrangler.toml` names them, e.g. `codync-icons` beside `codync-icons-dev`; keep R2 buckets private). `release-pr` checks both before it merges.
5. The merge into `main` starts main's deploy; the tag, and with it every host, desktop and phone build, waits for it to succeed. Its checks are main's checks: each new route on `api.codync.dev` answers (401 without credentials, not the router's own 404, whose message is `no such route`; a handler's own 404 for the placeholder id counts as there), each old one as it did before, and `wrangler deployments status` shows the new version.

Cloud changes are additive (new routes, new columns and tables, no route removed while a released host or app still calls it), so the new cloud serves the hosts and apps already out. A change that can't be additive needs its own plan with the maintainer before it reaches a release.

Clients and host that call a new route must not reach users before `api.codync.dev` has it. In 2026-10, custom icons shipped in v2.33.2 while production cloud was days old and its R2 bucket missing, so every upload failed. In 2026-12, hosts auto-updated to 2.55.0, which needs the cloud to name the assistant app, before production ran that cloud, so every cloud assistant call was refused ([#741](https://github.com/leepokai/Codync/issues/741); the host counts those as `assistant_tool` `outcome: old_cloud`). That is why the tag job `needs` the deploy, and the dev release channel's host upload (`host.yml`) waits for the newest dev deploy (a failed one holds every host upload after it until it is fixed and rerun).

## Releasing Cloudflare Worker changes

Every push to `main` deploys, right away, everything it changed that deploys, so production always runs what `main` has (owner's rule, 2026-11-27: `relay/` was missed in 2.54.0). It is the same CI run as `cloud/`, one Worker after the other, for each target whose folder differs from the one the live Worker was deployed from:

| Target | Deploy | Check |
|---|---|---|
| `cloud/` | migrations, `npm run deploy:main` ([above](#releasing-cloud-changes)) | every route in `cloud/src/index.ts` on `api.codync.dev`: a new one answers (401, not 404), an old one as before, `/v1/health` 200 |
| `relay/` (`codync-relay`) | `npm run deploy` | `https://push.codync.dev/health` answers `{"ok":true}` |
| `discord/` (`codync-discord`) | `npm run deploy` | `https://discord.codync.dev/` answers 302 to Discord's sign-in |

A failed deploy or check fails the run and stops the Workers after it; a new version that breaks its check is rolled back to the version live before. Only `cloud/` has a dev env; `relay/` and `discord/` are one Cloudflare Worker each that dev shares, so a push to `dev` deploys neither. `private-relay/` is self-hosted by whoever runs it: nothing deploys it. A binding or secret one of them needs is created before the merge, as for `cloud/`.

## Deploying from CI

A push to `main` deploys every Worker it changed, a push to `dev` only `cloud/`; nobody deploys by hand. [The jobs, tokens and failures, and why it is built this way](environments-and-deployment/deploying-from-ci.md#deploying-from-ci).

## The deploy script

`tools/release-deploy.py` makes every deploy, checks it and rolls it back when a check fails. [Its options and exit codes](environments-and-deployment/deploying-from-ci.md#the-deploy-script).

## Secrets audit

The repository is public, so its whole history counts as published. Last scan: 2026-10-07 (`gitleaks git .` plus pattern grep over `git log -p --all`).

- **Rotated:** a push Cloudflare Worker bearer secret committed from 2026-03-19 (`96f7118`) until 2026-03-25 (`72837e2`). The value in history is dead; rotated by the owner before 2026-10-07.
- **Public by design:** the PostHog project key (`phc_…`, ingest only) and Clerk publishable keys (`pk_test_…`, `pk_live_…`).
- **Not secrets:** test vectors in `docs/reference/fixtures/remote-relay-vectors.json` and keys in test fixtures.
- No PostHog personal keys (`phx_…`), Clerk secret keys, cloud provider keys or private key files were ever committed.

## Migration log

Which migration ran where and when, with the restore point taken before it. [The log, and how to roll one back](environments-and-deployment/migration-log.md).
