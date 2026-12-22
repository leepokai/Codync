/** @type {import('next').NextConfig} */
const nextConfig = {
  reactStrictMode: false,
  // Next 16.3+ otherwise writes AGENTS.md / CLAUDE.md into every scaffolded
  // project on first `dev` (16.5+ also adds upgrade instructions to
  // AGENTS.md), leaving a dirty tree before anything is edited.
  agentRules: false,
  experimental: { agentUpgrade: false },
};

export default nextConfig;
