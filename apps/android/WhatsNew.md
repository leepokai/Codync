<!--
Google Play release notes for the Android app. Write it in the change that bumps the version:
a `## <version>` section with one `### <locale>` per Play language (zh-Hant, published as zh-TW;
en-US), listing what Android users notice, each under 500 characters (Play's limit;
tools/play-submit.py cuts longer notes at the last whole line). tools/play-submit.py reads the
released version's section; a version without one gets the PRs' "What's New: Android" bullets,
else a generic "Bug fixes and improvements" line. Delete old sections.
-->

## 2.57.3
### zh-Hant
- 修正聊天訊息中緊接中文標點或結束標記前帶空白的粗體文字顯示成星號；程式碼、連結與跳脫字元保持原樣。
- 聊天裡的檔案按「下載」會直接存到手機的「下載」資料夾（Codync 子資料夾），卡片顯示「已存到「下載」」；要傳到其他 app，長按卡片選「分享」，看大圖時也有分享按鈕。
- 訊息開頭的 agent 技能（如 /ego-browser）也會變成膠囊，仍照打的交給 agent。
- 「刪除舊的 thread」預設改為 30 天後，沒選過的電腦會刪掉結束超過 30 天的 thread；之前選過「永久保留」的也算沒選過，想保留請到「電腦」再改成「永久保留」。
- 網路（不同電腦的 bot 互傳訊息）正式推出，不再標示「測試版」。
### en-US
- Fixed bold text showing literal asterisks around Chinese punctuation or spaces before the closing marker in chat replies, while preserving code, links and escaped characters.
- Download now saves a file a bot shares to your phone's Downloads (in a Codync folder), and the card says Saved to Downloads. To send it to another app, press and hold the card and pick Share; the full-size picture has a Share button too.
- An agent's skill at the start (such as /ego-browser) shows as a capsule too, and still goes as typed.
- Delete old threads defaults to After 30 days. To keep all threads, pick Keep forever in Computers (again, if set before).
- Network (bots on your computers messaging each other) is out of beta.

## 2.57.2
### zh-Hant
- 壓縮對話移到模型面板底部中間。
- 「顧問模式」改名為「Thread 設定」。
- 「設定」新增每週用量卡片。
- 模型按鈕標出備援、可切回；用量重置或斷網恢復後自動重送。
- 連接器有自己的頁面，按「連線」才連。
- 「依狀態分組」取代「依狀態排序」，標題附數量。
- 專案的 agent 設定即時連結，可依 agent 收合、篩選。
- Bot 開的 thread 預設不顯示狀態。
- Thread 右上角：用量圓環、「再試一次」和「…」選單。
- 接近用量上限的工作會寫原因，也可選擇放慢。
- 「推理強度」滑桿有觸感回饋；Android 12 以下打開 artifact 不再閃退。
- 分頁通知點變小；新載入圖示；可跨電腦拖曳排序 bot。
- 移除的連接器或技能不再顯示已加入；缺執行環境會標示。
- 權限在模型面板右下角選。
- 技能在輸入框裡是膠囊；中間打 / 也列出 agent 技能。
- 確認對話框的按鈕並排；長按自己的訊息可回溯聊天。
- 開發伺服器開了很多埠時，列上仍看得到它的名稱。
- 遠端螢幕在外更順。
- 隱藏的 bot 在列表底部「已隱藏」，長按取消隱藏。

### en-US
- Summarize: model panel. Advisor mode → Thread settings.
- Settings: weekly usage.
- Fallbacks: back, resend; offline waits.
- Group by status; agent settings fold, filter.
- Thread menu, usage, Try again; bot threads hide status.
- Near limits: why; Slow down.
- Effort haptics; Android ≤12 fix. Connectors: own page.
- Permissions: model panel. Skill capsules, / mid-text.
- Rewind: long-press a message.
- Dev servers keep names; remote screen smoother.
- Hidden bots: Hidden section.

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