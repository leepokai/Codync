---
description: "Read before you add, rotate or delete a key, or when one leaks or is lost: where it lives and what it does."
---

# Secrets

Every key the project uses: where it lives, what it does, and what to do when it leaks or is lost. The repository is
public, so this page holds names and purposes only. Values, where backups are kept, expiry dates and who may use a
cloud computer never go here: they stay in the git-ignored `.env.<env>` files (as values or comments) or the owner's
password manager. Publishable keys (Clerk `pk_…`) and the public halves of signing keys are configuration, not
secrets.

## Contents

- [Rules](#rules)
- [Cloud: Cloudflare Worker (`cloud/`)](#cloud-cloudflare-worker-cloud)
- [Push relay (`relay/`)](#push-relay-relay)
- [Discord Cloudflare Worker (`discord/`)](#discord-cloudflare-worker-discord)
- [GitHub Actions (`leepokai/Codync`)](#github-actions-leepokaicodync)
- [GitHub environments `dev` and `main`](#github-environments-dev-and-main)
- [GitHub environment `agent-upstream`](#github-environment-agent-upstream)
- [Sign-in providers (in Clerk)](#sign-in-providers-in-clerk)
- [Local files](#local-files)

## Rules

- **One key per job.** Before adding a key, look for one here that already does the job. Where one secret has two
  ends (a sender and a verifier), it is one key stored twice, and the table says so.
- **A key leaves with the code that used it.** The change that stops using a key also deletes it everywhere it is
  stored (Cloudflare Worker or GitHub secret, provider console, local copy) and removes its row here. Keys made for tests
  (Boat, InstaBox, E2B, boxd) are scoped to what the test needs, short-lived, and deleted once expired or replaced.
- **Keys that can't be reissued keep one copy outside their service** (marked *no reissue*): a Cloudflare Worker or GitHub
  secret can't be read back, so the copy lives in `.env.development` / `.env.production`. Keys that can be reissued
  keep no copy: losing one means making a new one.
- **Each environment has its own keys.** Development and production never share one; `relay/` and `discord/` have
  a single deployment and so a single set.
- **Never** in a commit, a log, a command-line argument, an app bundle or a screenshot. Pipe a value into
  `wrangler secret put` or `gh secret set` instead of typing it on the command line. The pre-commit hook stops a
  commit that stages a secret file (`.env`, keys, keystores, token files) or a secret-shaped line (gitleaks), and CI's
  *Security scan* checks every pull request's commits the same way ([security tools](../guides/security-check.md#tools)).
- This page changes in the same change that adds, renames or removes a key.

## Cloud: Cloudflare Worker (`cloud/`)

`codync-cloud` (main, `api.codync.dev`) and `codync-cloud-dev` (dev, `dev-api.codync.dev`), set with
`npx wrangler secret put <name> [--env dev]`. Local runs (`[env.local]`) get throwaway values from the test runner.
Bindings and plain vars: [cloud/README.md](../../cloud/README.md#deploy).

| Secret | Environments | What it does | Lost or leaked |
|---|---|---|---|
| `CLERK_SECRET_KEY` | dev, main | Verifies session tokens (Clerk's JWKS); on dev also lists and deletes [idle dev accounts](../guides/dev-app.md#idle-dev-accounts) (only an `sk_test_` key is accepted for that) | Roll it in Clerk, put the new one |
| `CLERK_WEBHOOK_SECRET` | dev, main | Verifies Clerk's `user.deleted` webhook | Roll it on the Clerk webhook endpoint |
| `DEVICE_CERT_KEY` | dev, main | Signs device certificates; hosts compile in its public half (`host/src/environment.rs`) | *No reissue*: a new key needs a host release with the new public half. Copy: `CODYNC_DEVICE_CERT_KEY` |
| `CLOUD_SECRET_KEYS` | dev, main (since 2026-11-09) | Seals the provider keys (Boat, InstaBox, E2B, boxd) users give Codync Cloud and each cloud computer's keeper vault key (`src/secrets.ts`, `src/cloud-machines.ts`); the first entry seals, any entry opens | *No reissue*: without it every saved provider key is unreadable (users paste theirs again) and every existing cloud computer's vault is locked (delete and recreate those machines, then enter their secrets again). Rotate by putting a new entry first; keep an old one until every machine created under it is deleted and every provider key sealed with it has been saved again. Copy: `CODYNC_CLOUD_SECRET_KEYS` |
| `RELEASE_GATE_TOKEN` | main | GitHub token (*Actions: write*) that dispatches the release gate | Make a new fine-grained token |
| `TURN_KEY_ID`, `TURN_KEY_API_TOKEN` | dev, main | Issue Cloudflare Realtime TURN credentials for remote screen | Make a new TURN key in Cloudflare |

## Push relay (`relay/`)

One deployment, `codync-relay`, for both environments ([relay/README.md](../../relay/README.md)).

| Secret | What it does | Lost or leaked |
|---|---|---|
| `APNS_TEAM_ID`, `APNS_KEY_ID`, `APNS_SIGNING_KEY` | The APNs Auth Key that sends iPhone pushes | Revoke it in Apple Developer, make a new one |
| `FCM_SERVICE_ACCOUNT` | The `codync-fcm` service account that sends Android pushes | Delete its key in Google Cloud, make a new one |
| `TICKET_KEY` | Seals the push tickets phones give hosts | Put a new random one; phones register again on launch |

## Discord Cloudflare Worker (`discord/`)

One deployment, `codync-discord` ([discord/README.md](../../discord/README.md)).

| Secret | What it does | Lost or leaked |
|---|---|---|
| `DISCORD_CLIENT_SECRET`, `DISCORD_BOT_TOKEN` | The Discord app's sign-in and the bot that gives roles | Reset them in the Discord developer portal |
| `GITHUB_CLIENT_SECRET` | The GitHub OAuth app members link their account with | Make a new client secret |
| `GITHUB_TOKEN` | Classic token without scopes, for public reads | Make a new one |
| `GITHUB_WEBHOOK_SECRET` | Verifies the repository's webhook | Change it on both ends |
| `SESSION_SECRET` | Signs the Cloudflare Worker's sign-in sessions | Put a new random one; members sign in again |
| `MENTIONS_SECRET` | Verifies release notes posted to `/mentions`; the same key as GitHub's `DISCORD_MENTIONS_SECRET` (one key, two ends) | Change it on both ends |

## GitHub Actions (`leepokai/Codync`)

Set with `gh secret set <name>`. The workflow that reads each one is in `.github/workflows/`.

| Secret | Workflows | What it does | Lost or leaked |
|---|---|---|---|
| `APPLE_CERTIFICATE_P12`, `APPLE_CERTIFICATE_PASSWORD` | `release-desktop`, `release-dev-macos` | The Developer ID certificate that signs the Mac app | Revoke it, make a new one in Apple Developer |
| `ASC_KEY_ID`, `ASC_ISSUER_ID`, `ASC_PRIVATE_KEY` | `release-desktop`, `release-dev-macos`, `ios-submit`, `ios-dsyms` | App Store Connect API key: notarizing, submitting to App Review, fetching dSYMs | Revoke it, make a new one in App Store Connect |
| `HOST_UPDATE_SIGNING_KEY` | `host` | Signs host update manifests, for tags and the dev release channel alike (a manifest names its channel's URL); the public half is `packaging/updates/host-public-key.txt` | *No reissue*: a new key breaks updates for every installed host. Copy: `CODYNC_HOST_UPDATE_SIGNING_KEY` |
| `SIGNPATH_API_TOKEN` | `release-desktop` | API token of the SignPath CI user *CI builds* (submitter on the `Codync` project's `test-signing` and `release-signing` policies): sends the Windows installers to SignPath for signing ([Windows signing](../guides/development/releases.md#windows-signing)) | SignPath → Users and Groups → CI builds → Regenerate token, then pipe it into `gh secret set SIGNPATH_API_TOKEN` |
| `DEV_MAC_UPDATE_SIGNING_KEY` | `release-dev-macos` | Ed25519 PKCS#8 PEM for the Mac Dev feed only | Ship trust in the new public key to existing clients and the Worker before switching signers. The pinned key is in `apps/desktop/src/shared/mac-release.ts`. |
| `DEV_RELEASES_R2_KEY_ID`, `DEV_RELEASES_R2_SECRET` | `host`, `release-dev-macos` | R2 API token (*Object Read & Write* on the bucket `codync-releases-dev` only) that uploads the [dev release channel](../guides/development/releases.md#dev-release-channel) | Delete the token under R2 → Manage API tokens, make a new one, set both again |
| `TAP_TOKEN` | `auto-tag`, `release-gate` | Pushes the version tags and the Homebrew tap | Make a new token |
| `ANDROID_UPLOAD_KEYSTORE`, `ANDROID_UPLOAD_KEYSTORE_PASSWORD` | `android-submit` | The Play upload key that signs Android builds | Ask Play Console for an upload key reset (takes days); keep the file outside the repository |
| `ANDROID_GOOGLE_SERVICES_JSON` | `android-submit` | Firebase configuration for the Android builds | Download it again from Firebase |
| `PLAY_SERVICE_ACCOUNT` | `android-submit` | Uploads builds to Google Play | Delete its key in Google Cloud, make a new one |
| `POSTHOG_CLI_API_KEY` | `ios-dsyms` | Uploads iPhone dSYMs to PostHog | Make a new personal API key |
| `DISCORD_RELEASES_WEBHOOK` | `auto-tag` | Posts release notes to Discord | Delete the webhook, make a new one |
| `DISCORD_MENTIONS_SECRET` | `auto-tag` | Signs the release notes it sends to the Discord Cloudflare Worker's `/mentions`; the same key as its `MENTIONS_SECRET` | Change it on both ends |
| `CODYNC_MEM_DEPLOY_KEY`, `CODYNC_NETWORK_DEPLOY_KEY`, `CODYNC_AGENT_DEPLOY_KEY`, `CODYNC_SANDBOX_DEPLOY_KEY` | `memory-crate`, `network-crate`, `agent-crate`, `sandbox-crate` | Deploy keys that mirror the crates to their own repositories | Make a new deploy key on that repository |
| `CODYNC_CLERK_SECRET_KEY` | `desktop-e2e`, `android-e2e` | The Clerk **development** key (the same as in `.env.development`): signs each CI sandbox, and the Android emulator for `computer-choice-empty.yaml`, into a test account and deletes it afterwards. Fork runs don't get it | Roll it in Clerk, set it here and in `.env.development` |
| `CLAUDE_CODE_OAUTH_TOKEN_FFA`, `CLAUDE_CODE_OAUTH_TOKEN_PERSONAL`, `CLAUDE_CODE_OAUTH_TOKEN_PERSONAL_SCHOOL` | `claude-review` | One-year tokens from `claude setup-token` of three Claude accounts, for the Claude review of pull requests from this repository's branches, tried in order: `_FFA` runs only `claude-mythos-5-2` (its account is in the Cyber Verification Program), `_PERSONAL`, then `_PERSONAL_SCHOOL`, run only `fable`, each only when every one before it failed, is out of usage or isn't set; a secret that isn't set is skipped. Each draws on the subscription of whoever minted it; the plans of PERSONAL and PERSONAL_SCHOOL must include Fable, or a non-interactive run spends [usage credits](https://support.claude.com/en/articles/15424964-claude-fable-models-on-your-plan) without asking. Only the steps that run Claude (the account probe and the review) get a token. Repository secrets, so a workflow on any branch of this repository can read them (as every secret here), a branch's edited copy of `claude-review.yml` included: who may push a branch is the limit. Narrowing that takes running the review from `main`'s workflow (`pull_request_target`, whose [ref is the default branch](https://github.blog/changelog/2025-11-07-actions-pull_request_target-and-environment-branch-protections-changes/)) with the tokens in an environment restricted to `main`; not done | Make a new one with `claude setup-token` in that account and pipe it into `gh secret set CLAUDE_CODE_OAUTH_TOKEN_FFA` (or `_PERSONAL`, `_PERSONAL_SCHOOL`); revoke the old one in the account's settings. With all three expired or out of usage, the *Claude review* check passes without a review and the pull request gets a comment saying so (the [local reviewer](../guides/after-code-change/reviewers.md#the-local-reviewer) then reads the change); a review that fails for any other reason fails the check, but `tools/pr-gate.py` holds no merge on the `review` job |
| `OPENAI_API_KEY` | `issue-triage` | Labels new issues and pull requests with Codex; anyone opening one spends a little of it, so it's a key of an OpenAI project used by nothing else, with a low monthly budget (Projects → the project → Limits) | Revoke it on OpenAI's API keys page, make a new one, set it again |

## GitHub environments `dev` and `main`

Environment secrets, read only by the `deploy` job of `cloudflare-deploy.yml` ([deploying from CI](../guides/environments-and-deployment/deploying-from-ci.md#deploying-from-ci)); each environment is restricted to its branch (`dev` → `dev`, `main` → `main`) and has no approval step. Set with `gh secret set <name> --env <dev|main>`. The tokens are never in `.env.<env>`: CI is their only user, and a lost one is simply made again.

| Secret | Environments | What it does | Lost or leaked |
|---|---|---|---|
| `CLOUDFLARE_API_TOKEN` | dev, main | An account API token, one per environment (`codync-ci-deploy-dev`, `codync-ci-deploy-main`), with the same permissions: *Workers Scripts Write* (account: `wrangler deploy`, versions, rollback) and *D1 Write* (account: migrations, restore points); *Workers Routes Write* and *Zone Read* on the `codync.dev` zone (routes and custom domains). It expires after one year (2027-12-12): rotate it before, or every deploy fails. Cloudflare can't limit a token to one Worker, so the dev token can also change production's Workers ([why accepted](../guides/environments-and-deployment/deploying-from-ci.md#deploying-from-ci)) | Delete it in Cloudflare (Manage account → Account API tokens), make a new one with these permissions, set it again |
| `CLOUDFLARE_ACCOUNT_ID` | dev, main | The Cloudflare account the Workers live in (an identifier, not a credential) | Read it from the dashboard |
| `DISCORD_DEPLOY_ALERT_WEBHOOK` (optional) | dev, main | Webhook of a Discord channel that is told when a rollback failed and production may be broken; unset, the run only warns | Delete the webhook, make a new one |

The R2, rate limit and Durable Object bindings of the Workers need no extra permission: `wrangler deploy` uploads the Worker with them declared and doesn't call their own APIs. The `cloud/` Worker's own secrets (above) stay in Cloudflare and are not touched by a deploy.

## GitHub environment `agent-upstream`

Read only by the last step of the `cursor` job of `agent-upstream.yml`, Cursor's one real turn in the upstream agent
check ([real agents](../guides/test-stack/real-agents.md#cursors-real-turn-in-ci)); no other job has the environment, so none of the other
agents' CLIs runs beside the key. A fork's pull request gets no secrets and skips the job. Set with
`gh secret set CURSOR_API_KEY --env agent-upstream`. Not in `.env.<env>`: CI is its only user.

| Secret | Environments | What it does | Lost or leaked |
|---|---|---|---|
| `CURSOR_API_KEY` | agent-upstream | A Grok Build API key (`codync-ci-agent-upstream`; Cursor's CLI keys moved to Grok Build) that the Cursor CLI runs one short turn on, pinned in `tools/agent-upstream/accepted.json` to a model the account's plan includes; it expires, and a missing or refused key fails the job with its `renew` message | Delete it at grok.com/dashboard, make a new one, set it again |

## Sign-in providers (in Clerk)

Clerk holds these as an SSO connection's custom credentials ([accounts and SSH](../guides/accounts-and-ssh.md)).

| Credential | Clerk instances | Lost or leaked |
|---|---|---|
| Sign in with Apple key (P8) | dev, main | Revoke it in Apple Developer, make a new one, paste it into both instances' Apple connection |
| Client secret of the GitHub OAuth App "Codync" | main (dev can use Clerk's shared ones) | Make a new client secret on the app, paste it into Clerk's GitHub connection; the host's connector sign-in uses only the app's public client id |
| Google OAuth client | main | Make a new client secret in Google Cloud, paste it into Clerk's Google connection |

## Local files

| Where | What | Template |
|---|---|---|
| `.env.development` (main checkout's root, git-ignored; every worktree reads it) | `CODYNC_CLERK_SECRET_KEY` (signs worktree sandboxes into their test accounts, and `--prune` lists and deletes those `sandbox-*+clerk_test` accounts with it: without the key a prune fails, [Worktree sandboxes](../guides/dev-app/worktree-sandboxes.md); `npm run idle-accounts` in `cloud/` lists [idle dev accounts](../guides/dev-app.md#idle-dev-accounts) with it); the dev copies of `CODYNC_DEVICE_CERT_KEY` and `CODYNC_CLOUD_SECRET_KEYS` | `.env.development.example` |
| `.env.production` (same place) | The production copies of `CODYNC_DEVICE_CERT_KEY`, `CODYNC_CLOUD_SECRET_KEYS` and `CODYNC_HOST_UPDATE_SIGNING_KEY` | `.env.production.example` |
| `~/.codync-e2e/` | The provider keys cloud computer tests use: a Boat key limited to its `codync` environment and 7 days, an InstaBox key, an E2B key (`e2b-key`, mode 600, made in the owner's E2B dashboard for these tests; `E2B_API_KEY_FILE` for `cloud:stack`), and a boxd key (`boxd-key`, mode 600, 30 days; `BOXD_API_KEY_FILE`) ([cloud computer testing](../guides/cloud-computer-testing.md)) | none |

How the env files load: [local secrets](../guides/dev-app.md#local-secrets).
