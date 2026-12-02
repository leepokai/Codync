<!--
Google Play release notes for the Android app. Write it in the change that bumps the version:
a `## <version>` section with one `### <locale>` per Play language (zh-Hant, published as zh-TW;
en-US), listing what Android users notice, each under 500 characters (Play's limit;
tools/play-submit.py cuts longer notes at the last whole line). tools/play-submit.py reads the
released version's section; a version without one gets the PRs' "What's New: Android" bullets,
else a generic "Bug fixes and improvements" line. Delete old sections.
-->

## 2.57.0
### zh-Hant
- 模型按鈕標出備援、可切回；用量重置時自動重送。
- 「依狀態排序」改成「依狀態分組」：Bots 與 Threads 依「需要你、未讀、正在工作」等標題分組並顯示數量。
- 聊天又能即時連結專案的 agent 設定（.mcp.json、CLAUDE.md 等），設定裡依種類分組收合、可篩選。
- Bot 開的 thread 預設不顯示狀態，可在 Threads 篩選選單打開，整個帳號共用。
- Thread 右上角：方案用量圓環（點開看各時段與上下文）、「再試一次」和含「重新命名」的「…」選單。
- 因接近用量上限而等待的工作會寫原因，附「仍然開始」和設定。
- bot 設定新增「接近用量上限時放慢」，預設關閉；讀不到或已重置不再誤卡。
- 「推理強度」滑桿軌道看得見了，每級有觸感回饋。
- Android 12 以下打開 artifact 不再閃退。
- Mac/Linux 更新註明 bot 不斷線；分頁通知點變小；載入和執行中的工作流程改用 Codync 點陣圖示。
- 關閉「依電腦分組」時，可跨電腦拖曳排序 bot。
- 移除的連接器或技能不再顯示已加入。
- 缺少執行環境的連接器方式會標示「需要…」；起不來的連接器不再卡住聊天。
- 權限只剩 agent 的模式，在模型面板右下角選（輸入框和 bot 設定同一處）；Bypass 類模式下啟動開發伺服器等不再跳卡片。
### en-US
- Fallbacks: marked, Switch back, resend at reset.
- Group by status replaces Sort by status.
- Project agent settings: live links, grouped, filterable.
- Bot threads hide status (Threads filter).
- Threads: usage ring, Try again, … menu.
- Tasks near a limit say why.
- New setting: Slow down near limit.
- Effort slider track and haptics.
- Android ≤12 artifact fix; updates keep bots running.
- Smaller tab dots, new loader, bot drag across computers.
- Removed extensions lose Added.
- Connectors: missing runtime marked; can't stop a chat.
- Permissions are the agent's mode alone, picked at the bottom right of the model panel (message box and bot settings alike); bypass-type modes no longer ask before a dev server starts.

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