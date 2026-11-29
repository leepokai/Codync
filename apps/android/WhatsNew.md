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
- 開新 thread 可選工作資料夾和模型；在 thread 裡也能換模型。
- Thread 裡 Claude Code 在背景執行的指令、workflow 和監看，會在輸入框上方的膠囊顯示正在跑的項目與時間；跑完後 Claude Code 會自己接著處理，最後的回覆就是工作的報告。
- 選擇工作資料夾時，最近使用的資料夾集中在一張卡片裡，並多了「取消」按鈕。
- 選擇模型畫面的推理強度旁直接顯示目前的程度；「快速模式」改成開關。
- 沒有 bot 的 thread 若使用 Codync 為它建立的資料夾，會顯示為「專屬資料夾」而不是 ID，依資料夾分組時也集中在同一組。
- 依 bot 分組時，所有電腦上沒有 bot 的 thread 集中在同一個「No bot」群組。
- 打字時收到新的回覆或工作列，訊息不會再和輸入框重疊。
- 擴充套件多了「登入設定」分頁，列出每個代理的登入設定檔。
- 在手機上登入代理時，終端機下方多了「複製連結」和「貼上」；離開 app 再回來，登入畫面的文字也不會消失。
- 在 bot 的聊天輸入 `/side` 加上問題，可在它忙時問目前進度，回答以備註顯示（Claude Code 的 bot）。
- 安裝代理時可以關掉畫面，會在電腦上繼續安裝；安裝畫面更清楚，失敗可以重試。
- Thread 綁定的 GitHub PR 會顯示在上方，點一下就打開。
- Routine 的設定畫面改成三組卡片，重複頻率和星期直接點選，下方一句話顯示何時執行和下次執行；逾時改成選單。
- 在 thread 裡，Claude Code 在背景執行的指令、workflow 和監看會顯示在輸入框上方的膠囊：「背景 ·」加上正在跑的項目（例如 workflow 的名稱和目前步驟）與時間。背景工作跑完前，這個工作會一直保持進行中，跑完後 Claude Code 會自己接著處理，最後的回覆就是工作的報告。
- 選擇工作資料夾時，最近使用的資料夾集中在一張卡片裡，「使用此資料夾」旁邊多了「取消」按鈕。
- 沒有 bot 的 thread 若使用 Codync 為它建立的資料夾，現在會顯示為「專屬資料夾」而不是一串 ID；在 Threads 依資料夾分組時，這些 thread 都會集中在同一個「專屬資料夾」群組。
- 很長的訊息現在顯示成簡短的佔位提示，不再整則載入，因此大型對話不會用盡 App 的記憶體；點一下就能開啟這則訊息的前段內容，完整內容仍保留在裝置上。

### en-US
- New thread picks a folder and model; switch a thread's model in its chat.
- A thread's background work shows in a capsule above the message box.
- The folder picker keeps recent folders in one card, with Cancel.
- Model picker: Effort shows its level; Fast mode is a switch.
- A bot-less thread in a folder Codync made shows Own folder, not an ID.
- Bot-less threads from every computer share one No bot group.
- Replies no longer overlap the message box.
- Extensions has Login profiles; agent sign-in has Copy link and Paste.
- `/side` asks a busy Claude Code bot about its progress.
- Agent installs go on with their screen closed.
- A thread's GitHub pull request shows at the top; tap to open it.
- A routine's editor is now three groups; tap how often it repeats and the weekday, and a sentence under them says when it runs and the next run. The timeout is a menu.
- In a thread, what Claude Code runs in the background (a command, a workflow, a monitor) shows in a capsule above the message box: Background · what runs, such as the workflow's name and its current step, with the time. The task stays in progress until that work finishes; then Claude Code picks it up by itself, and its last reply is the task's report.
- The workspace folder picker groups your recent folders in one card and has a Cancel button beside Use this folder.
- A thread without a bot that works in the folder Codync made for it now shows Own folder instead of an ID, and grouped by folder, all such threads sit together in one Own folder group.
- Very long messages now show as a short placeholder instead of loading in full, so big conversations can't use up the app's memory; tap one to open the start of the message. The full text stays saved.
