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
- 通知改成小圓點：白色是新回覆，琥珀色等你回應，珊瑚紅是你開的 thread 失敗；只有你開的 thread 會通知。
- Thread 的 GitHub PR 依狀態上色顯示，點一下打開。
- 開新 thread 可選資料夾和模型，thread 裡也能換模型。
- 背景工作顯示在輸入框上方。
- 資料夾選擇器有最近資料夾和「取消」；「快速模式」改成開關。
- 無 bot 的 thread 歸在「No bot」，打字時新訊息不再和輸入框重疊。
- 擴充套件多了「登入設定」；登入代理時可「複製連結」和「貼上」；`/side` 可問忙碌 bot 的進度。
- 安裝會在背景繼續，失敗可重試。
- MCP 開始的 thread 標示來源 App，手機可撤銷 MCP App。
- Routine 設定更簡單；「同時幾個 thread」多了「不限」。
- 「網路」頁列出雲端助理，可重新命名或忘記。

### en-US
- Dots, not numbers: white for a reply, amber when it waits on you, coral when your thread failed; only your threads notify.
- Threads show their PR by state; tap to open.
- New threads: pick the folder and model. Background work shows above the message box.
- Folder recents; Fast mode switch; one No bot group.
- Login profiles; `/side` for busy bots.
- Background installs; simpler routines; Unlimited threads.
- MCP threads name their app; cloud assistants on Network.
