// The dev accounts nobody used for 30 days (src/idle-accounts.ts), listed by hand with your own wrangler login and the
// `.env.development` key: `npm run idle-accounts` only lists, `npm run idle-accounts -- --delete` deletes up to 20,
// once wrangler.toml's IDLE_ACCOUNTS_DELETE_FROM has come (before, its report says `"mode": "report"`).
// Prints counts and user ids, never an email or a name.
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { parseArgs } from "node:util";
import { unstable_readConfig } from "wrangler";
import { requireKey } from "../../apps/desktop/tools/dev-account.mjs";
import { idleAccounts } from "../src/idle-accounts.ts";

const { values } = parseArgs({ options: { delete: { type: "boolean", default: false } } });

const { CLERK_ISSUER, IDLE_ACCOUNTS_DELETE_FROM } = unstable_readConfig({ config: fileURLToPath(new URL("../wrangler.toml", import.meta.url)), env: "dev" }).vars;

/** The dev cloud's database, read through wrangler. */
const DB = {
  prepare: (sql) => ({
    all: async () => {
      const args = ["--no-install", "wrangler", "d1", "execute", "codync-dev", "--env", "dev", "--remote", "--json", "--command", sql];
      const out = execFileSync("npx", args, { cwd: fileURLToPath(new URL("..", import.meta.url)), encoding: "utf8", maxBuffer: 64 * 1024 * 1024 });
      return JSON.parse(out)[0];
    },
  }),
};

const report = await idleAccounts({ DB, CLERK_ISSUER, CLERK_SECRET_KEY: requireKey(), IDLE_ACCOUNTS_DELETE_FROM }, values.delete ? "delete" : "report", Date.now());
console.log(JSON.stringify(report, null, 2));
if (report.failed.length) process.exitCode = 1;
