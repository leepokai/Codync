<!--
Google Play release notes for the Android app. Write it in the change that bumps the version:
a `## <version>` section with one `### <locale>` per Play language (zh-Hant, published as zh-TW;
en-US), listing what Android users notice, each under 500 characters (Play's limit;
tools/play-submit.py cuts longer notes at the last whole line). tools/play-submit.py reads the
released version's section; a version without one gets the PRs' "What's New: Android" bullets,
else a generic "Bug fixes and improvements" line. Delete old sections.
-->

## 2.55.0
### zh-Hant
- 開新 thread 可選資料夾和模型；thread 裡也能換模型。
- Claude Code 的背景工作會在輸入框上方的膠囊顯示，跑完後由它接著回報。
- 最近使用的資料夾集中在一張卡片裡，並多了「取消」。
- 推理強度旁直接顯示程度；「快速模式」改成開關。
- 沒有 bot 的 thread 集中在「No bot」，用 Codync 建立的資料夾顯示為「專屬資料夾」。
- 收到新回覆時，訊息不會再和輸入框重疊。
- 擴充套件多了「登入設定」；登入代理時多了「複製連結」和「貼上」。
- 輸入 `/side` 加上問題，可在 Claude Code 的 bot 忙時問進度。
- bot 的「同時幾個 thread」在 6 之後多了「不限」。
- 安裝代理時可以關掉畫面，會繼續安裝，失敗可以重試。
- Thread 的 GitHub PR 會顯示在上方，點一下就打開。

### en-US
- Pick a new thread's folder and model, or switch it.
- Background work shows above the message box.
- Folder picker: recents in one card, Cancel.
- Effort shows its level; Fast mode is a switch.
- Bot-less threads: one No bot group, Own folder.
- Replies no longer overlap the message box.
- Extensions lists login profiles.
- `/side` asks a busy Claude Code bot how it goes.
- Agent installs go on in the background.
- Threads at once can be Unlimited.
- Thread pull requests show at the top.
