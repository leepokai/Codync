// GitHub webhook (pull_request, issues, star): a linked member earns a role as soon as their pull request merges
// or their issue opens, without opening the link again, and Contributor as soon as a pull request of ours that names
// them as co-author merges into dev (coauthors.ts); issues get their forum posts (issues.ts); each 100th
// star is celebrated in #milestones.

import { coAuthorIds } from "./coauthors.ts";
import { type Commit, github, githubAll, githubLogin, grant, notify, owner, profile, roles, type Role } from "./guild.ts";
import { json } from "./http.ts";
import { verify } from "./hmac.ts";
import type { Env } from "./index.ts";
import { type Issue, syncIssue } from "./issues.ts";
import { celebrate } from "./milestones.ts";

interface Item {
  number: number;
  html_url: string;
  user: { id: number; login: string };
}

interface Payload {
  action: string;
  pull_request?: Item & { merged: boolean; merge_commit_sha: string; base: { ref: string } };
  issue?: Item & Issue;
  repository?: { stargazers_count: number };
}

const done = () => new Response(null, { status: 204 });

export async function webhook(req: Request, env: Env): Promise<Response> {
  const body = await req.text();
  const signature = req.headers.get("X-Hub-Signature-256")?.replace(/^sha256=/, "") ?? "";
  if (req.method !== "POST" || !(await verify(env.GITHUB_WEBHOOK_SECRET, body, signature))) {
    return new Response("Bad signature", { status: 401 });
  }
  const event = req.headers.get("X-GitHub-Event");
  const payload = JSON.parse(body) as Payload;
  if (event === "star" && payload.action === "created" && payload.repository) {
    await celebrate(env, "stars", payload.repository.stargazers_count);
    return done();
  }
  if (event === "issues" && payload.issue) {
    const { number } = payload.issue;
    // The daily run posts an open issue whose post failed here; the role below goes ahead either way.
    await syncIssue(env, payload.action, payload.issue).catch((e) => console.error("issue sync failed", { issue: number, error: String(e) }));
  }
  const { pull_request: pr } = payload;
  if (event === "pull_request" && payload.action === "closed" && pr?.merged && pr.base.ref === "dev" && pr.user.login === owner(env)) {
    await creditCoAuthors(env, pr);
  }
  const earned = earnedBy(event, payload, env);
  if (!earned) return done();
  const { role, item, what } = earned;
  const discordId = await env.LINKS.get(`github:${item.user.id}`);
  if (discordId) await award(env, discordId, role, item.user.login, what, item.html_url);
  return done();
}

/** Remembers each co-author our merged pull request names (guild.ts reads it at link time) and gives a linked one Contributor. */
async function creditCoAuthors(env: Env, pr: Item & { merge_commit_sha: string }): Promise<void> {
  const commits = await githubAll<Commit>(env, `pulls/${pr.number}/commits`);
  // A squash merge writes the credit into its own commit only.
  commits.push(await json<Commit>(`https://api.github.com/repos/${env.REPO}/commits/${pr.merge_commit_sha}`, github(env)));
  const [contributor] = roles(env);
  const ids = coAuthorIds(commits.map((c) => c.commit.message).join("\n")).filter((id) => id !== String(pr.user.id));
  // Every credit is saved before any role, so a failed award costs nobody theirs.
  for (const id of ids) {
    const key = `coauthor:${id}`;
    if (!(await env.LINKS.get(key))) await env.LINKS.put(key, String(pr.number));
  }
  let failed = 0;
  for (const id of ids) {
    try {
      const discordId = await env.LINKS.get(`github:${id}`);
      if (discordId) await award(env, discordId, contributor, await githubLogin(env, id), `co-author of PR #${pr.number}`, pr.html_url);
    } catch (e) {
      failed++;
      console.error("co-author award failed", { pr: pr.number, github: id, error: String(e) });
    }
  }
  // The delivery still fails on GitHub, where it can be redelivered: roles already given are skipped.
  if (failed > 0) throw new Error(`${failed} co-author award(s) failed for PR #${pr.number}`);
}

async function award(env: Env, discordId: string, role: Role, login: string, what: string, url: string): Promise<void> {
  const granted = await grant(env, discordId, [role], `GitHub @${login} ${what}`);
  if (granted.length === 0) return;
  await notify(env, `<@${discordId}> (${profile(login)}) earned ${role.name} with [${what}](${url})`);
  console.log("role earned", { discord: discordId, github: login, role: role.name });
}

function earnedBy(event: string | null, payload: Payload, env: Env): { role: Role; item: Item; what: string } | null {
  const [contributor, reporter] = roles(env);
  const { pull_request: pr, issue } = payload;
  if (event === "pull_request" && payload.action === "closed" && pr?.merged) {
    return { role: contributor, item: pr, what: `PR #${pr.number}` };
  }
  if (event === "issues" && payload.action === "opened" && issue) {
    return { role: reporter, item: issue, what: `issue #${issue.number}` };
  }
  return null;
}
