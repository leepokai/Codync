# Release history

The desktop app's **Settings → Updates** page lists every published release of the app, newest first, with the
version's release notes beside the update controls. Patch releases are entries of their own. Selecting a version
opens its notes, so a person can read what a release changed before installing it and look it up again later, whether
or not an update is pending and whether or not the release had a [What's new](whats-new.md) announcement.

## Where the notes come from

The [public GitHub releases](https://github.com/leepokai/Codync/releases) are the one source, so notes are not
maintained twice. **Auto Tag** creates each release with notes from the release PR's Summary (`tools/release-notes.sh`
in `.github/workflows/auto-tag.yml`), falling back to the `feat`/`fix` commits since the last tag and GitHub's
generated notes, so every release (patch releases included) has a body.

`apps/desktop/src/renderer/lib/release-history.ts` asks
`https://api.github.com/repos/leepokai/Codync/releases?per_page=100` for the list, and
`…/releases/latest` for the one GitHub marks latest, and keeps the finished releases whose tag is
`v<major>.<minor>.<patch>`, sorted by version, newest first; drafts and other tags are left out. A release's `body` is
its notes, shortened to 100,000 characters. The requests need no credentials, so they can be made from the renderer
under the app's CSP; a successful answer is kept in `localStorage` for six hours (`releaseHistoryCache`), which also
keeps the unauthenticated API's 60-requests-an-hour allowance (per address) well within its limit.
`ReleaseHistoryStore` (`apps/desktop/src/renderer/store/release-history.ts`) shows the kept list at once, then loads
when the page opens unless what it shows is still fresh, so a window left open all day picks up a new release.

The installed version is the app's (`window.codync.appVersion`). The available one is the updater's
(`UpdateState.availableVersion`) when it has one, else GitHub's latest release when it is above the installed
version. The release gate moves that latest mark only to a release both phone apps support, so a release published
while a store review still holds it is listed and readable but never called **Available**.

## What it shows

| State | In the panel |
|---|---|
| Loading (no list yet) | The app's spinner and **Loading release history…** |
| Ready | One row per release, newest first: version, **Installed** or **Available** where it applies, and the release date; selecting a row opens its notes, and the newest is open when the page opens |
| Empty | **No releases have been published yet.** |
| Failed, with no list | **Couldn't load release history.** and **Retry**; the update controls above it keep working |
| Failed, with a cached list | The list, then the same message and **Retry** under it, so old notes never read as the current answer |

The footer's **All releases on GitHub** opens the releases page. Opening a release's notes reports
`release_notes_opened`, and each request's end reports `release_history_loaded` with its outcome and, when it
failed, why ([analytics events](../reference/analytics-events.md)).

## Untrusted notes

Release bodies come from the internet. They are drawn by the chat's Markdown renderer
(`apps/desktop/src/renderer/views/chat/Markdown.tsx`): Markdown blocks and inline styling, code blocks, tables and
web/mail links, with no HTML ever interpreted (React escapes it as text) and no `dangerouslySetInnerHTML`. A link
opens in the system browser through `openLink` only when it is `http`, `https` or `mailto`; any other address stays
plain text. Images are not loaded or drawn: an image's Markdown reads as its text and link. The notes themselves are
cached as text and re-checked when read back, like any other stored value.

## Testing

- `apps/desktop/src/renderer/lib/release-history.test.ts` covers the parser (drafts, non-release tags, ordering,
  dates, notes) and the cache's validation.
- `apps/desktop/e2e/release-history.spec.ts` drives the real page in a worktree sandbox with the GitHub requests
  answered by fixtures: an available release, no pending update, a release a store review still holds, a feed
  failure and its Retry, a stale list that loads again when the page is reopened, and notes containing raw HTML and a
  non-web link.
