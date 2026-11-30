<!--
Google Play release notes for the Android app. Write it in the change that bumps the version:
a `## <version>` section with one `### <locale>` per Play language (zh-Hant, published as zh-TW;
en-US), listing what Android users notice, each under 500 characters (Play's limit;
tools/play-submit.py cuts longer notes at the last whole line). tools/play-submit.py reads the
released version's section; a version without one gets the PRs' "What's New: Android" bullets,
else a generic "Bug fixes and improvements" line. Delete old sections.
-->

## 2.56.0
### zh-Hant
- Thread 右上角改成和 Claude app 一樣的一組按鈕：thread 失敗或停止時有「再試一次」；中間的小圓環顯示這個對話的上下文已用了幾 %（agent 有回報時才出現，80% 起變成琥珀色），點一下可看用了多少 tokens、這個 agent 帳號的方案用量，以及電腦是否因接近用量上限而一次只跑一個 thread；「…」選單裡有「重新命名」、「詳情」、停止、複製標題或資料夾路徑和移除。
- 工作因為 agent 用量接近上限而等待時，列上會寫出原因，例如「等待中：Claude Code 用量接近上限」，並提供「仍然開始」和前往設定的按鈕。
- bot 設定的「同時幾個 thread」下方新增「接近用量上限時放慢」：關掉後，接近上限時也會照設定的數量同時跑。
- 讀不到用量（例如沒有網路）或用量已重置時，不再誤以為接近上限而讓工作卡住。
- bot 設定裡選擇模型時，「推理強度」滑桿的軌道現在看得見了；拖動滑桿時每換一級都有觸感回饋。

### en-US
- A thread's top right now works like Claude's app: Try again when the thread failed or was stopped; a small ring showing how full the conversation's context is (when its agent reports it, amber from 80%), which opens the tokens used, the plan usage of the agent's account, and whether your computer is running one thread at a time near a usage limit; and a … menu with Rename, Details, Stop, Copy title or folder path, and Drop.
- A task waiting because its agent is near its usage limit now says so, for example "Waiting: Claude Code usage near limit", with Start anyway and a way to the setting.
- New in a bot's settings, under Threads at once: Slow down near usage limit. Turn it off to keep running up to Threads at once near the limit.
- Work no longer waits for a usage limit Codync couldn't read (offline, for example) or one that has reset since.
- The Effort slider's track now shows when picking a model in a bot's Settings, and each level gives a haptic tick as you drag.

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
