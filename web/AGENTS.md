<!-- BEGIN:nextjs-agent-rules -->
# This is NOT the Next.js you know

This version has breaking changes — APIs, conventions, and file structure may all differ from your training data. Read the relevant guide in `node_modules/next/dist/docs/` before writing any code. Heed deprecation notices.
<!-- END:nextjs-agent-rules -->

# Website

Rules for `web/` (Next.js), on top of the root [AGENTS.md](../AGENTS.md).

- The website shows the apps: a UI change in any app also updates, in the same change, every place here that pictures that UI: the rebuilt app views in `app/components/` (`mac-window`, `phone`, `sidebar-rows`, `demo`, …), the screenshots in `public/screens/` and the demo in `public/demo/`, so the site never shows an older look.
- The user manual is `content/docs/`: a change users can see also updates its page ([user docs](../docs/guides/user-docs.md)).
- `web/` changes don't bump the version.
