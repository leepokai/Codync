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
- Thread 右上角改成和 Claude app 一樣的一組按鈕：thread 失敗或停止時有「再試一次」；中間的小圓環顯示這個對話的上下文已用了幾 %（agent 有回報時才出現，80% 起變成琥珀色），點一下可看用了多少 tokens、這個 agent 帳號的方案用量，以及電腦是否因接近用量上限而一次只跑一個 thread；「…」選單裡有「重新命名」、「詳情」、停止、複製標題或資料夾路徑和移除。
- Thread 的 GitHub PR 依狀態上色顯示在上方與清單中，點一下打開。
- 新 thread 可選資料夾，也能換模型、agent、登入。
- 背景工作顯示在輸入框上方，跑完後 Claude Code 會自己接著處理。
- 資料夾選擇器的最近資料夾集中在一張卡片，並有「取消」。
- 推理強度旁顯示目前程度；「快速模式」改成開關。
- Codync 建立的資料夾顯示「專屬資料夾」；無 bot 的 thread 歸在「No bot」。
- 打字時新訊息不再和輸入框重疊。
- 擴充套件多了「登入設定」；登入代理時可「複製連結」和「貼上」。
- 在 bot 聊天輸入 `/side` 可在它忙時問進度（Claude Code）。
- 關掉安裝畫面後安裝會在電腦上繼續，失敗可重試。
- 透過 MCP 開始的 thread 會標示來源 App，手機也能撤銷 MCP App。
- Routine 設定改成三組卡片，頻率和星期直接點選。
- bot 的「同時幾個 thread」多了「不限」。
- 「網路」頁列出雲端助理（如 chatgpt@cloud）、它的信與存取規則。

### en-US
- A thread's top right now works like Claude's app: Try again when the thread failed or was stopped; a small ring showing how full the conversation's context is (when its agent reports it, amber from 80%), which opens the tokens used, the plan usage of the agent's account, and whether your computer is running one thread at a time near a usage limit; and a … menu with Rename, Details, Stop, Copy title or folder path, and Drop.
- Threads show their PR, colored by state; tap to open.
- Threads: pick folder, model, agent, login.
- Background work shows above the message box.
- Folder picker: recents, Cancel.
- Effort shows its level; Fast mode switch.
- Bot-less threads: Own folder, one No bot group.
- Replies no longer cover the message box.
- Login profiles; `/side` for busy bots.
- Background installs; simpler routines; Unlimited threads.
- MCP threads name their app.
- Network: assistants, mail, access rules.

