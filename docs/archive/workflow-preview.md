---
description: Read before changing how the canvas previews dynamic scripts or the Workflow script editor wraps long lines.
status: built
updated: 2026-12-31
---

# Preview a workflow and read its script

**Now:** [Workflows](../features/workflows.md) describes script previews and editing.

## Goal

Before starting a script, see its possible steps, their order and which actions need approval. The After code change example currently shows only a trigger. Its long prompts also obscure the surrounding JavaScript in the editor.

## Decided

- 2026-12-31: Keep the existing WorkflowCanvas, WorkflowNodes, WorkflowEdges, navigation tools, zoom and minimap in read-only mode. Why: the user wants the same canvas before execution, with source links and explicit branches.
- 2026-12-31: Keep Script separate with line numbers, syntax colors and indentation-aware wrapping. Why: reading a long prompt must not modify it.

- 2026-12-31: Derive the preview in the host without evaluating the script or changing its source. Why: opening an unapproved file must have no side effects.
- 2026-12-31: Keep the source authoritative. Why: a partial preview cannot safely round-trip into an executable graph.

## Parts

| Part | State | Pull request |
|---|---|---|
| Read-only host preview with source locations and explicit unknowns | built | #1881 |
| Canvas, step navigation and accessible ordered views | built | #1882 |
| Script editing with stable line numbers and visual wrapping | built | #1883 |

## Open decisions

None.

## Not doing

- Running code to guess inputs, predicting a branch, changing the stored graph or formatting the file on open.
- Adding editing privileges to read-only clients.

## Acceptance

Parse a bounded syntax tree. Resolve unambiguous local helpers and literal labels, respecting scope and shadowing. Preserve order and nested guards. Show unresolved calls and dynamic repetition as runtime-dependent. Do not infer a call from a comment, string or unused helper. Parsing errors retain the source and never show a stale preview as current.

The example calls Plan, then conditionally Simplify and Walk, then a push approval and PR when shipping. Docs runs for non-docs requests even when shipping is off. Final, merge approval and Merge are conditional on shipping and passing the gate. Distinguish the two approval sites. Test both skip paths and source links, including a long wrapped line.

Use monospace text with restrained highlighting, a line gutter and hanging indentation. Soft wraps never change the bytes, line count or selection. Test Unicode, tabs, undo, cancel, stale revisions and save. Cover desktop and terminal editing surfaces and the phone views available under existing permissions. Verify the real apps headlessly.
