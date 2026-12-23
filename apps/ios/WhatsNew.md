<!--
App Store "What's New" for the iPhone app. Write it in the change that bumps the version:
a `## <version>` section with one `### <locale>` per App Store language (zh-Hant, en-US),
listing what iPhone users notice, without emoji (the App Store rejects them; asc-submit.py drops
any left). tools/asc-submit.py reads the released version's section;
a version without one gets a generic "Bug fixes and improvements" line. Delete old sections.
-->

## 2.65.0
### zh-Hant
- 只收到符合通知等級的提醒，其他更新仍可在 App 內查看。
- 對話依序顯示派工、補充和原始回報。入口標明對方的任務名稱。每輪結束時有一張結論卡，標題就是這次談的主題，下面寫明交給誰，以及哪些僅保留紀錄；太長會先收起來。
- 移除「完整對話」頁，以及長按訊息選單裡的「顯示它做了什麼」。想看 Bot 做了哪些步驟，請到「設定」的「對話」打開「顯示思考細節」，在它工作時點一下狀態那行就會展開。
- 切換或備援到其他代理時，權限選單會顯示目前代理的模式。
- 對話裡每則訊息直接寫出是哪個 thread 說的，頁面上方也列出雙方的名稱，都用所屬 Bot 的頭像。
- 打開 Bot 之間的對話，就能依序查看雙方訊息、時間與來源，每輪結束時也能看到各自向誰回報了什麼。
- 聊天裡的備援切換會顯示雙方圖示、名稱和原因。用量達上限時也會顯示重置時間。切換提示太長時會自動換行。
- Bot 設定新增「沙盒」（Beta，預設關閉）：打開「Codync 沙盒」後，Bot 只能改自己的資料夾、專案和你加的資料夾，憑證和 Codync 的資料都看不到，完整存取的 Bot 也一樣；還能限制網路，選「允許清單」後，Bot 要連清單外的網域時會跳出卡片問你。起不來時會停下並說明原因。外部 App 在 Bot 上開的 thread 仍預設在沙盒裡執行，現在可以在同一頁關掉。
- Bot 可以在你的其他電腦上工作：在 Bot 詳細資料的「電腦」頁，「其他電腦」列出同一網路裡的每台電腦，打開開關並選好資料夾，再決定要給「檔案」、「Shell」或「使用電腦」。要求的權限要先在那台電腦上按「允許」才生效，等待時會顯示「等待 vps 上的允許」；Bot 正在那台電腦上執行的指令也會列出，可以直接停止。
- 給了「Shell」的電腦下方多了「沙盒」開關，預設開啟：Bot 在那台電腦上的指令只能改你選的資料夾，憑證和 Codync 的資料都看不到。關掉要先在那台電腦上按「允許」，而且關掉後它的指令碰得到那台電腦上的一切；重新打開會立即生效，並停掉沒有沙盒的指令。
- 其他電腦的 Bot 要求使用這台電腦時，這台電腦主助理的聊天裡會出現卡片，說明它要做什麼，按「允許」前會再確認一次，也可以「拒絕」。
- 開新 thread 時，資料夾選擇器上方多了電腦列：可以選 Bot 能使用的其他電腦，挑那台電腦上的資料夾讓 thread 在那裡工作；thread 會以「電腦:路徑」標示所在位置。
- 在另一台電腦上執行的工具會在名稱旁標出電腦名稱；另一台電腦的 Bot 正在使用這台電腦的螢幕時，畫面上會寫出是誰，例如「lead on laptop」。
- 推播的預設等級改成「Important」：Bot 在聊天和群組裡回你、替你做完的工作回報，以及需要你處理的事會響；thread 的回覆改成安靜送達。原本是「All」的電腦也會變成「Important」，想要每則都響，請在「管理電腦」重新選「All」。
- Cursor 在還沒信任過的資料夾裡不肯啟動時，聊天裡會跳出卡片問你要不要讓 Cursor 信任這個資料夾；按「信任」才會用 Cursor 官方的 --trust 重新啟動並重送訊息，之後同一個資料夾不會再問。按「暫時不要」則 Bot 停下並說明原因，下一則訊息會再問一次。
- Bot 還在忙時回答選項卡，Claude、Codex 和 omp 會馬上讀到；其他代理會在卡片上說明這一輪結束後讀到，也可以按「立即送出」。按下的選項不再像一則排隊中的訊息。
- 「網路」頁的「誰能在這裡做什麼」現在也列出預設規則，例如任何 App、任何電腦，以及你自己的 thread 和 Bot 之間；改過的會寫出原本的預設。在電腦上更改。
- 訊息框的「+」選單新增「相機」：直接在訊息框打開相機拍照，照片會像從相簿選的一樣附加到訊息裡；「…」可以切換前後鏡頭和閃光燈。
- 聊天和 thread 的模型標籤改寫模型名稱和推理強度，例如「Opus · High」。
- 模型面板頂端的「切換回去」列和下方選中的模型之間留出間距，寬度也對齊了。
- 沒送出的訊息下方改成「傳送失敗 · 再試一次」，點「再試一次」就重送；要刪除時長按那則訊息，選「刪除」。
- 兩個 Bot 的對話會標明是哪個 thread 問的，點了就打開。
- Bot 之間、Bot 和 thread、thread 之間的往來，聊天和 thread 裡都統一成一顆膠囊，thread 收到的回覆也是：寫明對方是誰、目前進度，權限受限（Auto 或 Ask）時也會標出；談完後固定一行，寫出談了什麼和結果，點了就打開對話，直接看到那次的結論。
- 模型非常多的 agent（例如 Devin）現在也能載入模型清單，不會再等到逾時；來不及讀到設定的模型仍然可以選。
- 用 Gemini 做語音輸入或朗讀時，回答較慢不會再於 15 秒就失敗；OpenAI 或 Gemini 忙線時會自動再試。
- Bot 的記憶不再誤擋提到密碼或 API key 的一般句子，只擋真正的密鑰、token 和密碼值；記憶或筆記超過建議大小時照樣存下，只提醒你整理。筆記沒有描述時也會提醒。
- 在中文、日文或表情符號後面輸入「/」或按 Return，訊息框不會再閃退。
- 在輸入框刪掉 / 指令時，不會再留下半截名稱。
- 在手機上安裝或登入 agent 時，終端機連線斷了不會再幾秒就放棄，會一直重新連上，直到電腦連得上卻持續失敗約 30 秒。
- 在很長的聊天裡打開或收起鍵盤時，App 不會再閃退或卡住。
- App 在背景儲存聊天時不會再被系統關掉；在另一台裝置改了備用 agent 後，刪除或拖曳排序不會再閃退。
- 選 agent 的清單只列出有登入的 agent；沒裝也沒登入的不再出現，到「擴充套件」登入或加上 API key 就會列出。
- 「限制」裡的「限制 bot 之間的來回次數」改成「限制對話來回次數」（預設關閉），涵蓋 bot 之間、bot 和 thread、thread 之間，以及和其他電腦的對話；「限制 thread 之間的訊息」已移除。
- 「管理電腦」現在分開列出「使用電腦」和「遠端螢幕」，各自寫明就緒、部分可用或無法使用，以及原因，例如缺哪個套件、系統太舊，或每次重開後要再核准。
- 在「管理電腦」更新 Mac 或 Linux 電腦時，不用再等正在工作的 Bot：它們會接著工作；只有重新啟動會打斷的工作才要等，並會寫出是哪個 Bot 或 thread。
- Linux 的 GNOME 和 KDE 上，關掉「遠端螢幕」不再讓 Bot 停下；更新時如果「遠端螢幕」是關的，Codync 會先關掉那些 Bot 的「使用電腦」並在聊天裡告訴你，要用再打開。
- Linux 的 GNOME 上，螢幕有縮放時點擊會落在正確的位置；電腦重新啟動 Codync 後，桌面記得核准的話會自己恢復分享。
- 有好幾個 provider 的 agent（例如 OpenCode），模型清單會依 provider 分組，名稱不再被擠掉；搜尋 provider 名稱也找得到它的模型。
- 「摘要長對話」選單多了兩個開關：「閒置時壓縮」（預設開，建議）會在你離開時、快取過期前先用 agent 自己的指令（例如 Claude Code 的 /compact）摘要長對話，讓下一則訊息更省，選單上會寫出用的是哪個；「保持快取溫熱」（預設關，建議關）只出現在會自己送請求保溫快取的 agent（pi、oh-my-pi、OpenCode、Droid、Hermes、Devin）。你在 agent 自己設定裡設過的值會照用，顯示為「來自你的 agent 設定」。
- Routine 的 agent 沒登入或沒安裝時，不再每次排程都自動重試又推播：routine 會暫停並只通知一次，列表顯示「等待 Claude Code 登入」，登入或安裝好後自動恢復。
- 對話中的長訊息改在泡泡內淡出，「顯示更多」附箭頭，展開收合有動畫，展開後從開頭讀起。
- 電腦上的 Codync 早於 2.63.0 時，routine 的 thread 不再顯示按了一定失敗的「重新命名」。
- 雲端電腦超過 10 分鐘還沒升級完成時，不再一直轉圈顯示正在升級，會改說明沒有升級，並告訴你去哪裡回報。
- Bot 傳來的圖片，下載後在分享選單裡可以「儲存影像」存到照片，只存一張；GIF 會保留動畫。
- 對話膠囊只有在真的失敗時才會變紅顯示「失敗」：對方沒有要補充時會正常結束，被停止的對話改顯示「已停止」，繼續已完成的工作也不再因暫存 worktree 被清掉而誤變失敗。
### en-US
- Only alerts that match your notification level reach your phone. Other updates stay in the app.
- Conversations show assignments, follow-ups and original reports in order. Open them by thread name. Each round ends with a conclusion card titled with what it was about; under it, who it was for and which ones stay in history. A long one folds.
- The Full conversation page is gone, along with Show what it did in a message’s menu. To follow a bot’s steps, turn on Show thinking details in Settings, under Chat, then tap its status while it works.
- After a switch or fallback, the permissions menu shows the active agent’s mode.
- In a conversation, each message carries the title of the thread that wrote it, and both sides are named at the top, all under their bot’s avatar.
- Open a conversation to see who said what and when, followed by each side’s conclusion and who it was for.
- Chat shows both agents’ icons and names, why the bot switched and when usage resets. Long switch notices wrap to fit the screen.
- A bot's settings have a Sandbox (Beta, off by default): with Codync sandbox on, the bot can change only its own folder, its projects and the folders you add, and can't see your credentials or Codync's data, even with full access. You can limit its network too: on Allowlist, a card asks you when the bot wants a domain that isn't listed. If it can't start, the bot stops and says why. Threads outside apps start on a bot still run in a sandbox by default; you can now turn that off there.
- Bots can work on your other computers: in a bot's details, the Computer page lists Other computers in the same network. Turn one on, pick its folders, then choose Files, Shell or Use the computer. What a bot asks for takes effect once someone taps Allow on that computer, and until then the row reads "Waiting for Allow on vps"; the commands the bot runs there are listed, each with Stop.
- Under Shell, a Sandbox switch, on by default: the bot's commands on that computer can change only the folders you picked, and can't see your credentials or Codync's data. Turning it off waits for Allow on that computer and lets its commands reach everything there; turning it back on applies at once and stops the commands running without it.
- When another computer's bot asks to use this one, a card in this computer's lead bot chat says what it asks for; Allow asks you to confirm first, or tap Decline.
- Starting a thread, the folder picker has a row of computers above the folders: pick another computer the bot may use and one of its folders, and the thread works there; the thread shows where it works as computer:path.
- A tool that ran on another computer shows that computer beside its name, and when another computer's bot is using this computer's screen, the screen says who, such as "lead on laptop".
- Push notifications now default to Important: a bot's replies to you in its chat or a group, its report of work done for you and anything that needs you make a sound, and thread replies arrive silently. Computers set to All move to Important too; to hear everything, pick All again in Manage computers.
- When Cursor won't start in a folder it hasn't trusted, the chat asks whether Cursor may trust it. Trust starts Cursor again with its own --trust option and resends your message, and that folder isn't asked about again; Not now leaves the bot stopped and says why, and your next message asks again.
- Answer a choice card while the bot works: Claude, Codex and omp read it right away. With other agents the card says it is read once this turn ends, with Send now on it. The option you pressed no longer sits in the queue as a message.
- Network's "Who may do what here" now lists the defaults too, such as any app, any computer and between your own threads and bots, and says what a changed one came as. Change them on the computer.
- Camera in the message box's + menu: take a photo right in the box and it's attached like one from Photos; "…" switches between the front and back camera and sets the flash.
- The model chip in chats and threads now names the model and its effort, such as Opus · High.
- In the model panel, the Switch back row now sits apart from the model in use, at the same width as the list.
- A message that didn't send now reads "Failed to send · Try again": tap Try again to send it again, or touch and hold the message to delete it.
- A conversation between two bots names the thread that asked and opens it.
- Bots talking to each other, to their threads, and threads to each other now show as one capsule in chats and threads, the answers a thread gets included: who it is with, how it stands and, when they are held back, the level (Auto or Ask). Once done it is a single line with what it was about and how it ended; tap it to open the conversation right at that conclusion.
- Agents with a very long model list, such as Devin, now load it instead of timing out; a model whose settings couldn't be read in time can still be picked.
- Dictation and speech with Gemini no longer fail when an answer takes longer than 15 seconds, and a busy OpenAI or Gemini is asked again.
- Bot memory no longer turns away ordinary sentences that mention a password or an API key, only real keys, tokens and passwords. Memory or a note past its recommended size is still saved, with a reminder to tidy it, as is a note without a description.
- Typing / or pressing Return after Chinese, Japanese or emoji no longer crashes the message box.
- Deleting a / command from the message box no longer leaves part of its name behind.
- Installing or signing in to an agent from the phone no longer gives up a few seconds after its terminal drops: it reconnects until the computer has been reachable yet failing for about 30 seconds.
- Opening or closing the keyboard in a long chat no longer crashes or freezes the app.
- The app is no longer closed by the system while it saves your chats in the background, and removing or reordering fallbacks right after another device changed them no longer crashes.
- Agent lists show only agents with a login. To add another, sign in to it or give it an API key in Extensions.
- Limits' "Limit bot-to-bot rounds" is now "Limit conversation rounds" (off by default): it covers bots, their threads and your other computers. "Limit messages between threads" is gone.
- Manage computers now lists Computer use and Remote screen separately, each Ready, Partial or Not available, with the reason: a missing package, a system that's too old, or a desktop that asks for approval again after each restart.
- Updating a Mac or Linux computer from Manage computers no longer waits for bots that are working: they carry on. It waits only for work a restart would interrupt, and says which bot or thread that is.
- On Linux with GNOME or KDE, turning Remote screen off no longer stops bots. If it was off when you updated, Codync turned Use the computer off for those bots and said so in their chats; turn it on again for the ones that should work.
- On Linux with GNOME, taps land in the right place on a scaled display, and after Codync restarts the screen is shared again by itself where the desktop remembers your approval.
- Agents with several providers, such as OpenCode, list their models under each provider’s name, and searching for a provider finds its models.
- Two switches in the Summarize long chats menu: Compact while idle (on, recommended) summarizes a long chat with the agent's own command (such as Claude Code's /compact) before its cache expires while you're away, so your next message costs less, and the menu says which command runs; Keep the cache warm (off, recommended off) shows only for agents that send their own requests to keep the cache (pi, oh-my-pi, OpenCode, Droid, Hermes, Devin). A value you set in the agent's own settings is kept and shown as From your agent's settings.
- A routine whose agent isn't signed in or installed no longer retries and notifies you on every run: it pauses, tells you once, shows "Waiting for Claude Code sign-in" in the list, and runs again by itself once the agent works.
- Long messages in conversations now fade out inside their bubble, with Show more and a chevron that unfolds them smoothly, read from their start.
- Rename no longer shows on a routine's run when the computer runs a Codync older than 2.63.0, where it always failed.
- A cloud computer that hasn't finished updating after 10 minutes no longer shows as updating forever: the app says it didn't update and where to report it.
- A picture a bot sends can now be saved to Photos: download it and pick Save Image in the share sheet. It saves once, and a GIF stays animated.
- Conversation capsules now turn red with Failed only when something actually failed: a quiet pass ends normally, a stopped conversation reads Stopped instead of Failed, and resuming a finished task no longer fails if its worktree is being cleaned up.

## 2.64.3
### zh-Hant
- 備用 agent 不再限制最多 3 個，Bot 的設定和 Thread 設定裡都能加任意多個。
- 同一個登入可以再加一次，搭配還沒用過的模型；清單裡已用掉的模型會標示為無法選擇。
- thread 收到別的 thread 或外部 App 傳來的訊息時，會以引用顯示並寫明是誰傳的；那一輪因為對方權限較低而改用較嚴格的模式時也會寫出來。
- 你或外部 App 開的 thread 問了 Bot 的聊天，聊天裡會留一列「訊息來自」，點了就打開那個 thread。
- 除了計畫 thread，任何 thread 都能詢問這台電腦上你的其他 Bot，回覆會回到發問的那個 thread。
- Bot 換到另一個 agent 或登入後，舊的登入卡片和「需要你」標記會自動消失。
- 同一個 routine 連續的執行，不論相隔多久（例如一天兩次），都會合併成一行並顯示次數，例如「Routine · Check in (13)」，上方時間是最近一次執行的時間。
- 很多 Bot 同時處理很長的聊天時，電腦也會繼續回應訊息。
### en-US
- Add as many fallbacks as you like, for a bot and for its threads; the limit of 3 is gone.
- Add the same login again with a model it doesn't use yet; models already in the list can't be picked twice.
- A message from another thread or an outside app shows in a thread as a quote that says who sent it, and whether its turn ran in a stricter mode for it.
- When a thread you or an outside app started asks the bot's chat, the chat keeps a "Message from" line that opens the thread.
- Any thread but a plan thread can ask your other bots on this computer; the answer comes back to that thread.
- When a bot moves to another agent or login, its old sign-in card and "Needs you" badge go away.
- A routine's runs in a row now share one counted line however far apart they are (twice a day, say), such as "Routine · Check in (13)", under the time of its latest run.
- The computer keeps answering when many bots work on long chats at once.

## 2.64.0
### zh-Hant
- Bot 設定裡的備用 agent 改成按住整列拖曳排序，每列直接有垃圾桶可以刪除；「使用中」標記會跟著那個 agent 移動。
- Windows 11 上的計畫 thread 現在也由作業系統沙箱保持唯讀。計畫模式只在沙箱保得住 agent 的電腦和 agent 上提供（Mac、Windows 11、大部分 Linux；Hermes、Cline 等會把工作交給其他程式的 agent 不提供）：其他地方不再用 agent 的唯讀模式或複本代替，「計畫」選項會標示無法使用並說明原因。
- Artifact 頁面的內容現在會延伸到頂部標題列下方，往下捲時在標題列後面模糊淡出，跟聊天一樣；一打開時頁面最上方仍完整顯示在標題列下面。
### en-US
- Reorder a bot's fallbacks by touching and holding a row and dragging it; each row has its own trash button, and "In use" stays with its agent.
- On Windows 11, plan threads are now held read only by the OS sandbox too. Plan mode is offered only where the sandbox holds the agent (a Mac, Windows 11, most Linux computers; not for agents that hand work to other programs, such as Hermes and Cline): elsewhere it no longer falls back to the agent's read-only mode or a copy, and the Plan item shows it's unavailable and says why.
- An open artifact now runs under its title bar and blurs away behind it as you scroll, like the chat; when it opens, the top of the page still shows in full below the bar.

## 2.63.0
### zh-Hant
- 在 Mac 和 Linux 上，計畫 thread 改由作業系統沙箱保持唯讀：agent 照 Bot 自己的權限工作，仍無法更改你的檔案，Antigravity 的計畫 thread 也能存下計畫了。點「規劃中 · 唯讀」可以看到是什麼保持它唯讀；電腦無法使用沙箱時會說明原因。
- /side 問題改在作業系統沙箱裡、照 Bot 自己的權限模式回答：可以讀專案來回答，但不能改任何東西；要使用工具時會出現一般的權限卡片等你按，10 分鐘沒回答就停止。電腦或 agent 無法用沙箱時（例如 Windows、Hermes），/ 清單裡的 Side question 會說明原因。
- 例行任務的執行現在跟一般 thread 一樣：可以直接寫訊息給它、改名、換模型或權限。執行中寫的話會附在它的結果裡。
- Google Antigravity 新增 Turbo 權限：用 agy 官方的 --dangerously-skip-permissions 啟動，不再詢問。Codync 不再代 Antigravity 按「允許」：原本設成 Bypass permissions 的 bot 能用 Turbo 就改用 Turbo，不能用的改回 Antigravity 的預設模式，聊天裡會說明。
- Permissions 設成「問我」或「自動核准」的 Codex bot，現在照 Codex 自己的設定開始（例如 Default 或 Read-only），不再被 Codync 設成 Auto review；選了 Codex 模式或 Auto 的照舊。新增 Codex 的 Default 模式可選。Codex 問你的選擇題，以及使用 Codync 工具前的詢問，現在會出現成卡片等你回答，不再被自動略過。
- Artifact 頁面頂部的關閉和分享按鈕改用系統原生的玻璃按鈕，跟其他面板一致。
- 修正：以 / 指令或技能開頭的訊息，文字換行後會整段縮排在標籤右邊；現在換行會回到泡泡左邊。
- 修正：剛換掉機器人的 agent 時打開它的聊天，輸入框旁的模型選項有時會把舊的 agent 存回去。
- 修正：在機器人詳細資料往下捲很遠後切換分頁，頁面有時一片空白。
- 記憶頁直接顯示完整的 MEMORY.md，點一下就能編輯；筆記改用資料夾整理。Bot 會在對話之間自己把記憶分好主題、合併重複的內容。需要更新到這一版才能繼續使用。
- 每台電腦的推播通知可以選等級：關閉、全部、重要、只在要我處理時。沒在等的消息會靜靜送到通知中心。單一 Bot 也能在編輯頁指定自己的通知等級。
- 機器人問你問題時，不再多推一則「Task complete」。
- Linux 電腦用 X11 或 Sway 時，bot 不用開遠端畫面也能使用電腦（Ubuntu 22.04 也可以）。
- 主機重新啟動時，agent 正在等你回答的權限或問題卡片會在下方重新詢問，舊卡片標示「已在下方重新詢問」，不再留下無法回答的卡片。
- Bot 分享的 PDF 與文字檔，點一下就能直接在 App 裡看，不用先下載。
- 「同時幾個 thread」現在預設無上限，也可以改成指定數量（1–99），直接輸入數字；設定移到 Limits 第一列。
- 機器人問你的問題、要你登入或輸入密碼時，現在都會亮黃點、算進 App 圖示的數字，回答後才消失；密碼和連接器的要求 24 小時沒回會過期。修正電腦重啟後 plan 一直顯示「需要你」。
- 輸入框和訊息裡的指令標籤前面加上來源圖示（例如 Claude Code 的標誌），樣子和電腦版一致。
- 送出訊息時，泡泡往上移的動畫放慢一點、更順，不再像跳一下。
- 機器人之間的訊息現在是一個對話：從聊天裡的那一行點進去就能看，也能自己加入發言。需要更新到這一版才能繼續使用。
- 同一個機器人的 thread 可以直接互傳訊息，不必經過聊天；收到的訊息標示來自哪個 thread。Limits 新增「限制 thread 之間的訊息」。
- 同一個例行任務連續執行時，聊天裡只顯示一行並標上次數。
- 設定的「聊天」新增「顯示例行任務執行」：關閉後，例行任務每次執行留在聊天裡的那一行會隱藏，結果回覆和需要你處理的失敗仍會顯示。
- thread 的模型面板底部現在可以直接改權限模式、Fast 和摘要時機，跟聊天的一樣；開啟「Thread 設定」時改的是所有 thread 的設定，聊天不受影響。Thread 設定也有自己的權限模式、Fast 和摘要時機。
- 確認對話框（刪除、停止、登出、重新開始等）與錯誤提示改用 iPhone 系統的對話框；點對話框外面即可取消。
- Thread 頁面上，工作的分支或資料夾改到右上角「⋯」選單（取代「複製資料夾路徑」），點一下就複製路徑；輸入框那一列不再被擠掉。
- 在電腦或其他裝置刪掉一個機器人時，iPhone 上開著的那個聊天會回到列表，不再停在空白頁。
- 模型面板上方的備援提示縮成一行：被代替的登入用它的圖示表示，只寫原因與重置時間，旁邊直接「切回」，不再重複寫出 email。
- 在「連接器與技能」點一下已安裝的連接器，就能看到它的來源、登入方式、工具和最近的錯誤；金鑰被拒或登入結束時會顯示「重新連線」，不再看起來正常。
### en-US
- On a Mac and on Linux, plan threads are now held read only by the OS sandbox: the agent works with the bot's own permissions and still can't change your files, and Antigravity's plan threads save their plan again. Tap "Planning · read only" to see what holds it; where the computer can't run the sandbox, it says why.
- /side questions now run in the OS sandbox in the bot's own permission mode: they can read your project to answer but can't change anything. When the mode asks to use a tool, you get the usual approval card; one left unanswered for 10 minutes stops the question. Where the sandbox can't hold the agent (Windows, Hermes), the Side question entry in the / list says why.
- A routine's run is now a thread like any other: you can write to it, rename it, or change its model or permissions. What you write while it runs is quoted in its result.
- Google Antigravity gets Turbo: Codync starts agy with its own --dangerously-skip-permissions, so it doesn't ask. Codync no longer approves Antigravity's requests for it: bots set to Bypass permissions move to Turbo where it can run, else to Antigravity's Default mode, and the chat says so.
- Codex bots set to Ask me or Approve automatically now start in the mode Codex's own config gives them (such as Default or Read-only), not in an Auto review Codync picked; bots set to Auto or a Codex mode work as before. Codex's Default mode can now be picked. Questions Codex asks you, and its asks before using a Codync tool, now wait on a card for your answer instead of being skipped.
- The artifact viewer's Close and Share buttons are now the system glass buttons, like every other sheet.
- Fixed: opening a bot's chat right after its agent was changed could make the model chip save the old agent back.
- Fixed: a message starting with a / command or skill indented every wrapped line beside its tag; lines now wrap back to the bubble's left edge.
- Fixed: switching tabs in a bot's details after scrolling far down could leave the page blank.
- Memory now shows the whole MEMORY.md, one tap to edit, with notes in folders. Between chats the bot sorts it by topic and merges repeats itself. This version is required.
- Each computer's notifications now have a level: Off, All, Important or Only when needed. What you aren't waiting for arrives silently. Bots can have their own.
- A bot's question no longer also sends "Task complete".
- On Linux with X11 or Sway, bots can use the computer with remote screen off (Ubuntu 22.04 included).
- When the host restarts while the agent waits on your answer, its permission or question card is asked again below, and the old card reads "Asked again below" instead of being left unanswerable.
- Tap a PDF or text file a bot shared to read it in the app, without downloading it first.
- Threads at once is now unlimited by default, or any number from 1 to 99 typed in directly; the setting moved to the top of Limits.
- Questions, sign-ins and password requests from your bots now show the amber dot and count on the app icon until you answer them; password and connector requests expire after 24 hours. Fixed a plan staying on Needs you after your computer restarted.
- Commands in the message box and in your messages now show their source's icon, such as the Claude Code logo, as on the computer.
- A message you send now glides up a little more slowly instead of seeming to jump.
- Messages between bots are now a conversation: open it from its line in the chat, and join in yourself. This version is required to keep using Codync.
- Threads of one bot can now message each other directly, without going through the chat; each message says which thread sent it. Limits gets Limit messages between threads.
- A routine that runs again and again now takes one line in the chat, with a count.
- Settings › Chat has Show routine runs: turn it off to hide the line each routine run leaves in the chat. The run's reply and a failure that needs you still show.
- A thread's model panel now ends in the same controls as the chat's: change its permissions, Fast mode and when it's summarized right there. With Thread settings on, a change goes to all the bot's threads; the chat stays as it is. Thread settings get their own permissions, Fast mode and summarizing.
- Confirmations (delete, stop, sign out, start over and the like) and error notices now use the iPhone's system dialogs; tap outside one to cancel.
- On a thread's page, the branch or folder it works in moved to the ⋯ menu at the top right (in place of Copy folder path); tap it to copy the path. The message box's row no longer gets cut off.
- When a bot is deleted on your computer or another device, its chat open on the iPhone now goes back to the list instead of staying blank.
- The fallback note at the top of the model panel is now one line: the login it stands in for shows as its icon, with the reason, its reset time and Switch back, without repeating the email.
- Tap an installed connector in Connectors & skills to see where it came from, how it signs in, its tools and its last error. A connector whose key was refused or whose sign-in ended now shows Reconnect instead of looking fine.
## 2.60.0
### zh-Hant
- 計劃 thread 裡要你選擇的卡片，現在一律排在最下面，不會被 agent 後來寫的內容擠到上面。
- 登入設定頁（Claude Code、Codex）新增「MCP servers」卡：選一個登入，看它帶進來的帳號連接器和共用設定的連線狀態（已連線、需要驗證、失敗），唯讀。
- /side 側問不再限 Claude Code：能以唯讀方式執行的 agent 都能回答，不會改動任何東西；無法保持唯讀的 agent 會直接告訴你。

### en-US
- A plan thread's choice card is now always at the bottom, no longer pushed up by what the agent wrote after asking.
- Login profiles (Claude Code, Codex) gets an MCP servers card: pick a login to see the account connectors it brings and how the shared setup stands (connected, needs auth, failed), read only.
- /side side questions no longer need Claude Code: any agent that can be held read only answers, changing nothing; one that can't says so.

## 2.59.1
### zh-Hant
- 可以選豆包當 bot 的 agent：在電腦上安裝 Doubao CLI 2.38 以上並執行 `doubao login`（Apple 晶片的 Mac、64 位元 Windows 與 Linux）。
- 設定 › 外觀新增「智慧體頭像」：「圖示加角標」（預設）保留你選的圖示、角落標出 agent；「只顯示原圖」讓 bot 列表每個 bot 都顯示它的 agent 圖。
- Bot 用工具時不再顯示 mcp__… 這種原始名稱：每個工具呼叫都寫成一句話（例如「開 task：修好登入」「GitHub · Create pull request」），配上它處理的功能的 icon，其他服務的工具顯示該服務的 logo。點開可以看它收到的參數，金鑰和密碼會遮住。批准卡和通知也用同一句話。
- 修正聊天訊息中緊接中文標點或結束標記前帶空白的粗體文字顯示成星號；程式碼、連結與跳脫字元保持原樣。
- Bot 回覆中指向電腦上檔案（或網頁、email 以外位址）的連結，現在顯示為一般文字，不再是點了沒反應的底線連結。
- 開啟「使用電腦」或「管理團隊」的 bot，例行任務和其他 bot 的請求現在也交給 thread 去做，不再佔用聊天：你可以一邊和它聊，它一邊跑例行任務。
- Bot 或 thread 請你做選擇（選擇卡片），或 thread 問 bot 問題時，不再停下來等答案：問完就繼續做別的事。卡片會一直開著直到你回答（不再四分半鐘後過期），你的選擇會成為下一則訊息送回去；thread 會等你的選擇再接著做。
- Bot 在群組裡就是它的另一個聊天：工具和規則都跟它自己的聊天一樣。群組討論出結論後，成員 bot 可以直接開工，在群組貼出「已開始：…」（點一下打開那個 thread）；做完後報告回到群組，由 bot 自己跟大家說結果，它 @ 到的 bot 會接著回一次。在群組設的跟進，時間到也回到群組。群組定下的事（決定、分工、偏好），bot 會記進自己的記憶。這項工作也列在 bot 自己的工作裡，標示「從群組開始」。Bot 在群組裡分享的檔案和製作的 artifact 也直接貼在群組裡，artifact 同時收進它的「資料庫」。
- 手機和電腦之間的端對端加密（連線、離線時排隊的訊息、通知內容）改用後量子的 X-Wing 金鑰交換：現在錄下的流量，日後也無法被量子電腦解開。電腦需要 Codync 2.58.1 以上，較舊的電腦會顯示「更新電腦上的 Codync」；已配對的電腦不必重新配對。
- 新的「計劃 thread」：在 bot 的聊天打 /plan 加主題（或從 + 選單選「計劃」），bot 會在另一個 thread 裡跟你一起把計劃想清楚：它只讀不改你的檔案，計劃存在 Codync 裡，thread 頂端的按鈕可以看每個版本。計劃好了它會問你要不要開始，只有你按「開始工作」才會開一個照計劃做事的 thread；在計劃 thread 打 /start 也可以直接開始。開始工作前，計劃一直留在 Thread 列表它那一組的最上方，不會被移到「完成」。
- 在聊天裡只送出 /new 就會開始新的 session（不載入之前的對話），和 bot 選單的「新會話」相同、不用再確認。聊天裡會出現一條「新會話」分隔線：上面的訊息都還在，但 agent 不會再讀到。
- 進行中的 thread 會說明它在等什麼：「在背景執行」（等 build、CI）、「需要你」、「等待對話回覆」、「等待重新傳送」或「正在寫報告」。在背景跑的工作再久也不會被當成卡住或閒置停掉；thread 沒事做又還沒交報告時，Codync 會立刻請它交報告，15 分鐘內沒交就標為失敗。
- 備援現在可以選同一個 agent、同一個帳號的另一個模型（例如 Claude Code 的 Opus 用完後改用同帳號的 Sonnet），適合按模型分開計算用量的方案：在備援列的 agent 選單選 bot 自己的 agent，再挑另一個模型。換模型時對話接在同一個 session 裡繼續；帳號本身登出或用量用完時，會直接跳到下一個帳號或 agent。
- 在訊息開頭打 agent 自己的技能（例如 /ego-browser），不管是選的、打完整的或貼上的，現在也會變成輸入框裡的膠囊，送出的訊息也以技能標籤開頭；它仍照你打的交給 agent 執行。
- 「刪除舊的 thread」現在預設為「30 天後」：沒有自己選過的電腦，最後結束超過 30 天的 thread 會在更新後刪除（電腦啟動時和每日清理時）。之前選過「永久保留」的電腦也算沒選過；想全部留著，請到「電腦」裡把「刪除舊的 thread」再改成「永久保留」。
- 核准卡片的每個選項現在一律顯示 agent 自己的文字（例如「Always allow `create_issue`」），因為只有它說得出真正的範圍；回答後收合的那一行也顯示你選的那個選項。agent 沒給文字時才用「允許一次」、「始終允許」等通用說法。
- 網路（讓不同電腦上的 bot 互相傳訊）正式推出，不再標示「測試版」。
- 送出的訊息每次都會從輸入框上緣浮現，不再有時直接跳出來；往上捲著時送出也會回到最新訊息。
- Bot 之間來回交辦、或依報告接著加工作，不再於你不在時連續 8 步就停下，整晚的工作可以一路做完。想在用量快用完時停下，可在 bot 設定新的「限制」區塊打開「接近用量上限時暫停 bot 之間的工作」（預設關閉）：交辦或被交辦的 bot 所用的 agent 用量超過你設的比例（預設 90%）時，聊天會出現提示和「繼續」按鈕。
- Bot 詳細資料的「Thread」現在也列出不佔名額的 thread：你自己開的 thread、外部 app 開的 thread，以及 bot 正在群組裡回覆的群組聊天，放在佔名額的 thread 下方另一張虛線外框的卡片，不算進「同時執行的 thread」；每一列右邊的 ⓘ 說明這是什麼意思，點一下那一列就打開那個 thread 或群組。
- Bot 設定新增「限制」區塊，收進 Codync 所有自動的剎車，每一個都是開關、預設關閉，打開後可調數值：「接近用量上限」一組（放慢、暫停 bot 之間的工作、暫停背景工作，比例 50% 到 95%），「不經過你的工作」一組（等待中的請求、任務、跟進、例行任務執行、它建立的 bot 與例行任務、看門狗喚醒間隔）。群組設定也有「限制」（輪數、回覆數），「網路」有「限制工作階段喚醒」。
- 遠端螢幕和語音通話的 WebRTC 連線改用後量子加密（DTLS 1.3 + X25519MLKEM768），今天被錄下的畫面和通話內容，未來的量子電腦也解不開。
- 在聊天裡點螢幕頂端（狀態列或聊天標題附近）不再會一路跳回最早的訊息，畫面會停在你正在看的地方。
- 記憶的「整理」（dreaming）失敗時不再無聲無息：Dreams（夢境）分頁會顯示「整理記憶失敗」、時間、連續失敗次數和 agent 的錯誤訊息，直到下一次成功為止。Claude Code 透過 settings.json 的 env 設定 gateway 的使用者，整理、自動命名和通話標題現在也會走那個 gateway。
- 需要你處理的 thread（等核准、選擇、登入，或等用量上限重置後重新傳送）在 bot 詳細資料裡點下去，現在會打開那個 thread，卡片就在裡面；之前等用量重置的 thread 點了沒反應。
- 所有 / 指令現在都以膠囊顯示，圖示說明指令來自哪裡（Codync 技能、外掛、MCP 伺服器；agent 自己的指令和技能顯示該 coding agent 的 logo，例如 Claude Code）；指令清單和送出的訊息用同一個圖示。/plan、/side 和 agent 的指令（例如 /compact）開頭的訊息也會以膠囊開頭。/fast 已從指令清單移除，快速模式請在模型面板或 bot 設定裡切換。
- 聊天裡還沒送出的訊息現在連附加的圖片和檔案也會一起暫存：切到別的聊天或重開 app 後，草稿會帶著它們回來。
- 打開 app 時，Threads 列表會照上次的順序顯示，不再於連上電腦後重新排列：手機會記住「顯示 bot thread 的狀態」和已載入的較舊 thread。
- 連不上的電腦，在 Bot 列表的電腦標題上多了「重新連線」按鈕（圓形箭頭）：點一下立刻重試，重試中會顯示轉圈，失敗就回到按鈕；Codync 仍會在背景自動重連。
- 選 agent 和模型的清單捲動時，上下邊緣的淡出更柔和、更長，不再有一條明顯的切線。
- Agent 的 logo 在每個地方都用該 agent 自己的官方顏色（Claude Code 的橘色、Gemini 的漸層、MiniMax、Junie、CodeBuddy、Poolside 等）；Codex、Cursor、Copilot 這類黑色 logo 在深色模式下改為白色。用量的「原始圖示」和小工具也一樣。
- 從 bot 的聊天按返回時，底部的分頁列會跟著 Bot 列表一起滑回來，不再等返回動畫結束後才出現。
- Bot 的記憶現在像 Claude Code 一樣記工作：你糾正或確認過的做法會記成 feedback 筆記（規則、原因、怎麼套用），做出的決定和遇到的問題與解法記進專案筆記；筆記依工作主題分資料夾（每個專案或每類任務一個，例如求職申請、旅遊規劃），連派出去的 thread 也會看到筆記清單、把學到的解法記下來；同時照樣記得關於你的事。筆記不再有 20 則的上限，也不會被自動封存或刪除；筆記太多時，bot 開場只看每個資料夾的數量和最近改過的幾則，其餘需要時再查。記憶整理（dreaming）改成閒置 20 分鐘或累積 15 則訊息才跑；agent 沒登入或沒安裝時不再一直重試，等 bot 下次成功回覆後再試。
- 關於你個人的事（是誰、身邊的人、健康、偏好）現在只記在所有 bot 共用的「關於你」，由「關於你」分頁統一管理；每個 bot 自己的記憶只記工作：怎麼做事、決定和專案。「關於你」最上面多了「記住關於你的事」開關（每個 bot 各自設定，預設開）：關掉後 bot 和 dreaming 只記工作，不記你個人的事，只用 agent 自己的記憶時也一樣。Agent 自己的記憶開著時（例如 Claude Code），還可以關掉「Codync 的記憶」，只用 agent 自己的；已記下的內容會保留。兩種記憶同時開啟前會先提醒：同一件事可能記兩遍、兩份可能互相矛盾、都會佔用上下文，在 Codync 改的也不會同步過去；兩者都開著時開關下方也會說明。「夢境」區可以選它用的 agent：跟這個 bot 相同（預設，bot 換 agent 時跟著換），或指定一個 agent、帳號和模型（例如 Claude 的 bot 固定用 Codex 的小模型整理記憶）；跟著 bot 時可選模型：跟 bot 相同、最便宜（預設，Claude Code 是 Haiku）或依 agent 各指定一個。bot 換 agent 時這些設定都不會被重設。另外可選閒置多久後執行（預設 20 分鐘）和每次處理幾則（預設 15 則）。
- 記憶現在可以在 app 裡直接改：MEMORY.md 每一行右邊的 ⋯ 可以編輯、刪除、看它從哪則訊息學來，或移到一則筆記裡；筆記可以新增、改名、刪除、改說明和內容，也能還原成之前的版本。你在 app 刪掉的內容就是忘記：bot、整理（dreaming）和例行任務都不會再寫回來；你改過的行，只有你之後說了更新的話，整理才會再改它。密碼、金鑰和偽裝成指令的文字仍會被擋下，超過容量只提醒不擋。
- 記憶頁新增「從 Claude Code 匯入」：列出 Claude Code 為這個 bot 的資料夾和專案記下的筆記，依類型分組勾選，匯入成 Codync 的筆記（關於你的、feedback、reference、專案各放到對的資料夾），一樣經過安全檢查；已匯入過的會標示出來。
- 在 thread（計劃 thread 也一樣）裡送出的技能或指令（例如 /ego-browser），現在和聊天一樣顯示成膠囊；thread 的輸入框打 / 也會列出 bot 的技能和 agent 的指令。
- Thread 的選擇卡片在等你時，可以直接在聊天裡告訴 bot 你的答案（例如「照建議」「1 照建議，2 改成…」）或請它代答：bot 會替你回答那張卡片，thread 在原本的 session 繼續做，卡片顯示你的選擇並標示「已代你回答」。只有你的訊息這樣說時它才會代答，核准和登入卡片仍要你自己按。
- Codync Cloud 新增 E2B 供應商。每個供應商的「新雲端電腦」的命名步驟會列出你帳號裡已有的機器，按 + 就照原樣加進 Codync；上面已有的 Codync 會把 bot 搬過來。這樣加入的電腦刪除時只會移出 Codync，機器留在你的供應商帳號。
- Thread 列表中，每個 bot 底下的「Plans」標題現在可以點一下收起或展開，狀態會記在這台裝置上。
- 排隊中的訊息每列多了「編輯」（鉛筆）：把它撤回輸入框，連同附件和引用，改完再送出，會重新排到最後。輸入框已有的字會接在後面；如果 bot 剛好已經拿走，會告訴你來不及撤回。需要電腦上的 Codync 2.59.1 以上。
- 登入 agent 的終端畫面完成時，左下角不再顯示綠色的「已完成」，只留「完成」按鈕；出錯時仍會顯示錯誤。
- 「壓縮對話」不再只限 Claude Code 和 Codex：其他會回報對話用量的 agent（例如 OpenCode、Qwen Code、Copilot CLI、Gemini CLI）在第一次回覆後也有這個設定，Codync 用它自己的壓縮指令（/compact 或 /compress）；沒有這種指令的 agent 會改出「開始新對話」的卡片。改用備援 agent 時，模型面板會照常顯示 bot 的許可權、快速模式和壓縮對話（只顯示、不能在這裡改），並註明要到設定裡改。

### en-US
- Doubao can be a bot's agent: install Doubao CLI 2.38+ on the computer and run `doubao login`.
- Settings › Appearance › Agent portrait: keep your icon with the agent's badge, or show each bot as its agent's picture.
- Tool calls no longer show raw names like mcp__…: each reads as what it does ("Add task: Fix login", "GitHub · Create pull request") with the icon of what it acts on, and another service's tool shows that service's logo. Open one to see what it was given, with keys and passwords hidden. Approval cards and notifications use the same words.
- Fixed bold text showing literal asterisks around Chinese punctuation or spaces before the closing marker in chat replies, while preserving code, links and escaped characters.
- Links in bot replies that point to a file on the computer (or any address other than a web page or email) now show as plain text instead of an underlined link that did nothing when tapped.
- Bots with Use the computer or Manage the team on now hand routine runs and other bots' requests to threads too, so their chat stays free while a routine runs.
- A bot or thread that asks you to choose (a choice card), or a thread that asks its bot a question, no longer sits waiting for the answer: it asks and moves on. The card stays open until you answer (it no longer expires after four and a half minutes), and your choice reaches it as your next message; a thread waits for your choice, then goes on with it.
- A bot in a group is another chat of the bot's, with the same tools and rules as its own chat. Once the group settles on something, a member can start the work and posts Started: … there (tap it to open the thread); when it's done, the report comes back to the group and the bot tells everyone how it went, and the bots it @-mentions answer once. A follow-up set in a group comes back there too, and the bot keeps what the group decides (decisions, who does what, preferences) in its memory. The task is listed in the bot's own work, marked From group. Files and artifacts a bot shares in a group now appear right in the group, and its artifacts are in its Library too.
- End-to-end encryption between your phone and your computers (the connection, messages waiting for an offline computer, notification text) now uses post-quantum X-Wing key exchange, so traffic recorded today can't be opened later by a quantum computer. Computers need Codync 2.58.1 or newer; an older one shows Update Codync on it. Paired computers don't need pairing again.
- New plan threads: type /plan and a topic in a bot's chat (or pick Plan from the + menu), and the bot plans the work with you in a thread of its own. It only reads, never changes your files, and keeps the plan in Codync: the button at the top of the thread shows every version. When the plan is ready it asks whether to start, and only your Start working opens a thread that carries it out; /start in the plan thread starts it too. Until work starts, a plan stays at the top of its group in Threads and never moves to Done.
- Send /new alone in a chat to start a new session without the earlier conversation, the same as New session in the bot's menu but with no confirm. The chat shows a New session divider: the messages above it stay, but the agent no longer reads them.
- A working thread now says what it is waiting on: In the background (a build or CI), Needs you, Waiting for the chat's answer, Waiting to resend, or Writing its report. Work running in the background is never taken for stuck or idle, however long it runs; a thread with nothing left to do and no report yet is asked for it right away, and fails if none comes within 15 minutes.
- A fallback can now be the same agent and account on another model (Claude Code on Sonnet after Opus runs out, on the same account), for plans that count each model's usage apart: in a fallback row, pick the bot's own agent, then another model. The conversation carries on in the same session on the new model; when the account itself is signed out or out of usage, the bot goes straight to the next account or agent.
- An agent's own skill at the start of a message (such as /ego-browser), picked, typed in full or pasted, now shows as a capsule in the box too, and the sent message leads with its chip; it still goes to the agent as typed.
- Delete old threads now defaults to After 30 days: on a computer where you never picked a choice, threads that last finished more than 30 days ago are deleted after the update (when the computer starts and in its daily cleanup). A computer set to Keep forever before this version counts as never picked: to keep them all, set Delete old threads to Keep forever again under that computer in Computers.
- Each answer on an approval card now reads as the agent words it (such as Always allow `create_issue`), since only its words say what it covers, and an answered card shows the answer you picked. Codync's own words (Allow once, Always allow…) show only when the agent gives none.
- Network, which lets bots on your different computers message each other, is out of beta.
- A message you send now always rises in from the top of the message box instead of sometimes just appearing, and sending while scrolled up brings the chat back down to it.
- Bots handing work to each other, or adding the next task from a report, no longer stop after 8 steps in a row without you, so a night's work can run to the end. To have them stop near the usage limit, turn on Pause bot-to-bot work near usage limit in the bot settings' new Limits section (off by default): once the agent of a bot handing work on, or being asked, has used more than the percent you set (90% unless you change it), the chat shows a note with a Continue button.
- A bot's Threads now also list what works without taking one of its places, in a second, dashed card below its seats: threads you or an app started, and the bot's group chats while it answers there. The ⓘ on each says what that means; tap the row to open its thread or the group.
- Bot settings have a new Limits section holding every brake Codync used to apply on its own, each a switch that is off by default, with its number adjustable once on: Near usage limit (slow down, pause bot-to-bot work, hold background work; 50% to 95%) and Work without you (waiting requests, tasks and follow-ups, follow-ups in a row, queued routine runs, bots and routines it creates, watchdog wake-ups). A group's settings have Limits too (rounds, replies), and Network has Limit session wake-ups.
- Remote screen and voice call WebRTC connections now use post-quantum encryption (DTLS 1.3 with X25519MLKEM768), so traffic recorded today stays sealed against future quantum computers.
- Tapping the top of the screen in a chat (the status bar, or near the chat's title) no longer jumps back to the oldest message: the chat stays where you are.
- A thread that needs you (an approval, a choice, a sign-in, or a resend waiting for a usage limit to reset) now opens when you tap it in a bot's details, with its card inside; one waiting for a limit used to do nothing.

- When dreaming fails, the Dreams tab now says so: when, how many times in a row, and the agent's error, until a run goes through. If Claude Code reaches Anthropic through a gateway set in its settings.json env, dreaming, automatic names and call titles now use it too.
- Every / command now shows as a capsule whose icon says where it comes from (a Codync skill, a plugin, an MCP server; the agent's own commands and skills show that coding agent's logo, such as Claude Code's), the same icon in the / list and the sent message; messages starting with /plan, /side or an agent's command (such as /compact) lead with its capsule too. /fast is no longer in the / list: switch Fast mode in the model panel or the bot's settings.
- An unsent message now keeps the pictures and files you attached along with its text: switch chats or reopen the app and the draft comes back with them.
- The Threads list opens in the order you left it instead of reshuffling once your computer answers: the phone now remembers Show bot threads' status and the older threads it loaded.
- An offline computer's heading in the bot list has a Reconnect button (the circular arrow): tap it to try again right away, with a spinner while it tries. Codync still reconnects on its own in the background.
- The agent and model list now fades out more softly and over a longer distance at its edges as it scrolls, with no visible cut line.
- Agent logos everywhere now keep their agent's official colors (Claude Code's orange, Gemini's gradient, MiniMax, Junie, CodeBuddy, Poolside and more); black marks such as Codex's, Cursor's and Copilot's turn white in dark mode. Usage's "Original icon" and the widgets too.
- Going Back from a bot's chat, the tab bar now slides back in with the Bots list instead of appearing only after the Back animation has finished.
- A bot's memory now keeps the work, the way Claude Code's does: what you corrected or confirmed becomes a feedback note (the rule, why, and how to apply it), and decisions and problems solved go into notes sorted by topic, a folder for each project or kind of work (job applications, a trip); threads on a task see the list of notes and save what they learned too. It still remembers who you are. Notes no longer stop at 20, and none is archived or deleted on its own; when there are many, a bot starts with each folder's count and the notes changed last, and reads the rest when needed. Dreaming now runs after 20 quiet minutes or 15 of your messages, and no longer keeps retrying while the agent isn't signed in or installed: it tries again after the bot next replies.
- What's about you as a person (who you are, your people, health, preferences) is now kept only in About you, shared by all your bots and managed in its own section; each bot's own memory keeps the work: how you want it done, decisions and projects. About you starts with a Remember things about you switch for that bot (on by default): off, the bot and dreaming keep only the work, nothing about you as a person, with the agent's own memory too. Where the agent's own memory is on (Claude Code, say), you can turn Codync's memory off and use the agent's alone; what Codync kept stays. Before both memories are on, you're told what that brings: things remembered twice, two memories that can disagree, both taking up context, and edits in Codync that don't reach the agent's; a line under the switch says so while both stay on. Dreams lets you pick dreaming's agent: the bot's own (the default, following the bot when it changes agent) or one you choose with its login and model (a small Codex model for a Claude bot, say); following the bot, its model is the bot's, the cheapest (the default, Haiku on Claude Code) or one per agent, and none of it resets when the bot changes agent. It also has the quiet time before it runs (20 minutes by default) and the messages it reads a run (15 by default).
- Memory can now be edited in the app: the ⋯ at the end of each MEMORY.md line edits it, deletes it, shows the message it was learned from, or moves it into a note; notes can be created, renamed, deleted, given a new description and body, or brought back to an earlier version. What you delete in the app is forgotten: no bot, dreaming or routine writes it back, and a line you changed is changed again by dreaming only on something newer you said. Passwords, keys and planted instructions are still refused; going over the size only warns.
- Import from Claude Code on the memory page lists the notes Claude Code keeps for the bot's folder and projects, grouped by type with checkboxes, and brings the ones you pick in as Codync notes (about you, feedback, reference and project notes each in their folder), through the same checks; ones already imported are marked.
- A skill or command you send in a thread (plan threads too), such as /ego-browser, now shows as a capsule, as in the chat; typing / in a thread's message box lists the bot's skills and the agent's commands.
- When a thread's choice card waits for you, you can tell the bot your answer in the chat ("pick the suggested one", "1 as suggested, 2 changed to ...") or ask it to answer for you: the bot answers the card, the thread goes on in the same session, and the card shows your choice marked Answered for you. It only does this when your message says so; approval and sign-in cards still wait for your tap.
- Codync Cloud adds E2B as a provider. On every provider, the name step of New cloud computer lists the machines already in your account there: + adds one as it is, and a Codync already on it moves its bots over. Deleting one added this way only takes it out of Codync; the machine stays in your provider account.
- In the Threads list, each bot's Plans heading now folds and unfolds with a tap, remembered on this device.
- Each queued message now has Edit (the pencil): it comes back to the message box with its files and quote, so you can change it and send it again, at the end of the line. Anything you had typed stays after it; if the bot just took the message, it says it's too late. Needs Codync 2.59.1 on the computer.
- When an agent's sign-in terminal finishes, its footer no longer shows a green "Finished.", only the Done button; a failed sign-in still shows its error.
- Summarize long chats is no longer only for Claude Code and Codex: other agents that report how full the chat is (OpenCode, Qwen Code, Copilot CLI, Gemini CLI and more) get it after their first reply, and Codync uses their own command (/compact or /compress); an agent without one gets a fresh conversation card instead. While a fallback agent answers, the model panel shows the bot's Permissions, Fast mode and Summarize long chats as they are, to change in Settings.

## 2.57.2
### zh-Hant
- 在訊息中間打 / 也會列出 agent 自己裝的技能（例如 ~/.claude/skills 裡的），選了會變成輸入框裡的膠囊，bot 會先讀那個技能再開始；技能在輸入框任何位置都以膠囊顯示，刪除鍵一次刪掉整個技能，注音等輸入法照常使用。
- 「壓縮對話」移到選擇模型畫面底部的正中間（快速模式和權限之間），bot 設定裡原本的那一列拿掉了，只剩這一個地方：可直接為這個 bot 設定對話在多大時壓縮（例如 500K）；沒有另外設定時會顯示你在 Claude Code 設定裡的大小（例如 400K）。設 100K 以上的大小時，Claude Code 或 Codex 本身也在這個大小自動壓縮，取代你在它們設定檔裡的值（包含 thread），所以也能設得比你原本的設定更大。
- bot 設定裡的「顧問模式」改名為「Thread 設定」：打開後 thread 用自己的 agent、模型和備用執行，與聊天分開，功能不變。
- 每週用量不用再找：「設定」分頁「顯示狀態」下方新增「用量上限」卡片，直接列出每個 agent 最緊的那個上限（多半是每週）和進度條，點一下看全部。所有面板左上角的關閉和右上角的動作按鈕改用 iOS 原生的玻璃按鈕。
- bot 或 thread 因用量上限改用備援 agent 時，輸入框旁的模型按鈕會顯示正在用的 agent、帳號和模型並加上 ↪；點開會寫出原因（例如「正在用 Codex：Claude Code 已達用量上限，15:00 重置」）並有「切回 Claude Code」，原本的 agent 恢復時按鈕上會出現小圓點。在這裡選的 agent 或模型就成為 bot 的預設，原本的移到備援第一順位；Threads 列表也會標出在備援上的 thread，長按可切回。每個 agent 都用完時，訊息會在用量重置後自動重送（可取消，管理電腦裡可關閉）。新增備援時會先建議同一個 agent 的其他登入，對話不會中斷。
- Threads 分頁裡，bot 自己開的 thread（例行工作、bot 給自己的任務、其他 bot 的請求）預設不再顯示進行中、需要你或失敗的標記，收合的群組標題也不再因為它們一直掛著珊瑚紅點。想看的話，在 Threads 的篩選選單打開「顯示 bot 開的 thread 狀態」；這個選擇存在電腦上，帳號裡每台裝置都一樣。
- bot 的聊天又能使用預設專案自己的 agent 設定（.mcp.json、CLAUDE.md、.claude 的設定和技能、AGENTS.md、.codex/config.toml），從專案即時連結、不是複製：已有專案的 bot 會自動開啟，新 bot 會在聊天裡詢問。bot 資料夾裡自己的檔案優先；專案的 MCP server 啟動失敗會顯示在聊天裡。可在 bot 設定的「專案的代理設定」關閉並查看用到哪些檔案：檔案依 agent 和種類（指示、設定、MCP 伺服器、技能…）分組並可收合，顯示數量與狀態，需要注意的群組會自動展開，點 Claude Code、Codex 等 agent 名稱可把它整組收起成一行總數（這台裝置會記住），檔案多時還能篩選。
- Thread 右上角改成和 Claude app 一樣的一組按鈕：thread 失敗或停止時有「再試一次」；中間的小圓環顯示這個 thread 所用帳號的方案用量（預設是每週用量；5 小時用量超過 75% 且更滿時改顯示它；超過 75% 變琥珀色，用完變紅色，讀不到最新用量時變灰），點一下可看每個時段的用量與重置時間，以及這個對話的上下文已用了多少；「…」選單裡有「重新命名」、「詳情」、停止、複製標題或資料夾路徑和移除。
- 工作因為 agent 用量接近上限而等待時，列上會寫出原因，例如「等待中：Claude Code 用量接近上限」，並提供「仍然開始」和前往設定的按鈕。
- bot 設定的「同時幾個 thread」下方新增「接近用量上限時放慢」，預設關閉：打開後，agent 用量接近上限時一次只跑一個 thread，讓剩下的用量撐久一點。
- 讀不到用量（例如沒有網路）或用量已重置時，不再誤以為接近上限而讓工作卡住。
- 選擇模型畫面的「推理強度」滑桿恢復成 Codync 原本的樣式：圓形滑塊與點狀填色的軌道，每換一級都有觸感回饋。
- 管理電腦裡，Mac 或 Linux 電腦有新版可更新時，「更新」旁會寫「機器人和 thread 不會中斷。」
- Bots 和 Threads 分頁圖示上的通知點變小了，像一般的未讀小點，不再蓋住圖示。
- 載入中的圖示換成 Codync 自己的點陣動態圖示，不再是轉圈的圓弧；執行中的工作流程也改用這個圖示。
- 關閉「依電腦分組」時，Bots 列表就是一份跨電腦的清單：可以把一台電腦的 bot 拖到另一台電腦的 bot 之間，同名的區段也合成一個。每台電腦自己的 bot 順序照樣同步到你的所有裝置。
- 「依狀態排序」改成「依狀態分組」：Bots 列表裡不在任何區段的 bot 會分在「需要你」、「未讀」、「正在工作」、「閒置」標題下並顯示數量，各組內保持你自己的順序，也可以在同一組內拖曳排序；釘選和自訂區段裡的 bot 不受影響。Threads 的篩選選單也多了「依狀態分組」，與依資料夾、bot、電腦分組四選一，會把 thread 分成需要你、未讀、正在工作、等待中和完成。
- 在「擴充功能」的「已安裝」裡移除連接器或技能後，回到列表它就不再顯示已加入的勾勾。
- 連接器的某種執行方式需要電腦上沒有的程式（例如 Docker）時，會標示「需要 docker」且不能用這種方式加入，GitHub 則預設用託管的方式。已加入的連接器在電腦上起不來時，聊天會說明原因並照常進行，不再整輪卡住。
- 權限只剩一個設定：agent 自己的模式（例如 Claude Code 的「Bypass permissions」、Codex 的「Full access」），在模型面板右下角選，輸入框和 bot 設定的 agent 區段都是同一個地方；原本 bot 設定裡另一個「權限」列拿掉了。Bypass 類模式下，啟動開發伺服器、改 bot 設定這些 Codync 自己的動作不再跳核准卡片；其他模式（Auto、Plan、手動等）照樣跳卡片。沒有模式的 agent 一樣能選「問我」或「自動核准」。
- 連接器改成一頁說明：大圖示、名稱、它讓 bot 做什麼，以及「連線」狀態（未連線、已連線、未登入或需要某個程式）。打開它不會再自動安裝或連線，按下底部的「連線」才會開始；需要選執行方式或填金鑰時，按「連線」後才出現。已連線的可在同一頁「中斷連線」。
- 從 / 清單選的技能會變成訊息框開頭的一個標籤（圖示加名稱），不再是會被標出拼字錯誤的純文字；在標籤後面按刪除鍵會整個移除。送出的訊息也以同樣的標籤開頭。
- 在訊息中間（空格後或一行開頭）打 / 也會列出這個 bot 的技能，選一個就會放在你打 / 的地方；在它結尾按刪除鍵會整個刪掉。
- 確認對話框的「取消」和要執行的按鈕改為並排在同一列，各有自己的底色；按鈕文字太長放不下時才會上下排列。
- 長按自己的訊息可「回溯到這裡」：這則訊息和之後的內容會從聊天中移除、文字回到輸入框，bot 從那裡接著聊；bot 的資料夾有當時的版本時，也可以連同資料夾一起還原。之後傳給其他 bot 的訊息、任務和例行工作會保留。
- 遠端螢幕打開鍵盤時，⌘ ⌥ ⌃ ⇧ 與方向鍵那一列會貼在鍵盤正上方，不再浮在畫面中間（直向和橫向都是）；直向時電腦畫面會完整顯示在這一列上方。有輸入框的對話框（例如重新命名電腦）也會置中在鍵盤上方，不再被推到最上面。
- 修正：bot 詳情在有開發伺服器開了很多埠時，整頁會比螢幕還寬（標題被切掉、停止按鈕看不到）；點「專案」旁的 + 會讓 app 卡住。
- 不在家時（透過 Cloudflare、Tailscale 或直接經網路）看電腦螢幕更順：以最長邊 1600 像素傳送，網路很慢時降到 1280，畫面不再一頓一頓；捲動也不會再被遺失的封包卡住。在同一個 Wi-Fi 下照樣是全解析度。
- 網路斷線時，bot 和 thread 不再改用備援 agent（斷線時每個 agent 都一樣連不上），而是顯示「這台電腦離線了」並等網路恢復；網路回來後訊息自動重送，從清單第一個 agent（bot 自己的）開始。改用的備援需要登入、而前面的 agent 只是暫時達上限時，也會等前面的 agent 恢復後自動重送，不再卡在「需要你登入」。
- 隱藏的 bot 改放在 Bots 列表底部的「已隱藏」區段（預設收合，標示數量），不再藏在管理電腦裡；點一下照常打開聊天，長按選「取消隱藏」就回到列表。

### en-US
- Typing / in the middle of a message now also lists the agent's own installed skills (such as the ones in ~/.claude/skills); a picked one shows as a capsule in the box and the bot reads that skill first. Skills show as capsules anywhere in the box, Backspace removes one whole, and input methods such as Zhuyin keep working.
- Summarize long chats moved to the middle of the model panel's bottom row, between Fast mode and the permissions, and its row in bot settings is gone, so it has one place: set the size at which this bot's chat is summarized (500K, say) right there; without one it shows the size from your Claude Code settings (400K). A size of 100K or more is also where Claude Code or Codex compacts on its own, in place of your own setting for them (threads too), so it can also go above it.
- Advisor mode in bot settings is now called Thread settings: turned on, threads run on an agent, model and fallbacks of their own, apart from the chat's. It works as before.
- Weekly usage is easy to find: a Usage limits card under Show status on the Settings tab shows each agent's tightest limit (usually the weekly one) as a bar; tap it for every limit. Every sheet's Close (top left) and action buttons (top right) are now the native iOS glass buttons.
- When a bot or thread carries on with a fallback agent, the model button by the message box shows the agent, login and model in use with ↪; it opens on why (for example "Using Codex: Claude Code reached its usage limit, resets 3:00 PM") with Switch back to Claude Code, and a small dot shows once Claude Code has recovered. An agent or model picked there becomes the bot's own, the one it ran on first among its fallbacks; Threads marks threads on a fallback, with Switch back on a long press. When every agent is out of usage, the message goes out again once a limit resets (cancellable, and a switch in Manage computers). Adding a fallback suggests your other logins of the same agent first, which keep the conversation going.
- In Threads, threads your bots started (routine runs, tasks a bot gave itself, other bots' requests) no longer show working, needs-you or failed marks by default, and a folded group's heading no longer keeps a coral dot because of them. To see them, turn on Show bot threads' status in the Threads filter menu; your computer keeps the choice, so it's the same on every device of your account.
- A bot's chat can use its default project's own agent settings again (.mcp.json, CLAUDE.md, .claude settings and skills, AGENTS.md, .codex/config.toml), linked live from the project, not copied: on for bots that already had a project, and new bots ask in their chat. The bot's own files come first, and a project MCP server that fails to start shows in the chat. Project agent settings in the bot's settings turns it off and lists the files, grouped by agent and kind (instructions, settings, MCP servers, skills…) in folding groups with a count and status; a group that needs a look opens by itself, tapping an agent (Claude Code, Codex) folds all its groups into one line of totals (remembered on this device), and a filter finds a file in a long list.
- A thread's top right now works like Claude's app: Try again when the thread failed or was stopped; a small ring showing how much of its account's plan is used (the weekly limit, or the 5-hour one once it's past 75% and fuller; amber past 75%, red when used up, grey when the reading is out of date), which opens every limit with when it resets, then how full the conversation's context is; and a … menu with Rename, Details, Stop, Copy title or folder path, and Drop.
- A task waiting because its agent is near its usage limit now says so, for example "Waiting: Claude Code usage near limit", with Start anyway and a way to the setting.
- New in a bot's settings, under Threads at once: Slow down near usage limit, off by default. Turn it on to run one thread at a time when the agent is near its usage limit, so the rest lasts longer.
- Work no longer waits for a usage limit Codync couldn't read (offline, for example) or one that has reset since.
- The Effort slider in the model picker is back to Codync's own look: a round knob over a dotted track, with a tap of haptic feedback at each level.
- In Manage computers, an update offered to a Mac or Linux computer now says "Bots and threads won't be interrupted."
- The notification dot on the Bots and Threads tabs is smaller now, a neat unread dot that no longer covers the icon.
- Loading indicators are now Codync's own dot orb instead of a turning arc, and so is a running workflow's mark.
- With Group by computer off, Bots is one list across your computers: drag a bot in among another computer's bots, and same-named sections become one. Each computer's own bot order still syncs to all your devices.
- Sort by status is now Group by status: in Bots, the bots in no section sit under Needs you, Unread, Working and Idle, each with a count and in your own order, and you can drag them within their group; pinned bots and your own sections stay as they are. Threads gets Group by status too, beside grouping by folder, bot or computer, sorting threads into Needs you, Unread, Working, Waiting and Done.
- After you remove a connector or skill in Extensions > Installed, its catalog row no longer shows the Added check.
- A way to run a connector that needs something your computer lacks (like Docker) now shows Needs docker and can't be added; GitHub opens on Hosted. A connector that can't start no longer stops the chat: it says why and goes on without it.
- Permissions are one setting now: the agent's own mode (Claude Code's Bypass permissions, Codex's Full access…), picked at the bottom right of the model panel, the same place in the message box and in a bot's settings; the separate Permissions row in bot settings is gone. In a bypass-type mode, Codync's own actions such as starting a dev server or changing a bot no longer ask on an approval card; every other mode (Auto, Plan, Manual…) still does. Agents without modes still offer Ask me or Approve automatically.
- Connectors open on a page of their own: a large icon, the name, what it lets a bot do, and a Connection card (Not connected, Connected, Not signed in, or Needs a program). Opening one no longer installs or connects it; only Connect at the bottom does, and where it runs or its keys show only after you press it. A connected one has Disconnect on the same page.
- A skill picked from the / list now sits at the start of the message box as one tag (its icon and name) instead of plain text with spelling marks; Delete right after it removes the whole tag. Sent messages lead with the same tag.
- Typing / in the middle of a message (after a space or at the start of a line) now lists the bot's skills too, and the one you pick goes where you typed the /; Delete at its end removes it whole.
- Confirmation dialogs put Cancel and the action side by side in one row, each on its own fill; they stack only when a label is too long to fit.
- Long-press one of your messages and choose Rewind to here: it and everything after it leave the chat, its text comes back to the message box, and the bot carries on from there. When the bot's folder has a version from then, Rewind with folder brings that back too. Messages to other bots, tasks and routines started since stay.
- In the remote screen, the ⌘ ⌥ ⌃ ⇧ and arrow key row now sits right above the keyboard instead of floating mid-screen, in portrait and landscape; in portrait the computer's screen shows in full above it. Dialogs with a text field (such as renaming a computer) now center above the keyboard instead of being pushed to the top.
- Fixed: a bot's details page could get wider than the screen when one of its dev servers listened on many ports (headings cut off, Stop buttons out of reach), and tapping + next to Projects froze the app.
- Remote screen is smoother away from home (through Cloudflare, over Tailscale or straight over the internet): it's sent at up to 1600 pixels on its longest side, 1280 on a very slow link, so it keeps moving instead of stuttering, and scrolling no longer waits behind a lost packet. On the same Wi-Fi it stays at full sharpness.
- When your computer loses its network, a bot or thread no longer moves on to a fallback agent (every agent fails the same way offline): it says the computer is offline and waits, and once the network is back your messages go out again on the first agent of the list, the bot's own. A fallback that needs a sign-in while an agent above it only hit a limit no longer leaves the thread waiting on you: it goes back to that agent once it recovers.
- Hidden bots now sit in a Hidden section at the bottom of the Bots list (folded, with a count) instead of Manage computers: tap one to open its chat, or touch and hold it and choose Unhide to bring it back.

## 2.56.0
### zh-Hant
- Thread 右上角改成和 Claude app 一樣的一組按鈕：thread 失敗或停止時有「再試一次」；中間的小圓環顯示這個對話的上下文已用了幾 %（agent 有回報時才出現，80% 起變成琥珀色），點一下可看用了多少 tokens、這個 agent 帳號的方案用量，以及電腦是否因接近用量上限而一次只跑一個 thread；「…」選單裡有「重新命名」、「詳情」、停止、複製標題或資料夾路徑和移除。
- 工作因為 agent 用量接近上限而等待時，列上會寫出原因，例如「等待中：Claude Code 用量接近上限」，並提供「仍然開始」和前往設定的按鈕。
- bot 設定的「同時幾個 thread」下方新增「接近用量上限時放慢」：關掉後，接近上限時也會照設定的數量同時跑。
- 讀不到用量（例如沒有網路）或用量已重置時，不再誤以為接近上限而讓工作卡住。
- 選擇模型畫面的「推理強度」滑桿恢復成 Codync 原本的樣式：圓形滑塊與點狀填色的軌道，每換一級都有觸感回饋。
- 新通知統一成一個小圓點、不再顯示數字：白點是有新回覆或你開的 thread 已完成，按進去看過就消失；琥珀色是有東西等你批准或回答，回覆後才消失；柔和的珊瑚紅是你開的 thread 失敗或停止，看過後會變淡。只有你自己開的 thread 會有通知；bot 自己派出去的工作（任務、例行工作、其他 bot 的請求）只顯示狀態，不會亮點也不會推播。在一台裝置上看過，其他裝置也會一起消掉。
- App 圖示上的數字現在只計算等你處理的項目。
- Thread 也能中途換 agent（例如 Claude Code 換成 Codex）或換同一個 agent 的另一個登入設定檔（例如某個帳號用量到上限時）。換 agent 會開新的會話並帶上這個 thread 的摘要；換登入設定檔時能接續原本的會話就接續，thread 裡會顯示「同一個會話」。
- 沒有 bot 的新 thread 會沿用你在這台電腦上一個沒有 bot 的 thread 所選的 agent、登入設定檔、模型、effort 和權限。

### en-US
- A thread's top right now works like Claude's app: Try again when the thread failed or was stopped; a small ring showing how full the conversation's context is (when its agent reports it, amber from 80%), which opens the tokens used, the plan usage of the agent's account, and whether your computer is running one thread at a time near a usage limit; and a … menu with Rename, Details, Stop, Copy title or folder path, and Drop.
- A task waiting because its agent is near its usage limit now says so, for example "Waiting: Claude Code usage near limit", with Start anyway and a way to the setting.
- New in a bot's settings, under Threads at once: Slow down near usage limit. Turn it off to keep running up to Threads at once near the limit.
- Work no longer waits for a usage limit Codync couldn't read (offline, for example) or one that has reset since.
- The Effort slider in the model picker is back to Codync's own look: a round knob over a dotted track, with a tap of haptic feedback at each level.
- New things now show as one small dot, never a number: white for a new reply or a thread you started that finished, gone once you open it; amber when something waits for your approval or answer, gone once you answer; a soft coral red when a thread you started failed or was stopped, dimmed once you've seen it. Only threads you start notify you; work a bot sends off on its own (its tasks, routine runs, other bots' requests) shows just its status, with no dot and no notification. Seen on one device is seen on all.
- The number on the app icon now counts only what waits for you.
- A thread can also switch to another agent (say Claude Code to Codex) or to another login profile of its agent (say when one account hits its usage limit). Another agent starts a new session that gets a summary of the thread; another login carries on in the same session where it can, and the thread says Same session.
- A new thread without a bot starts on the agent, login profile, model, effort and permissions your last one on that computer used.

## 2.55.0
### zh-Hant
- 開新 thread 時可以選工作資料夾：bot 的專案、它的專屬資料夾，或從「瀏覽其他資料夾」挑電腦上的任何資料夾（含最近用過的）；也能先選這個 thread 要用的模型和 effort，不會改到 bot 本身的設定。
- 在 thread 裡點輸入框旁的模型，就能替這個 thread 換模型和 effort，跟在 bot 的聊天裡一樣；下一輪起就用新模型。
- Thread 也能中途換 agent（例如 Claude Code 換成 Codex）或換同一個 agent 的另一個登入設定檔（例如某個帳號用量到上限時）。換 agent 會開新的會話並帶上這個 thread 的摘要；換登入設定檔時能接續原本的會話就接續，thread 裡會顯示「同一個會話」。
- 在 thread 裡，Claude Code 在背景執行的指令、workflow 和監看會顯示在輸入框上方的膠囊：「背景 ·」加上正在跑的項目（例如 workflow 的名稱和目前步驟）與時間。背景工作跑完前，這個工作會一直保持進行中，跑完後 Claude Code 會自己接著處理，最後的回覆就是工作的報告。
- 選擇模型的畫面上方改成 iOS 原生的標題列：左邊是關閉，中間是目前的 agent 和帳號（點一下可切換 agent 或登入設定檔），右邊是搜尋。
- 選擇模型畫面底下的「推理強度」改用 iOS 原生的分段滑桿，每一段都有刻度和觸感回饋；右邊直接顯示目前的程度。「快速模式」改成開關。
- 選擇工作資料夾的畫面改成 iOS 原生樣式：電腦和最近使用的資料夾在可搜尋的清單裡，「取消」和「使用此資料夾」在上方，瀏覽時每個資料夾各自開成一頁。
- 沒有 bot 的 thread 若使用 Codync 為它建立的資料夾，現在會顯示為「專屬資料夾」而不是一串 ID；在 Threads 依資料夾分組時，這些 thread 都會集中在同一個「專屬資料夾」群組。
- 沒有 bot 的新 thread 會沿用你在這台電腦上一個沒有 bot 的 thread 所選的 agent、登入設定檔、模型、effort 和權限。
- 在 Threads 依 bot 分組時，所有電腦上沒有 bot 的 thread 都集中在同一個「No bot」群組，不再每台電腦各一個。
- 聊天裡已處理的工具請求，若不屬於讀取、編輯、搜尋等類別，現在和電腦版一樣顯示終端機圖示，不再是扳手和螺絲起子。
- 複製的圖片可以直接貼進輸入框：長按輸入框選「貼上」（或用鍵盤按 ⌘V），圖片會成為附件，跟「+」選單裡的「貼上」一樣；文字照常貼成文字。
- 在輸入框有草稿或正在打字時收到新的回覆或工作列，訊息會從輸入框上緣平順地往上推，不會再有一瞬間和輸入框重疊。
- 擴充套件多了「登入設定」分頁，列出每個代理的登入設定檔；代理的設定頁只留安裝與登入，登入設定檔改成另開一頁，「新增登入設定檔」也會直接開到這裡。
- 在手機上登入 Claude Code 等代理時，終端機下方多了「複製連結」和「貼上」按鈕：一鍵複製登入網址，再一鍵貼上登入頁給的代碼。離開 app 再回來時，登入畫面的文字不會再消失，也能繼續輸入。
- 在 bot 的聊天裡輸入 `/side` 加上問題，就能在 bot 還在忙的時候順便問它目前的進度：回答以備註形式出現在聊天中，不會打斷 bot，也不會進入它的記憶（需使用 Claude Code 的 bot）。
- 安裝代理不必再一直開著畫面：關掉後會在電腦上繼續安裝，清單裡顯示「正在安裝…」，再打開會接回同一個安裝。安裝畫面改成顯示代理、電腦和目前狀態，安裝程式的輸出收在「詳細資訊」裡，可以複製記錄；失敗時可以「重試」，需要回答問題時會提醒你。
- 深色模式下，擴充套件裡代理的設定頁從上到下是同一個顏色，標題列不再是一條比較亮的灰帶。
- 有多台電腦時，點電腦標題旁收合箭頭的右半邊會收合該電腦的 bot，不會再誤開 Workflows。
- bot 設定的「同時幾個 thread」在 6 之後多了「不限」：工作一交給 thread 就馬上開始，接近用量上限時仍會一次只跑一個。
- 設定或編輯 Routine 的畫面重新整理成三組卡片：名稱與指示、執行時間、執行設定。重複頻率和星期直接點選，下方以一句話顯示何時執行（例如「每個工作日 09:00 · Asia/Taipei」）和下次執行時間；逾時改成從 1 分鐘到 24 小時的選單。bot 詳細資訊裡的 Routine 清單也改成一張卡片。
- 由其他 App 透過 MCP 開始的 thread（例如電腦上的 coding agent 或雲端助理），會在標題下方標示是哪個 App，例如「由 Cursor 啟動（MCP）」。這些 App 在電腦版的「電腦」裡的「MCP 存取」設定，核准一律留給你在 Codync 裡處理。
- 手機也能看到哪些 App 可以透過 MCP 使用你的電腦：在「管理電腦」裡該電腦的「MCP 存取」可以看到每個 App 的等級和到期日，並直接撤銷，它的權杖會立刻失效。新增 App 和調整權限仍在電腦上進行。
- Thread 綁定的 GitHub pull request 會顯示在上方 Details 旁邊和 Threads 清單的那一列：依狀態上色的 GitHub PR 圖示（開啟綠色、已合併紫色、已關閉紅色、草稿灰色）；點一下就在瀏覽器打開。長按 thread 也多了「開啟 PR」。需要電腦上已登入的 GitHub CLI（gh）。
- 「網路」頁多了「雲端助理」卡片：你連到 Codync 帳號的每個助理 App（ChatGPT、Claude…）都有自己的地址，例如 chatgpt@cloud，在每台電腦上都一樣。可以從「⋯」重新命名或忘記它；bot 的聊天裡也會顯示是哪個 App 傳來的訊息，例如「來自 ChatGPT 的訊息」。
- 新通知統一成一個小圓點、不再顯示數字：白點是有新回覆或你開的 thread 已完成，按進去看過就消失；琥珀色是有東西等你批准或回答，回覆後才消失；柔和的珊瑚紅是你開的 thread 失敗或停止，看過後會變淡。只有你自己開的 thread 會有通知；bot 自己派出去的工作（任務、例行工作、其他 bot 的請求）只顯示狀態，不會亮點也不會推播。在一台裝置上看過，其他裝置也會一起消掉。
- App 圖示上的數字現在只計算等你處理的項目。
- 雲端助理有了自己的信箱：bot 的回覆會以信件等在你的電腦上，重新啟動也不會遺失；你的 bot 和電腦上的 coding agent 也能寫信給 chatgpt@cloud，助理在你下次和它對話時讀取。「雲端助理」卡片會顯示每個助理有幾封信在等。
- 「網路」頁多了一份存取規則：雲端助理、這台電腦上的 session、App 和每個網路的電腦各一組，看得到誰能對哪個 bot 做什麼（拒絕、唯讀、每個請求都問、自動或允許）。規則在電腦上修改；每個 bot 的「雲端助理可聯絡」開關仍可在手機上切換。

### en-US
- New thread lets you pick the folder it works in: one of the bot's projects, its own folder, or any folder on the computer from Browse other folders (recent ones included). You can also pick the thread's model and effort first, without changing the bot's own settings.
- In a thread, tap the model beside the message box to switch that thread's model and effort, as in a bot's chat; it uses the new model from its next turn.
- A thread can also switch to another agent (say Claude Code to Codex) or to another login profile of its agent (say when one account hits its usage limit). Another agent starts a new session that gets a summary of the thread; another login carries on in the same session where it can, and the thread says Same session.
- In a thread, what Claude Code runs in the background (a command, a workflow, a monitor) shows in a capsule above the message box: Background · what runs, such as the workflow's name and its current step, with the time. The task stays in progress until that work finishes; then Claude Code picks it up by itself, and its last reply is the task's report.
- The model picker's top bar is now iOS's own: Close on the left, the agent and its account in the middle (tap to switch agent or login profile), and Search on the right.
- Effort in the model picker is now iOS's own stepped slider, with a tick and a tap at each level; the level it runs at shows beside its name. Fast mode is a switch.
- Choosing a workspace folder looks and feels like iOS: the computer and your recent folders in a searchable list, Cancel and Use this folder at the top, and each folder opening as its own page when you browse.
- A thread without a bot that works in the folder Codync made for it now shows Own folder instead of an ID, and grouped by folder, all such threads sit together in one Own folder group.
- A new thread without a bot starts on the agent, login profile, model, effort and permissions your last one on that computer used.
- Grouped by bot, the Threads tab now lists every computer's threads without a bot under one No bot group, instead of one per computer.
- A settled tool request of no known kind (read, edit, search…) in the chat now shows the terminal symbol, as on the desktop, instead of a wrench and screwdriver.
- Paste a copied picture straight into the message box: touch and hold it and choose Paste (or press Cmd+V on a keyboard), and the picture becomes an attachment, as Paste in the + menu does; text still pastes as text.
- New replies and working lines that arrive while you type now push the messages up smoothly from the top of the message box, instead of overlapping it for a moment.
- Extensions has a Login profiles section with every agent's login profiles. An agent's sheet keeps to installing and signing in, and opens its login profiles as a page of their own, where Add login profile takes you too.
- Signing in to Claude Code and other agents on the phone has Copy link and Paste under the terminal: one tap copies the sign-in address, one pastes the code its page gives you. Leaving the app and coming back keeps the sign-in text on screen, and typing keeps working.
- Type `/side` and a question in a bot's chat to ask about its progress while it's still busy: the answer appears as a note in the chat, without interrupting the bot or entering its memory (bots on Claude Code).
- Installing an agent no longer needs its screen open: close it and the install keeps going on the computer, the agent reads Installing… in the list, and opening it again shows the same install. The install screen now shows the agent, the computer and how it's going, with the installer's output under Details and Copy log; a failed install offers Try again, and one that asks a question tells you.
- In dark mode, an agent's page in Extensions is now one color top to bottom: its title bar no longer shows as a lighter band.
- With several computers, tapping the right half of a computer heading's fold arrow now folds its bots, instead of opening Workflows.
- Threads at once in a bot's settings goes one step past 6 to Unlimited: every task starts as soon as the bot hands it over, still one at a time near the usage limit.
- Setting up or editing a routine is now three groups: name and instruction, when to run, and run settings. Tap how often it repeats and the weekday, and a sentence under them says when it runs ("Every weekday at 09:00 · Asia/Taipei") with the next run; the timeout is a menu from 1 minute to 24 hours. A bot's routines in its details are now one card.
- A thread another app started over MCP (a coding agent on your computer, or a cloud assistant) says which app under its title, for example "Started by Cursor (MCP)". You set what these apps may do under MCP access on the desktop's Computers page; approvals always stay with you in Codync.
- See which apps may use your computer over MCP from your phone: MCP access under the computer in Manage computers lists each app with its level and expiry, and revokes one right away. Adding apps and changing what they may do stays on the computer.
- A thread's GitHub pull request shows at the top beside Details and in its row on Threads: GitHub's PR icon colored by state (green open, purple merged, red closed, grey draft); tap it to open it in the browser. Touch and hold a thread for Open pull request. Needs the GitHub CLI (gh) signed in on your computer.
- The Network page has a Cloud assistants card: each assistant app you connected to your Codync account (ChatGPT, Claude…) has its own address, such as chatgpt@cloud, the same on every computer. Rename or forget one from its ⋯. A bot's chat also says which app a message came from, such as Message from ChatGPT.
- New things now show as one small dot, never a number: white for a new reply or a thread you started that finished, gone once you open it; amber when something waits for your approval or answer, gone once you answer; a soft coral red when a thread you started failed or was stopped, dimmed once you've seen it. Only threads you start notify you; work a bot sends off on its own (its tasks, routine runs, other bots' requests) shows just its status, with no dot and no notification. Seen on one device is seen on all.
- The number on the app icon now counts only what waits for you.
- Cloud assistants have an inbox: bots' replies wait for them on your computer as letters, also across a restart, and your bots and the coding agents on your computer can write to chatgpt@cloud too; the assistant reads them the next time you talk to it. The Cloud assistants card shows how many letters wait for each.
- The Network page shows the access rules: cloud assistants, sessions on this computer, apps and each network's computers, with what each may do on which bot (Deny, Read only, Ask for every request, Auto or Allow). Change them on the computer; each bot's Reachable by cloud assistants switch still works from the phone.