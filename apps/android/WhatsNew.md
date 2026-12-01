<!--
Google Play release notes for the Android app. Write it in the change that bumps the version:
a `## <version>` section with one `### <locale>` per Play language (zh-Hant, published as zh-TW;
en-US), listing what Android users notice, each under 500 characters (Play's limit;
tools/play-submit.py cuts longer notes at the last whole line). tools/play-submit.py reads the
released version's section; a version without one gets the PRs' "What's New: Android" bullets,
else a generic "Bug fixes and improvements" line. Delete old sections.
-->

## 2.56.2
### zh-Hant
- 聊天又能即時連結專案的 agent 設定（.mcp.json、CLAUDE.md 等）。
- Bot 開的 thread 預設不顯示狀態，可在 Threads 篩選選單打開，整個帳號共用。
- Thread 右上角：方案用量圓環（點開看各時段與上下文）、「再試一次」和含「重新命名」的「…」選單。
- 因接近用量上限而等待的工作會寫原因，附「仍然開始」和設定。
- bot 設定新增「接近用量上限時放慢」，預設關閉；讀不到或已重置不再誤卡。
- 「推理強度」滑桿軌道看得見了，每級有觸感回饋。
- Android 12 以下打開 artifact 不再閃退。
- Mac/Linux 更新註明 bot 不斷線；分頁通知點變小；載入改用 Codync 點陣圖示。
- 關閉「依電腦分組」時，可跨電腦拖曳排序 bot。
- 很長的訊息現在顯示成簡短的佔位提示，不再整則載入，因此大型對話不會用盡 App 的記憶體；點一下就能開啟這則訊息的前段內容，完整內容仍保留在裝置上。
### en-US
- Chats link .mcp.json and CLAUDE.md live again.
- Bot threads hide status; show them in the Threads filter.
- Threads: usage ring, Try again, Rename.
- Limit waits say why, with Start anyway. Unreadable/reset limits do not block.
- Slow down near a limit stays off.
- Effort slider: visible track, haptic ticks.
- Android ≤12 artifact fix; Mac/Linux updates keep bots running.
- Smaller tab dots, dot orb loader, cross-computer bot drag.
- Tap a very long message’s placeholder to read its start.

## 2.56.0
### zh-Hant
- 通知改成小圓點：白色是新回覆，琥珀色等你回應，珊瑚紅是 thread 失敗；只有你開的 thread 會通知。
- Thread 可中途換 agent 或登入；無 bot 的新 thread 沿用上次的選擇。
- Thread 右上角：上下文圓環、「再試一次」和含「重新命名」的「…」選單。
- 接近 agent 用量上限而等待的工作會寫出原因，並有「仍然開始」。
- bot 設定新增「接近用量上限時放慢」，可關閉。
- 讀不到用量或用量已重置時，工作不再卡住。
- 「推理強度」滑桿軌道看得見了，每級有觸感回饋。
- Android 12 以下打開 artifact 不再閃退。
### en-US
- One dot, no numbers: white new, amber waits on you, coral failed; only your threads notify.
- Switch a thread's agent or login; bot-less threads reuse your last choice.
- Threads: context ring, Try again, … menu with Rename.
- Tasks waiting near a usage limit say so, with Start anyway.
- New bot setting: Slow down near usage limit.
- No more waiting on an unread or reset usage limit.
- Effort slider: visible track, haptic ticks.
- Artifacts open on Android 12 and earlier.

## 2.55.0
### zh-Hant
- 通知改成小圓點：白色是新回覆，琥珀色等你回應，珊瑚紅是你開的 thread 失敗；只有你開的 thread 會通知。
- Thread 的 GitHub PR 依狀態上色顯示，點一下打開。
- 新 thread 可選資料夾，也能換模型、agent、登入；無 bot 的 thread 沿用上次的 agent 和模型。
- 背景工作顯示在輸入框上方。
- 資料夾選擇器有最近資料夾和「取消」；「快速模式」改成開關。
- 無 bot 的 thread 歸在「No bot」；新訊息不再和輸入框重疊。
- 擴充套件多了「登入設定」；`/side` 可問忙碌 bot 的進度。
- 安裝在背景繼續，失敗可重試；Routine 設定更簡單；「同時幾個 thread」可設「不限」。
- MCP 開始的 thread 標示來源 App，手機可撤銷 MCP App。
- 「網路」頁列出雲端助理、它的信與存取規則。

### en-US
- Dots, not numbers: white for a reply, amber waits on you, coral for a failed thread; only your threads notify.
- Threads show their PR by state; tap to open.
- Threads: pick folder, model, agent, login.
- Background work shows above the box.
- Folder recents, Cancel; Fast mode switch.
- No bot threads: one group, last agent/model.
- Login profiles; `/side` for busy bots.
- Background installs; simple routines; no thread cap.
- MCP threads name their app.
- Network: assistants, mail, access.