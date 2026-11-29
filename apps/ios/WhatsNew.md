<!--
App Store "What's New" for the iPhone app. Write it in the change that bumps the version:
a `## <version>` section with one `### <locale>` per App Store language (zh-Hant, en-US),
listing what iPhone users notice, without emoji (the App Store rejects them; asc-submit.py drops
any left). tools/asc-submit.py reads the released version's section;
a version without one gets a generic "Bug fixes and improvements" line. Delete old sections.
-->

## 2.55.0
### zh-Hant
- 在 thread 裡，Claude Code 在背景執行的指令、workflow 和監看會顯示在輸入框上方的膠囊：「背景 ·」加上正在跑的項目（例如 workflow 的名稱和目前步驟）與時間。背景工作跑完前，這個工作會一直保持進行中，跑完後 Claude Code 會自己接著處理，最後的回覆就是工作的報告。
- 選擇工作資料夾的畫面改成 iOS 原生樣式：電腦和最近使用的資料夾在可搜尋的清單裡，「取消」和「使用此資料夾」在上方，瀏覽時每個資料夾各自開成一頁。
- 沒有 bot 的 thread 若使用 Codync 為它建立的資料夾，現在會顯示為「專屬資料夾」而不是一串 ID；在 Threads 依資料夾分組時，這些 thread 都會集中在同一個「專屬資料夾」群組。
- 聊天裡已處理的工具請求，若不屬於讀取、編輯、搜尋等類別，現在和電腦版一樣顯示終端機圖示，不再是扳手和螺絲起子。
- 複製的圖片可以直接貼進輸入框：長按輸入框選「貼上」（或用鍵盤按 ⌘V），圖片會成為附件，跟「+」選單裡的「貼上」一樣；文字照常貼成文字。
- 在 bot 的聊天裡輸入 `/side` 加上問題，就能在 bot 還在忙的時候順便問它目前的進度：回答以備註形式出現在聊天中，不會打斷 bot，也不會進入它的記憶（需使用 Claude Code 的 bot）。

### en-US
- In a thread, what Claude Code runs in the background (a command, a workflow, a monitor) shows in a capsule above the message box: Background · what runs, such as the workflow's name and its current step, with the time. The task stays in progress until that work finishes; then Claude Code picks it up by itself, and its last reply is the task's report.
- Choosing a workspace folder looks and feels like iOS: the computer and your recent folders in a searchable list, Cancel and Use this folder at the top, and each folder opening as its own page when you browse.
- A thread without a bot that works in the folder Codync made for it now shows Own folder instead of an ID, and grouped by folder, all such threads sit together in one Own folder group.
- A settled tool request of no known kind (read, edit, search…) in the chat now shows the terminal symbol, as on the desktop, instead of a wrench and screwdriver.
- Paste a copied picture straight into the message box: touch and hold it and choose Paste (or press Cmd+V on a keyboard), and the picture becomes an attachment, as Paste in the + menu does; text still pastes as text.
- Type `/side` and a question in a bot's chat to ask about its progress while it's still busy: the answer appears as a note in the chat, without interrupting the bot or entering its memory (bots on Claude Code).
