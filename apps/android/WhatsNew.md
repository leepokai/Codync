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
- 已暫停的 Bot 收到訊息時會告知對方它已暫停；在你恢復它之前，它不會回答任何訊息，也不會消耗任何用量。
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

### en-US
- New thread picks a folder and model; switch a thread's model in its chat.
- A paused bot now tells you it is paused when you message it; it answers nothing and spends nothing until it is resumed.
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
