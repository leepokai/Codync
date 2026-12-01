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
- Bot 開的 thread 預設不顯示狀態，收合的群組不再一直掛紅點；可在 Threads 篩選選單打開「顯示 bot 開的 thread 狀態」，整個帳號共用。
- Thread 右上角：方案用量圓環（預設每週，點開看各時段與上下文）、「再試一次」和含「重新命名」的「…」選單。
- 工作因 agent 用量接近上限而等待時，列上會寫出原因，並提供「仍然開始」和前往設定的按鈕。
- bot 設定的「同時幾個 thread」下方新增「接近用量上限時放慢」，預設關閉：打開後，agent 用量接近上限時一次只跑一個 thread，讓剩下的用量撐久一點。
- 讀不到用量（例如沒有網路）或用量已重置時，不再誤以為接近上限而讓工作卡住。
- bot 設定裡選擇模型時，「推理強度」滑桿的軌道現在看得見了；拖動滑桿時每換一級都有觸感回饋。
- 在 Android 12 以下的手機打開 bot 的 artifact 時，app 不再閃退。
- 電腦有新版可更新時，Mac 和 Linux 會註明 bot 和 thread 不會中斷。
- 分頁上的通知點變小了。
- 載入圖示改用 Codync 自己的點陣圖示。
- 關閉「依電腦分組」時，可跨電腦拖曳排序 bot。
### en-US
- Bot threads show no status by default; Show bot threads' status brings it back.
- Threads: plan usage ring, Try again, … menu with Rename.
- Tasks waiting near a limit say so, with Start anyway.
- New bot setting, off by default: Slow down near usage limit.
- Work no longer waits on an unreadable or reset limit.
- Effort slider: a visible track and haptic ticks.
- Artifacts no longer crash Android 12 and earlier.
- Mac/Linux updates say bots keep working.
- Smaller tab dots.
- Loading shows Codync's own dot orb.
- Group by computer off: drag bots across computers.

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