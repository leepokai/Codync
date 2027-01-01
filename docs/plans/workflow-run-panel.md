---
description: Read before changing the canvas overlay for workflow steps without visible nodes, including activity and completion status.
status: proposed
updated: 2027-01-01
---

# Workflow canvas run panel

## Goal

Find the current step, a failure or a pending decision at a glance while keeping the canvas usable. In the six-step example, Plan through Final fit without scrolling at the default text size in a 640 px high desktop workspace. Read a step's activity on demand.

## Decided

- 2027-01-01: The maintainer wants repeated green Done labels removed. Use a quiet neutral check with the localized status in its accessible name. Distinguish skipped, rejected, stopped and failed outcomes from success. Why: Repeated success labels compete with the step that needs attention.
- 2027-01-01: Keep the existing canvas design system, execution order and permissions. This is a presentation proposal awaiting review. Why: A layout change should preserve familiar controls and behavior.

## Parts

| Part | State | Pull request |
|---|---|---|
| Compact run list, activity disclosure and equivalent step states on supported clients | open | |

## Open decisions

- How much space should the list reserve? Recommended: start at 320 px on desktop, constrained by the available canvas, with an option to collapse to the current status. Wrap metadata at larger text sizes.
- Where should activity open? Recommended: expand one row in place to keep the surrounding steps visible and avoid a second overlay.

## Not doing

- Changing execution, approvals, the history browser, node editing or the script format. Plan is the example's first step, not the panel title.

## Current behavior

[WorkflowsView](../../apps/desktop/src/renderer/views/workflows/WorkflowsView.tsx) lists visible call steps without a matching displayed node. Each uses a vertical stack for title, agents, details, activity and status. The [canvas stylesheet](../../apps/desktop/src/renderer/views/workflows/workflows.css) already sizes the floating list to at most 360 px with bounded scrolling. [StepActivity](../../apps/desktop/src/renderer/views/workflows/StepActivity.tsx) puts a button inside another vertical stack. This layout explains the tall rows in the screenshot without assuming a missing stylesheet.

## Proposed interaction

1. Reuse the existing overlay and [desktop design tokens](../guides/desktop-styles.md). Give the header a run identifier and current status. Keep the summary visible on scroll. Show a count only when its scope is clear. Never infer a total from calls that have appeared so far.
2. Keep phase headings and render each row as status symbol, step title, secondary agent trail, aligned duration when known and a disclosure only where details exist. Use a distinct shape and text for running, failure and approval. Keep multiple pending actions visible. Reveal the first item needing attention on open without stealing focus or following ticks while the user reads.
3. Use a native button with expanded state for the disclosure. Preserve the activity capability flag, pagination, live refresh, empty and error states. Keep retry, grouped counts, child disclosure and explicit approval controls separate from the row button. Show the full request before a decision. Opening a row never approves, retries or stops anything.
4. Keep long names, fallback chains and error text readable in detail. Key state by run and step. Clear stale detail when switching runs. Preserve keyboard focus and scroll position. At narrow widths put metadata on a second line. Allow internal scrolling and a compact summary so canvas controls stay reachable.

## Implementation and acceptance

- Split the list rendering from WorkflowsView and reuse the existing activity reader and action handlers. Preserve graph filtering and existing run controls. Apply the same information hierarchy to corresponding iOS and Android lists and terminal rows. Check website illustrations for this surface. Keep native navigation where a floating canvas panel does not exist.
- Test a mixed run with long labels, phases, grouped calls, parallel approvals, a failed attempt with and without retry, missing times and no activity. Verify localized accessible status, keyboard activation, focus return, reduced motion, large text, light and dark themes, and narrow widths. Check that opening one log does not fetch others or trigger actions.
- Before shipping, compare before and after screenshots on the real sandbox desktop, walk the phone flows with Maestro, exercise terminal equivalents and update user guidance. Follow the repository's analytics rules without logging step content. The interactive design uses sample data and does not exercise a host.
