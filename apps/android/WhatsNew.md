<!--
Google Play release notes for the Android app. Write it in the change that bumps the version:
a `## <version>` section with one `### <locale>` per Play language (zh-Hant, published as zh-TW;
en-US), listing what Android users notice, each under 500 characters (Play's limit;
tools/play-submit.py cuts longer notes at the last whole line). tools/play-submit.py reads the
released version's section; a version without one gets the PRs' "What's New: Android" bullets,
else a generic "Bug fixes and improvements" line. Delete old sections.
-->

## 2.65.0
### zh-Hant
- 聊天和 thread 的模型標籤改寫模型名稱和推理強度，例如「Opus · High」。
- 只收到符合通知等級的提醒，其他更新仍可在 App 內查看。
- 對話依序顯示派工、補充和原始回報。入口標明對方的任務名稱。結論卡以主題為標題，寫明交給誰，太長會先收起來。
- 移除「完整對話」頁，以及長按訊息選單裡的「顯示它做了什麼」。想看 Bot 做了哪些步驟，請到「設定」的「對話」打開「顯示思考細節」，在它工作時點一下狀態那行就會展開。
- 切換或備援到其他代理時，權限選單會顯示目前代理的模式。
- 對話裡每則訊息直接寫出是哪個 thread 說的，頁面上方也列出雙方的名稱，都用所屬 Bot 的頭像。
- 打開 Bot 之間的對話，就能依序查看雙方訊息、時間與來源，每輪結束時也能看到各自向誰回報了什麼。
- 聊天裡的備援切換會顯示雙方圖示、名稱和原因。用量達上限時也會顯示重置時間。切換提示太長時會自動換行。
- Bot 設定新增「沙盒」（Beta，預設關閉）：Bot 只能改你選的資料夾，看不到憑證，網路也能限制成允許清單；外部 App 開的 thread 的隔離也能在這裡關掉。
- Bot 的「電腦」分頁新增「其他電腦」：讓 Bot 使用你網路裡的另一台電腦（檔案、Shell、操作畫面），選擇資料夾、看它在那邊跑什麼並停止；新 thread 也能選那台電腦上的資料夾。
- 「Shell」下方新增「沙盒」開關，預設開啟；關掉要先在那台電腦上按「允許」，之後 Bot 的指令碰得到那台電腦上的一切。
- 推播預設改成「Important」，thread 回覆改為安靜送達；原本「All」的會變成「Important」，要全部響請重選「All」。
- Cursor 不肯在沒信任過的資料夾啟動時，聊天會跳卡片問你；按「信任」才用 --trust 重啟並重送，之後不再問。
- 「網路」頁也列出預設規則，改過的會寫出原本的預設。
- 「+」→「相機」直接在訊息框拍照並附加到訊息。
- Bot 還在忙時回答選項卡，Claude、Codex 和 omp 會馬上讀到；其他代理會在卡片上說明這一輪結束後讀到，也可以按「立即送出」。按下的選項不再像一則排隊中的訊息。
- 沒送出的訊息點「再試一次」就重送；要刪除請長按。
- 開過很多長對話後，App 佔用的記憶體大幅減少。
- 模型非常多的 agent（例如 Devin）也能載入模型清單，不再逾時。
- Gemini 回答較慢或語音服務忙線時也不再失敗。
- 在另一台裝置改了備用 agent 後刪除或排序不再閃退；兩個 Bot 的對話互相打開時不再閃退。
- 安裝或登入 agent 的終端機斷線後會持續重連，不再幾秒就放棄。
- 網路較慢時，Bot 清單只要持續傳送就能讀完；更新後重新讀取清單也不再擋住新訊息。
- 記憶不再誤擋提到密碼的一般句子；超過建議大小時照樣存下，只提醒整理。
- agent 清單只列出有登入的 agent。
- Bot 和 thread 之間的往來統一成一顆膠囊，thread 收到的回覆也是，顯示進度，權限受限時也會標出；談完後固定一行，寫出主題和結果，點了直接看到那次的結論。
- 「限制對話來回次數」取代 bot 來回與 thread 訊息兩個限制。
- 管理電腦分開列出使用電腦和遠端螢幕，並寫明原因；GNOME、KDE 上關掉遠端螢幕不再讓 Bot 停下。
- 更新 Mac 或 Linux 電腦時，不用再等正在工作的 Bot。
- 有好幾個 provider 的 agent（例如 OpenCode），模型清單會依 provider 分組，名稱不再被擠掉；搜尋 provider 名稱也找得到它的模型。
- 「摘要長對話」選單新增「閒置時壓縮」（預設開，用 agent 自己的 /compact 等指令）與「保持快取溫熱」（預設關，只出現在會自己保溫快取的 agent）；agent 設定裡你設過的值優先。
- Routine 的 agent 沒登入或沒安裝時，不再每次排程都自動重試又推播：routine 會暫停並只通知一次，列表顯示「等待 Claude Code 登入」，登入或安裝好後自動恢復。
- 對話中的長訊息改在泡泡內淡出，「顯示更多」附箭頭，展開收合有動畫，展開後從開頭讀起。
- 電腦上的 Codync 早於 2.63.0 時，routine 的 thread 不再顯示按了一定失敗的「重新命名」。
- 雲端電腦超過 10 分鐘還沒升級完成時，不再一直轉圈，會說明沒有升級和去哪裡回報。
- 機器人回覆中直接寫出的網址（例如 http://localhost:3000）現在可以點開。
- 對話膠囊只在真的失敗時變紅：對方沒補充會正常結束，被停止改顯示「已停止」，繼續完成的工作不再誤變失敗。
### en-US
- The model chip in chats and threads now names the model and its effort, such as Opus · High.
- Only alerts that match your notification level reach your phone. Other updates stay in the app.
- Conversations show assignments, follow-ups and original reports in order. Open them by thread name. Conclusion cards are titled with what they were about.
- The Full conversation page is gone, along with Show what it did in a message’s menu. To follow a bot’s steps, turn on Show thinking details in Settings, under Chat, then tap its status while it works.
- After a switch or fallback, the permissions menu shows the active agent’s mode.
- In a conversation, each message carries the title of the thread that wrote it, and both sides are named at the top, all under their bot’s avatar.
- Open a conversation to see who said what and when, followed by each side’s conclusion and who it was for.
- Chat shows both agents’ icons and names, why the bot switched and when usage resets. Long switch notices wrap to fit the screen.
- A bot's settings have a Sandbox (Beta, off by default): it can change only the folders you pick, can't see your credentials, and its network can be limited to an allowlist. Outside apps' threads stay isolated unless you turn that off there.
- A bot's Computer tab lists Other computers: let it use another computer in your network (files, shell, its screen) in the folders you pick, and see and stop what it runs there. A new thread can work in a folder on one.
- Under Shell, a Sandbox switch, on by default; turning it off waits for Allow on that computer and lets the bot's commands reach everything there.
- Notifications default to Important and thread replies arrive silently; All moves to Important, so pick All again to hear everything.
- Cursor asks on a card before trusting a new folder.
- Network lists the default rules.
- + → Camera takes a photo in the message box.
- Answer a choice card while the bot works: Claude, Codex and omp read it right away. With other agents the card says it is read once this turn ends, with Send now on it. The option you pressed no longer sits in the queue as a message.
- A message that didn't send now reads "Failed to send · Try again": tap Try again to send it again, or touch and hold the message to delete it.
- The app uses far less memory after you open many long chats.
- Very long model lists load instead of timing out.
- Slow or busy voice providers work.
- Removing or reordering fallbacks changed on another device, or opening two bots' conversations from each other, no longer crashes.
- Agent setup terminals reconnect instead of giving up.
- On slow connections the bot list finishes loading while data keeps arriving, and reloading it after an update no longer holds back new messages.
- Memory saves sentences that mention passwords, and past its size it saves with a reminder.
- Agent lists show only agents with a login.
- Talk between bots and threads, answers a thread gets included, shows as one capsule, with the level when held to Auto or Ask; once done, it says what it was about and opens at that conclusion.
- One conversation rounds limit replaces two.
- Manage computers shows Computer use and Remote screen, and why one isn't ready.
- Updating a Mac or Linux computer no longer waits for working bots.
- Agents with several providers, such as OpenCode, list their models under each provider’s name, and searching for a provider finds its models.
- Summarize long chats gains Compact while idle (on, through the agent's own /compact) and Keep the cache warm (off, only for agents that keep their own cache warm); a value set in the agent's own settings wins.
- A routine whose agent isn't signed in or installed no longer retries and notifies you on every run: it pauses, tells you once, shows "Waiting for Claude Code sign-in" in the list, and runs again by itself once the agent works.
- Long messages in conversations now fade out inside their bubble, with Show more and a chevron that unfolds them smoothly, read from their start.
- Rename no longer shows on a routine's run when the computer runs a Codync older than 2.63.0, where it always failed.
- A cloud computer that hasn't updated after 10 minutes no longer spins forever: the app says so and where to report it.
- A web address written out in a bot's reply (such as http://localhost:3000) can now be tapped to open it.
- Conversation capsules show Failed only on real failures: a quiet pass ends normally, stopped ones read Stopped, and resuming finished work stays Done if it can't start.

## 2.64.3
### zh-Hant
- 備用 agent 不再限制 3 個；同一個登入可再加一次，搭配還沒用過的模型。
- 別的 thread 或外部 App 傳來的訊息以引用顯示並寫明是誰傳的；thread 問了 Bot 的聊天時，聊天裡會留一列「訊息來自」。
- 除了計畫 thread，任何 thread 都能詢問這台電腦上你的其他 Bot。
- Bot 換到另一個 agent 或登入後，舊的登入卡片和「需要你」標記會消失。
- 同一個 routine 連續的執行不論相隔多久都合併成一行並顯示次數。
- 很多 Bot 同時處理很長的聊天時，電腦也會繼續回應。
- 圖片還在載入時點一下，也會打開全螢幕檢視。
### en-US
- No limit of 3 fallbacks; add a login again with a model not yet in the list.
- Messages from other threads or apps show as quotes naming the sender.
- Any thread but a plan thread can ask your other bots on this computer.
- Moving a bot to another agent clears its old sign-in card and "Needs you" badge.
- A routine's runs in a row share one counted line.
- Stays responsive with many bots on long chats.
- Tapping a picture while it loads opens it.

## 2.64.0
### zh-Hant
- Bot 設定裡的備用 agent 改成按住整列拖曳排序，每列直接有垃圾桶可以刪除；「使用中」標記會跟著那個 agent 移動。
- Windows 11 的計畫 thread 也由作業系統沙箱保持唯讀；沙箱保不住時（如 Hermes、Cline 等 agent）不再提供計畫模式，並說明原因。
- Artifact 頁面的內容現在會延伸到頂部標題列下方，往下捲時在標題列後面模糊淡出，跟聊天一樣；一打開時頁面最上方仍完整顯示在標題列下面。
### en-US
- Hold and drag to reorder fallbacks.
- Windows 11 plan threads run in the OS sandbox too; where it can't hold the agent, Plan is unavailable and says why.
- An open artifact now runs under its title bar and blurs away behind it as you scroll, like the chat; when it opens, the top of the page still shows in full below the bar.

## 2.63.0
### zh-Hant
- 在 Mac 和 Linux 上，計畫 thread 和 /side 問題由作業系統沙箱保持唯讀，照 Bot 的權限工作，要求會成為卡片；Antigravity 的計畫也能存下了。無法用沙箱時會說明原因。
- 例行任務的執行現在跟一般 thread 一樣：可以寫訊息給它、改名、換模型或權限。
- Antigravity 新增 Turbo（agy 官方的 --dangerously-skip-permissions）。Codync 不再代它按「允許」：Bypass permissions 的 bot 改用 Turbo，不能用的改回預設模式。
- Codex bot 設成「問我」時照 Codex 自己的模式開始；Codex 的選擇題和使用工具前的詢問會出現成卡片。
- Artifact 頁面頂部的關閉和分享改成玻璃按鈕。
- 修正：以 / 指令開頭的訊息換行後縮排錯位。
- Bot 分享的 PDF 和文字檔（含程式碼、Markdown）點一下就能在 App 裡預覽，不用先下載。
- 記憶頁直接顯示完整的 MEMORY.md，點一下就能編輯；筆記改用資料夾整理。Bot 會在對話之間自己把記憶分好主題、合併重複的內容。需要更新到這一版才能繼續使用。
- 每台電腦的推播通知可以選等級：關閉、全部、重要、只在要我處理時。沒在等的消息會靜靜送到通知中心。單一 Bot 也能在編輯頁指定自己的通知等級。
- 機器人問你問題時，不再多推一則「Task complete」。
- Linux 電腦用 X11 或 Sway 時，bot 不用開遠端畫面也能使用電腦（Ubuntu 22.04 也可以）。
- 主機重新啟動時，agent 正在等你回答的權限或問題卡片會在下方重新詢問，舊卡片標示「已在下方重新詢問」，不再留下無法回答的卡片。
- 「同時幾個 thread」現在預設無上限，也可以改成指定數量（1–99），直接輸入數字；設定移到 Limits 第一列。
- 機器人的問題、登入和密碼要求會亮黃點直到回答；密碼和連接器要求 24 小時後過期；修正重啟後 plan 卡在「需要你」。
- 指令標籤前面加上來源圖示，和電腦版一致。
- 機器人之間的訊息現在是可以打開、加入的對話；需要更新到這一版。
- 同一個機器人的 thread 可以互傳訊息。
- 例行任務連續執行只顯示一行並標上次數，也可在設定隱藏。
- 模型面板可直接改 thread 的權限、Fast 模式與摘要時機。
- 確認對話框與錯誤提示改成和 iPhone 一樣，點外面或按返回即可取消。
- thread 的分支或資料夾移到右上角「⋯」選單，點一下複製路徑。
- 返回清單時保留搜尋；鍵盤的搜尋鍵會收起鍵盤；選好模型後按一次返回就關閉面板。
- TalkBack 會分開朗讀面板、對話框與顏色選單裡的每個項目；送出的訊息會平順地滑上去。
- 模型面板上方的備援提示縮成一行：被代替的登入用它的圖示表示，只寫原因與重置時間，旁邊直接「切回」，不再重複寫出 email。
- 在「連接器與技能」點一下已安裝的連接器，就能看到它的來源、登入方式、工具和最近的錯誤；金鑰被拒或登入結束時會顯示「重新連線」，不再看起來正常。
### en-US
- On a Mac and Linux, plan threads and /side run read only in the OS sandbox, asking on cards; Antigravity's plans save again.
- A routine's run is now a thread: write to it, rename it, change its model or permissions.
- Antigravity gets Turbo (agy's own --dangerously-skip-permissions); Codync no longer approves its requests.
- Codex bots on Ask me start in Codex's own mode; its questions and tool approvals wait on a card.
- The artifact viewer's Close and Share are now glass buttons.
- Fixed: wrapped lines of a / command message indented beside its tag.
- Tap a PDF or text file a bot shared (code and Markdown too) to preview it in the app, without downloading it first.
- Memory now shows the whole MEMORY.md, one tap to edit, with notes in folders. Between chats the bot sorts it by topic and merges repeats itself. This version is required.
- Each computer's notifications now have a level: Off, All, Important or Only when needed. What you aren't waiting for arrives silently. Bots can have their own.
- A bot's question no longer also sends "Task complete".
- On Linux with X11 or Sway, bots can use the computer with remote screen off (Ubuntu 22.04 included).
- When the host restarts while the agent waits on your answer, its permission or question card is asked again below, and the old card reads "Asked again below" instead of being left unanswerable.
- Threads at once is now unlimited by default, or any number from 1 to 99 typed in directly; the setting moved to the top of Limits.
- Questions keep the amber dot until answered.
- Commands show their source's icon.
- Bot-to-bot messages are a conversation; update required.
- A bot's threads can message each other.
- Repeated routine runs take one line.
- A thread's model panel sets its permissions and Fast mode.
- Confirmations look like the iPhone's.
- A thread's folder is in the ⋯ menu.
- Lists keep their search on Back.
- TalkBack reads sheets and dialogs item by item.
- The fallback note at the top of the model panel is now one line: the login it stands in for shows as its icon, with the reason, its reset time and Switch back, without repeating the email.
- Tap an installed connector in Connectors & skills to see where it came from, how it signs in, its tools and its last error. A connector whose key was refused or whose sign-in ended now shows Reconnect instead of looking fine.
## 2.60.0
### zh-Hant
- Extensions 的 Login profiles：Claude Code 與 Codex 的「MCP servers」卡，列出所選登入帳號帶進來的 connector 與連線狀態（已連線、需登入、失敗）。
- 計劃 thread 裡要你選擇的卡片，現在一律排在最下面，不會被 agent 後來寫的內容擠到上面。
- /side 側問不再限 Claude Code：能以唯讀方式執行的 agent 都能回答，不會改動任何東西；無法保持唯讀的 agent 會直接告訴你。

### en-US
- Extensions › Login profiles: Claude Code and Codex get an MCP servers card that lists the connectors the picked login brings and their state (connected, needs auth, failed).
- A plan thread's choice card is now always at the bottom, no longer pushed up by what the agent wrote after asking.
- /side side questions no longer need Claude Code: any agent that can be held read only answers, changing nothing; one that can't says so.

## 2.59.1
### zh-Hant
- 可以選豆包當 bot 的 agent：在電腦上安裝 Doubao CLI 2.38 以上並執行 `doubao login`（Apple 晶片的 Mac、64 位元 Windows 與 Linux）。
- 設定 › 外觀新增「智慧體頭像」：「圖示加角標」（預設）保留你選的圖示、角落標出 agent；「只顯示原圖」讓 bot 列表每個 bot 都顯示它的 agent 圖。
- Bot 用工具時不再顯示 mcp__… 這種原始名稱：每個工具呼叫都寫成一句話（例如「開 task：修好登入」「GitHub · Create pull request」），配上它處理的功能的 icon，其他服務的工具顯示該服務的 logo。點開可以看它收到的參數，金鑰和密碼會遮住。批准卡和通知也用同一句話。
- 修正聊天訊息中緊接中文標點或結束標記前帶空白的粗體文字顯示成星號；程式碼、連結與跳脫字元保持原樣。
- Bot 回覆中指向電腦上檔案的連結（網頁、email 以外的位址），現在顯示為一般文字，不再是點了沒反應的底線連結。
- Bot 或 thread 請你做選擇（選擇卡片），或 thread 問 bot 問題時，不再停下來等答案：問完就繼續做別的事。卡片會一直開著直到你回答（不再四分半鐘後過期），你的選擇會成為下一則訊息送回去；thread 會等你的選擇再接著做。
- Bot 在群組裡就是它的另一個聊天：工具和規則跟自己的聊天一樣。成員把結論變成自己的工作，在群組貼「已開始：…」，做完由 bot 在群組說結果；在群組設的跟進也回到群組，群組的決定會記進 bot 的記憶。檔案和 artifact 也直接貼在群組裡。
- 手機和電腦之間的加密（連線、離線排隊的訊息、通知內容）改用後量子 X-Wing，日後的量子電腦也解不開現在錄下的流量。電腦需要 Codync 2.58.1 以上，較舊的會顯示「更新電腦上的 Codync」；不必重新配對。
- 新的計劃 thread：聊天打 /plan 加主題（或 + 選單「計劃」），bot 在另一個 thread 只讀不改地跟你擬計劃；你按「開始工作」才照計劃開工，在那之前計劃留在 Thread 列表上方，不會移到「完成」。
- 只送出 /new 就開始新會話；聊天出現「新會話」分隔線，上面的訊息 agent 不再讀到。
- 進行中的 thread 會顯示「在背景執行」「等待對話回覆」「正在寫報告」等狀態；背景工作不會被當成卡住，沒事做的 thread 會立刻被要求交報告。
- 備援可選同帳號的另一個模型（Opus 用完改用 Sonnet），對話留在同一個 session。
- 聊天裡的檔案按「下載」會直接存到手機的「下載」資料夾（Codync 子資料夾），卡片顯示「已存到「下載」」；要傳到其他 app，長按卡片選「分享」，看大圖時也有分享按鈕。
- 訊息開頭的 agent 技能（如 /ego-browser）也會變成膠囊，仍照打的交給 agent。
- 「刪除舊的 thread」預設改為 30 天後，沒選過的電腦會刪掉結束超過 30 天的 thread；之前選過「永久保留」的也算沒選過，想保留請到「電腦」再改成「永久保留」。
- 核准卡片的選項一律顯示 agent 自己的文字，說清真正範圍。
- 網路（不同電腦的 bot 互傳訊息）正式推出，不再標示「測試版」。
- 送出的訊息會從輸入框上緣浮現；往上捲時送出也會回到最新訊息。
- Bot 接力工作不再連續 8 步就停。Bot 設定新增「限制」區塊，收進所有自動剎車（放慢、暫停、背景工作、等待中的請求與任務、跟進、例行任務、建立 bot、看門狗），每個都預設關閉、數值可調；群組與「網路」也有自己的限制。
- Bot 詳細資料的「Thread」也列出不佔名額的 thread 和群組聊天（另一張虛線外框的卡片，ⓘ 說明）。
- App 的連線、遠端螢幕與語音通話改用後量子加密（X25519MLKEM768），今天被錄下的流量，未來的量子電腦也解不開。
- 記憶的「整理」（dreaming）失敗時不再無聲無息：Dreams（夢境）分頁會顯示「整理記憶失敗」、時間、連續失敗次數和 agent 的錯誤訊息，直到下一次成功為止。Claude Code 透過 settings.json 的 env 設定 gateway 的使用者，整理、自動命名和通話標題現在也會走那個 gateway。
- Bot 詳細資料裡需要你的 thread 點下去會打開它，卡片在裡面；等用量重置的也不會再點了沒反應。
- / 指令一律以膠囊顯示，圖示標出來源（技能、外掛、MCP；agent 自己的指令和技能用該 agent 的 logo）；/fast 移出清單，快速模式改在模型面板切換。
- Threads 列表打開時照上次的順序，不再重新排列。
- 連不上的電腦，標題上多了「重新連線」按鈕：點一下立刻重試，重試中顯示轉圈。
- 清單、聊天和 thread 捲到標題列、輸入框或分頁列底下時，淡出更柔和平順，不再有一條明顯的切線。
- Agent logo 一律用官方顏色；黑色 logo 在深色模式下為白色。
- Bot 的記憶現在像 Claude Code 一樣記工作：你糾正或確認過的做法會記成 feedback 筆記（規則、原因、怎麼套用），做出的決定和遇到的問題與解法記進專案筆記；筆記依工作主題分資料夾（每個專案或每類任務一個，例如求職申請、旅遊規劃），連派出去的 thread 也會看到筆記清單、把學到的解法記下來；同時照樣記得關於你的事。筆記不再有 20 則的上限，也不會被自動封存或刪除；筆記太多時，bot 開場只看每個資料夾的數量和最近改過的幾則，其餘需要時再查。記憶整理（dreaming）改成閒置 20 分鐘或累積 15 則訊息才跑；agent 沒登入或沒安裝時不再一直重試，等 bot 下次成功回覆後再試。
- 開啟「使用電腦」或「管理團隊」的 bot，例行任務和其他 bot 的請求現在也交給 thread 去做，不再佔用聊天：你可以一邊和它聊，它一邊跑例行任務。
- 關於你個人的事只記在所有 bot 共用的「關於你」，bot 自己的記憶只記工作；「關於你」最上面新增「記住關於你的事」開關（每個 bot 各自設定，預設開，關掉只記工作，agent 自己的記憶也一樣）；agent 自己的記憶開著時可關掉「Codync 的記憶」，兩種記憶同時開啟前會先提醒可能重複、矛盾和多佔上下文。「夢境」可選它用的 agent（跟這個 bot 相同，或指定 agent、帳號和模型）和模型規則（跟 bot 相同、最便宜（預設）或依 agent 各指定），bot 換 agent 時不會重設；也可選閒置幾分鐘後執行（預設 20）和每次處理幾則（預設 15）。
- 記憶可在 app 裡直接改：每行的 ⋯ 可編輯、刪除、看來源訊息或移到筆記；筆記可新增、改名、刪除、還原版本。刪掉的就是忘記，bot 和整理都不會寫回。記憶頁新增「從 Claude Code 匯入」，勾選 Claude Code 的筆記匯入成 Codync 筆記。
- 在 thread（計劃 thread 也一樣）裡送出的技能或指令（例如 /ego-browser），現在和聊天一樣顯示成膠囊；thread 的輸入框打 / 也會列出 bot 的技能和 agent 的指令。
- Thread 的選擇卡片在等你時，可以直接在聊天裡告訴 bot 你的答案（例如「照建議」「1 照建議，2 改成…」）或請它代答：bot 會替你回答那張卡片，thread 在原本的 session 繼續做，卡片顯示你的選擇並標示「已代你回答」。只有你的訊息這樣說時它才會代答，核准和登入卡片仍要你自己按。
- Codync Cloud 新增 E2B 供應商。每個供應商的「新雲端電腦」的命名步驟會列出你帳號裡已有的機器，按 + 就照原樣加進 Codync；上面已有的 Codync 會把 bot 搬過來。這樣加入的電腦刪除時只會移出 Codync，機器留在你的供應商帳號。
- Thread 列表中，每個 bot 底下的「Plans」標題現在可以點一下收起或展開，狀態會記在這台裝置上。
- 排隊中的訊息每列多了「編輯」（鉛筆）：把它撤回輸入框，連同附件和引用，改完再送出，會重新排到最後。輸入框已有的字會接在後面；如果 bot 剛好已經拿走，會告訴你來不及撤回。需要電腦上的 Codync 2.59.1 以上。
- 登入 agent 的終端畫面完成時，左下角不再顯示綠色的「已完成」，只留「完成」按鈕；出錯時仍會顯示錯誤。
- 「壓縮對話」支援更多 agent；備援時模型面板唯讀顯示 bot 的許可權、快速模式和壓縮對話。

### en-US
- Doubao can be a bot's agent: install Doubao CLI 2.38+ on the computer and run `doubao login`.
- Settings › Appearance › Agent portrait: keep your icon with the agent's badge, or show each bot as its agent's picture.
- Tool calls no longer show raw names like mcp__…: each reads as what it does ("Add task: Fix login", "GitHub · Create pull request") with the icon of what it acts on, and another service's tool shows that service's logo. Open one to see what it was given, with keys and passwords hidden. Approval cards and notifications use the same words.
- Fixed bold text showing literal asterisks around Chinese punctuation or spaces before the closing marker in chat replies, while preserving code, links and escaped characters.
- Links in bot replies that point to a file on the computer (any address other than a web page or email) now show as plain text instead of an underlined link that did nothing when tapped.
- A bot or thread that asks you to choose (a choice card), or a thread that asks its bot a question, no longer sits waiting for the answer: it asks and moves on. The card stays open until you answer (it no longer expires after four and a half minutes), and your choice reaches it as your next message; a thread waits for your choice, then goes on with it.
- A bot in a group is another chat of the bot's, with its own chat's tools and rules: it turns the group's decision into its own task, posts Started: … and tells the group how it went; follow-ups set in a group come back there, and the group's decisions go into the bot's memory. Files and artifacts it shares show in the group.
- Encryption between your phone and computers (the connection, messages waiting for an offline computer, notification text) is now post-quantum X-Wing, so traffic recorded today can't be opened later by a quantum computer. Computers need Codync 2.58.1 or newer; an older one shows Update Codync on it. No pairing again.
- New plan threads: /plan and a topic (or Plan in the + menu) plans the work with you in a thread that only reads; work starts only when you tap Start working, and until then the plan stays at the top of Threads, never in Done.
- Send /new alone to start a new session; a New session divider marks where the agent stops reading.
- A working thread shows what it waits on (In the background, Waiting for the chat's answer, Writing its report); background work is never taken for stuck, and an idle thread is asked for its report right away.
- Fallbacks can use another model on one account.
- Download saves a file to Downloads/Codync; hold the card to Share it.
- A skill at the start (like /ego-browser) shows as a capsule too.
- Old threads are deleted after 30 days unless kept in Computers.
- Approval answers use the agent's own words.
- Network (bots messaging across computers) is out of beta.
- A sent message rises in and brings the chat back down.
- Bot chains no longer stop at 8 steps. New Limits section in bot settings holds every automatic brake (slow down, pause, background work, waiting requests and tasks, follow-ups, routines, bots it creates, watchdog), each off by default and adjustable; groups and Network have their own.
- Bot details' Threads also list threads outside the limit and group chats, in a second, dashed card with an ⓘ.
- The app's connections, remote screen, and voice calls now use post-quantum encryption (X25519MLKEM768), so traffic recorded today stays sealed against future quantum computers.
- When dreaming fails, the Dreams tab now says so: when, how many times in a row, and the agent's error, until a run goes through. If Claude Code reaches Anthropic through a gateway set in its settings.json env, dreaming, automatic names and call titles now use it too.
- A thread that needs you opens from a bot's details, its card inside; one waiting for a usage limit used to do nothing.
- / commands show as capsules with an icon for their source (the agent's logo for its own); Fast mode moved out of the / list to the model panel.
- Threads list keeps its order on open.
- An offline computer's heading has a Reconnect button: tap to try again now, with a spinner while it tries.
- Lists, chats and threads now fade out more softly where they scroll under the header, the message box or the tab bar, with no visible cut line.
- Agent logos keep their official colors everywhere; black marks turn white in dark mode.
- A bot's memory now keeps the work, the way Claude Code's does: what you corrected or confirmed becomes a feedback note (the rule, why, and how to apply it), and decisions and problems solved go into notes sorted by topic, a folder for each project or kind of work (job applications, a trip); threads on a task see the list of notes and save what they learned too. It still remembers who you are. Notes no longer stop at 20, and none is archived or deleted on its own; when there are many, a bot starts with each folder's count and the notes changed last, and reads the rest when needed. Dreaming now runs after 20 quiet minutes or 15 of your messages, and no longer keeps retrying while the agent isn't signed in or installed: it tries again after the bot next replies.
- Bots with Use the computer or Manage the team on now hand routine runs and other bots' requests to threads too, so their chat stays free while a routine runs.
- Memory: what is about you is kept only in About you, shared by your bots, and each bot keeps the work; a Remember things about you switch for each bot at the top of About you (on by default; off keeps only the work, in the agent's own memory too), and Codync's memory can go off beside the agent's own; turning both memories on first says it may repeat, disagree and take more context. Dreams picks dreaming's agent (the bot's own, or one you choose with its login and model) and model (the bot's, the cheapest by default, or one per agent), kept when the bot changes agent, plus its quiet time (20 min) and messages a run (15).
- Edit memory in the app: each line's ⋯ edits, deletes, shows its source message or moves it into a note; notes can be created, renamed, deleted or restored. What you delete stays forgotten. Import from Claude Code brings the notes you pick in as Codync notes.
- A skill or command you send in a thread (plan threads too), such as /ego-browser, now shows as a capsule, as in the chat; typing / in a thread's message box lists the bot's skills and the agent's commands.
- When a thread's choice card waits for you, you can tell the bot your answer in the chat ("pick the suggested one", "1 as suggested, 2 changed to ...") or ask it to answer for you: the bot answers the card, the thread goes on in the same session, and the card shows your choice marked Answered for you. It only does this when your message says so; approval and sign-in cards still wait for your tap.
- Codync Cloud adds E2B as a provider. On every provider, the name step of New cloud computer lists the machines already in your account there: + adds one as it is, and a Codync already on it moves its bots over. Deleting one added this way only takes it out of Codync; the machine stays in your provider account.
- In the Threads list, each bot's Plans heading now folds and unfolds with a tap, remembered on this device.
- Each queued message now has Edit (the pencil): it comes back to the message box with its files and quote, so you can change it and send it again, at the end of the line. Anything you had typed stays after it; if the bot just took the message, it says it's too late. Needs Codync 2.59.1 on the computer.
- When an agent's sign-in terminal finishes, its footer no longer shows a green "Finished.", only the Done button; a failed sign-in still shows its error.
- Summarize long chats for more agents; on a fallback the model panel shows the bot's Permissions, Fast mode and Summarize read-only.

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