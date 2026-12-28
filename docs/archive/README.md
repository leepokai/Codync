---
description: Read when you look for the history of a decision, to find the old plan or audit and what replaced it. Nothing here is current.
---

# Archived plans and audits

These documents retain decisions and observations from before the current refactors. They are **historical records**, not current implementation instructions, deployment status, or open-bug lists.

## Plans

Every plan that was built or dropped, kept for its decisions and their reasons ([how a plan gets here](../guides/writing-docs/plans.md#finish-or-drop-one)).

<!-- plans: written by node tools/docs-plans.mjs --index -->

<!-- /plans -->

## Dated records

| Record | Date | Current replacement |
|---|---|---|
| [Cloudflare account/device plan](cloudflare-account-device-plan-2026-09-25.md) | 2026-09-25 | [Architecture](../architecture/overview.md), [protocol](../reference/remote-relay.md), [environments](../guides/environments-and-deployment.md) |
| [Bot/computer/SSH plan](bot-computer-ssh-plan-2026-09-25.md) | 2026-09-25 | [Accounts and SSH](../guides/accounts-and-ssh.md), [file structure](../architecture/file-structure.md) |
| [UI audit](ui-audit-2026-09-25.md) | 2026-09-25 | [UI conventions](../design/ui-conventions.md), [widgets](../design/mobile-widgets.md) |
| [SwiftUI Mac chat](macos-chat-swiftui-2026-10-05.md) | 2026-10-05 | [Desktop app](../architecture/desktop-app.md) |
| [UI and device access: the task ledger](ui-and-device-access-2026-10-22.md) | 2026-10-22 | [UI conventions](../design/ui-conventions.md), [devices and access](../architecture/connections/sign-in-and-pairing.md) |
| [Background tasks: the first design](background-tasks-plan-2026-11-15.md) | 2026-11-15 | [The event box](../plans/event-box.md), [background tasks](../features/work.md) |

Do not interpret old “not implemented” statements, delegation assignments, version numbers or test reports as the state of the current checkout. Reassess an audit finding against source before turning it into work.

- [Widget verification record, 2026-09-26](mobile-widgets-verification-2026-09-26.md): historical observations and remaining system integration checks.
