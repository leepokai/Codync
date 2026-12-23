# Cloud and relays

Rules for `cloud/`, `relay/`, `private-relay/` and `discord/`, on top of the root [AGENTS.md](../AGENTS.md).

- `cloud/`: Cloudflare accounts, encrypted relay, Durable Objects and D1, tests in `cloud/test/`. `private-relay/`: a single-process subset of that relay a person runs for their own computers (Node, `node:sqlite`), tests in `private-relay/test/`. `relay/`: Cloudflare push worker, with Node assertion tests. TypeScript with two-space indentation, `kebab-case.ts` files. Build and test commands: [component checks](../docs/guides/development.md#component-checks).
- **Cloudflare Workers deploy from CI, never from an agent.** A branch tests its `cloud/` change on its own local Cloudflare Worker (a worktree's `npm run dev` starts one by itself), never on `dev-api`: [which cloud](../docs/guides/cloudflare-testing.md#which-cloud-a-change-is-tested-on).
- A push to `dev` that changed `cloud/` deploys it to `dev-api` (migrations first, routes checked), and a push to `main` deploys `cloud/`, `relay/` and `discord/` as they differ from the live Workers, before Auto Tag tags the release, so no host ships ahead of its cloud (#741); a failed deploy tags nothing.
- Each environment has its own Cloudflare token (GitHub environments `dev`, `main`), held only by the deploy job. A binding or secret a change needs is created in the environment before it merges: [deploying from CI](../docs/guides/environments-and-deployment.md#deploying-from-ci), [releasing cloud changes](../docs/guides/environments-and-deployment.md#releasing-cloud-changes). Every key and its rules: [secrets](../docs/reference/secrets.md).
- `cloud/`, `relay/` and `discord/` changes don't bump the version.
