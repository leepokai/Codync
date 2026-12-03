<!--
Google Play release notes for the Android app. Write it in the change that bumps the version:
a `## <version>` section with one `### <locale>` per Play language (zh-Hant, published as zh-TW;
en-US), listing what Android users notice, each under 500 characters (Play's limit;
tools/play-submit.py cuts longer notes at the last whole line). tools/play-submit.py reads the
released version's section; a version without one gets the PRs' "What's New: Android" bullets,
else a generic "Bug fixes and improvements" line. Delete old sections.
-->

## 2.57.2
### zh-Hant
- 壓縮對話移到模型面板底部中間，只剩這裡。
- 「顧問模式」改名為「Thread 設定」。
- 「設定」新增用量卡片，直接看每週用量。
- 模型按鈕標出備援、可切回；用量重置時自動重送。
- 連接器有自己的頁面，按「連線」才連。
- 「依狀態分組」取代「依狀態排序」，標題附數量。
- 專案的 agent 設定（.mcp.json、CLAUDE.md）即時連結，可依 agent 收合、篩選。
- Bot 開的 thread 預設不顯示狀態，可在 Threads 篩選打開。
- Thread 右上角：用量圓環、「再試一次」和「…」選單。
- 接近用量上限而等待的工作會寫原因。
- bot 設定新增「接近用量上限時放慢」，預設關閉。
- 「推理強度」滑桿看得見了，有觸感回饋。
- Android 12 以下打開 artifact 不再閃退。
- 分頁通知點變小；新載入圖示；可跨電腦拖曳排序 bot。
- 移除的連接器或技能不再顯示已加入。
- 連接器缺執行環境會標示；起不來不再卡住聊天。
- 權限只剩 agent 的模式，在模型面板右下角選。
- 選的技能顯示為標籤；訊息中間打 / 也列出技能。
- 確認對話框的按鈕改為並排。
- 長按自己的訊息可回溯聊天。
### en-US
- Summarize long chats: model panel, middle.
- Advisor mode is now Thread settings.
- Usage card in Settings shows weekly usage at a glance.
- Fallbacks: Switch back, resend.
- Group by status.
- Agent settings: live; fold, filter.
- Bot threads hide status.
- Threads: usage ring, Try again, menu.
- Near limits: tasks say why; Slow down.
- Effort haptics; Android ≤12 fix.
- Smaller dots, new loader.
- Removed extensions lose Added.
- Connectors: own page, Connect.
- Permissions: one menu, model panel.
- Skills as tags; / mid-text.
- Dialog buttons side by side.
- Rewind: long-press your message.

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