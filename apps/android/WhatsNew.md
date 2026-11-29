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
- 在 thread 裡，Claude Code 在背景執行的指令、workflow 和監看會顯示在輸入框上方的膠囊：「背景 ·」加上正在跑的項目（例如 workflow 的名稱和目前步驟）與時間。背景工作跑完前，這個工作會一直保持進行中，跑完後 Claude Code 會自己接著處理，最後的回覆就是工作的報告。
- 選擇工作資料夾時，最近使用的資料夾集中在一張卡片裡，「使用此資料夾」旁邊多了「取消」按鈕。
- 沒有 bot 的 thread 若使用 Codync 為它建立的資料夾，現在會顯示為「專屬資料夾」而不是一串 ID；在 Threads 依資料夾分組時，這些 thread 都會集中在同一個「專屬資料夾」群組。
- 在輸入框有草稿或正在打字時收到新的回覆或工作列，訊息會從輸入框上緣平順地往上推，不會再有一瞬間和輸入框重疊。

### en-US
- Background work in a thread (a command, workflow or monitor) shows in a capsule above the message box with what runs and the time; the task stays in progress until it ends, then Claude Code replies with its report.
- The folder picker groups recent folders in one card and has a Cancel button.
- A thread without a bot in a folder Codync made for it shows Own folder, not an ID, also when grouped.
- New replies and working lines no longer overlap the message box while you type.
