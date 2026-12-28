<!-- BEGIN:nextjs-agent-rules -->

## This is NOT the Next.js you know

This version has breaking changes — APIs, conventions, and file structure may all differ from your training data. Read the relevant guide in `node_modules/next/dist/docs/` (resolved from this file's directory; in monorepos the `next` package may not be visible from the repo root) before writing any code. Heed deprecation notices.

This block is written and re-added by `next dev` — verify at `node_modules/next/dist/server/lib/generate-agent-files.js`. Removing it from a diff only re-creates the uncommitted change; committing it with your work keeps the tree clean.

<!-- END:nextjs-agent-rules -->

# Website

Rules for `web/` (Next.js), on top of the root [AGENTS.md](../AGENTS.md).

- The website shows the apps: a UI change in any app also updates, in the same change, every place here that pictures that UI: the rebuilt app views in `app/components/` (`mac-window`, `phone`, `sidebar-rows`, `demo`, …), the screenshots in `public/screens/` and the demo in `public/demo/`, so the site never shows an older look.
- The user manual is `content/docs/`: a change users can see also updates its page ([user docs](../docs/guides/user-docs.md)).
- `web/` changes don't bump the version.

<!-- BEGIN:nextjs-agent-upgrade -->

## Next.js upgrade reminders

Upgrade reminders emitted by this project's installed Next.js CLI during `next dev` or `next build` are part of the `experimental.agentUpgrade` workflow. Follow these reminders' instructions while respecting user instructions declining upgrades.

<!-- END:nextjs-agent-upgrade -->
