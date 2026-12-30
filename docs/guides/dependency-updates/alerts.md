---
description: Read when a Dependabot alert has no pull request, or to list the open alerts.
---

# Alerts without a pull request

A [security update](../dependency-updates.md#security-updates) can fail when only other packages ask for the package.
Seen once: `tar` in `apps/desktop`, asked for by `app-builder-lib` and `node-gyp` (both under electron-builder) and
held on version 8 by our `overrides` in `package.json`. The only way up Dependabot found was an older
electron-builder, so it opened nothing and left the error on the alert. The routines that process its pull requests
have nothing to pick up then.

The open alerts, each with its pull request or error:

```sh
gh api graphql -F owner='{owner}' -F repo='{repo}' -f query='query($owner:String!,$repo:String!) {
  repository(owner:$owner,name:$repo) { vulnerabilityAlerts(states:OPEN,first:50) { nodes {
    number securityVulnerability { package { name } }
    dependabotUpdate { pullRequest { number } error { title body } } } } } }'
```

Such an alert is fixed by a change of our own into `dev`: the override's lowest version goes up to a fixed one, then
`npm install` in that folder moves the lockfile. The version the lockfile ends on can have advisories of its own, so
it is scanned again ([the command](../development.md#component-checks), *Dependency vulnerabilities*).
