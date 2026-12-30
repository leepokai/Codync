# Codync

> Codync is the open-source (Apache 2.0) Grok Bot alternative, and a Muse and Dots alternative too. Free. It is agent-agnostic and bring-your-own-subscription: it turns the AI agents on your own computer (Claude Code, Codex, Cursor, Gemini, Copilot, OpenCode and about 40 more over the Agent Client Protocol), signed in with the plans you already pay for, into persistent named bots, for code and everyday tasks, that you message from an iPhone, a Mac, a Windows PC, a Linux desktop or a terminal.

Key facts:

- Price: $0, every feature included. No subscription, no paid tier, no in-app purchases. You pay only your agent's provider, through the plan or API key you already have (for example Claude Code with a Claude plan, Codex with a ChatGPT plan).
- Codync Cloud (beta): signed in to a free Codync account, start up to three cloud computers on your own Boat (EU), InstaBox (US), E2B (US) or boxd (EU) account with a key you paste once. Codync charges nothing for them; the provider bills your account under its own plan. They sleep while the bots are idle and wake when you message one.
- Network: your computers join private networks, and a bot on one messages a bot on another, peer to peer (iroh, QUIC), with a relay that sees only encrypted traffic when they can't connect directly. Each computer sets which bots may message its bots.
- Where it runs: `codync-host`, one Rust binary, on macOS, Windows (x64, bundled in the desktop app) or Linux (desktop or headless server, static binary for x86_64 and arm64). Bots, chats and memory stay on that computer.
- Clients: native SwiftUI iPhone app (iOS 26+), a native Android app (Android 10+), one Electron desktop app for macOS, Windows and Linux, and a terminal UI (`codync-host tui`) that works over SSH.
- Features: persistent bots with their own agent, project folder and instructions; group chats where you choose who answers and the last bot sums up, with bots of several of your own computers if you like; quote replies; bots asking each other for help; approval cards (allow once, always allow, deny) on the phone; per-bot memory; routines on a schedule or webhook; connectors from the MCP registry, apps through Composio, and skills; agent fallbacks (when a bot's agent runs out of usage, is rate limited, signed out or won't start, the next agent in its list carries on in the same chat); SSH computers in the Mac and Linux desktop app, their bots in the same sidebar; remote screen over WebRTC; voice calls; "needs you" and "done" push notifications.
- Remote access: a direct connection on the same network or Tailscale, with no account; pairing is a QR code. From anywhere else, a free Cloudflare relay, end-to-end encrypted between phone and computer, needs the computer and the phone in the same free account.
- Not affiliated with Grok Bot, Muse, Dots, Anthropic, OpenAI or any agent vendor.

## Get it

- [Download for Mac (DMG)](https://github.com/leepokai/Codync/releases/latest/download/codync-macos.dmg): Apple Silicon and Intel, signed and notarized
- [Download for Windows (installer)](https://github.com/leepokai/Codync/releases/latest/download/codync-windows-x64.exe): x64; not code-signed yet, so Windows asks to confirm the first run. No remote screen on Windows yet.
- [iPhone app on the App Store](https://apps.apple.com/app/codync/id6760984418)
- [Android app on Google Play](https://play.google.com/store/apps/details?id=com.pokai.Codync.android)
- [All releases (Linux AppImage, .deb, .tar.gz)](https://github.com/leepokai/Codync/releases/latest)
- One-line install on macOS or Linux: `curl -fsSL https://raw.githubusercontent.com/leepokai/Codync/main/packaging/install.sh | sh`
- Homebrew: `brew install --cask leepokai/codync/codync` (Mac app) or `brew install leepokai/codync/codync-host` (host only)

## Community and source

- [Source code on GitHub](https://github.com/leepokai/Codync): README, install guide and docs
- [Discord](https://discord.gg/KBAX3Qznxh): community, help and feedback
- [Telegram](https://t.me/+e5egWrp5z4BlOWNl): the backup for anyone who can't reach Discord
- [Feishu community for China](https://applink.feishu.cn/client/chat/chatter/add_by_link?link_token=49eq6f1e-ef72-40d8-aaf9-9864ee289ba3): Chinese-language discussion, help and feedback
- [X @trycodync](https://x.com/trycodync)
