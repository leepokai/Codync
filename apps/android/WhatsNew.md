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
- 聊天又能即時連結專案的 agent 設定（.mcp.json、CLAUDE.md 等）。
- Bot 開的 thread 預設不顯示狀態，可在 Threads 篩選選單打開，整個帳號共用。
- Thread 右上角：方案用量圓環（點開看各時段與上下文）、「再試一次」和含「重新命名」的「…」選單。
- 因接近用量上限而等待的工作會寫原因，附「仍然開始」和設定。
- bot 設定新增「接近用量上限時放慢」，預設關閉；讀不到或已重置不再誤卡。
- 「推理強度」滑桿軌道看得見了，每級有觸感回饋。
- Android 12 以下打開 artifact 不再閃退。
- Mac/Linux 更新註明 bot 不斷線；分頁通知點變小；載入改用 Codync 點陣圖示。
- 關閉「依電腦分組」時，可跨電腦拖曳排序 bot。
- 很長的訊息現在顯示成簡短的佔位提示，不再整則載入，因此大型對話不會用盡 App 的記憶體；點一下就能開啟這則訊息的前段內容，完整內容仍保留在裝置上。
### en-US
- Chats link .mcp.json and CLAUDE.md live again.
- Bot threads hide status; show them in the Threads filter.
- Threads: usage ring, Try again, Rename.
- Limit waits say why, with Start anyway. Unreadable/reset limits do not block.
- Slow down near a limit stays off.
- Effort slider: visible track, haptic ticks.
- Android ≤12 artifact fix; Mac/Linux updates keep bots running.
- Smaller tab dots, dot orb loader, cross-computer bot drag.
- Tap a very long message’s placeholder to read its start.

## 2.56.0
### zh-Hant
- ΘÇÜτƒÑµö╣µêÉσ░Åσ£ôΘ╗₧∩╝ÜτÖ╜Φë▓µÿ»µû░σ¢₧Φªå∩╝îτÉÑτÅÇΦë▓τ¡ëΣ╜áσ¢₧µçë∩╝îτÅèτæÜτ┤àµÿ» thread σñ▒µòù∩╝¢σÅ¬µ£ëΣ╜áΘûïτÜä thread µ£âΘÇÜτƒÑπÇé
- Thread σÅ»Σ╕¡ΘÇöµÅ¢ agent µêûτÖ╗σàÑ∩╝¢τäí bot τÜäµû░ thread µ▓┐τö¿Σ╕èµ¼íτÜäΘü╕µôçπÇé
- Thread σÅ│Σ╕èΦºÆ∩╝ÜΣ╕èΣ╕ïµûçσ£ôτÆ░πÇüπÇîσåìΦ⌐ªΣ╕Çµ¼íπÇìσÆîσÉ½πÇîΘçìµû░σæ╜σÉìπÇìτÜäπÇîΓÇªπÇìΘü╕σû«πÇé
- µÄÑΦ┐æ agent τö¿ΘçÅΣ╕èΘÖÉΦÇîτ¡ëσ╛àτÜäσ╖ÑΣ╜£µ£âσ»½σç║σÄƒσ¢á∩╝îΣ╕ªµ£ëπÇîΣ╗ìτä╢ΘûïσºïπÇìπÇé
- bot Φ¿¡σ«Üµû░σó₧πÇîµÄÑΦ┐æτö¿ΘçÅΣ╕èΘÖÉµÖéµö╛µàóπÇì∩╝îσÅ»Θù£ΘûëπÇé
- Φ«ÇΣ╕ìσê░τö¿ΘçÅµêûτö¿ΘçÅσ╖▓Θçìτ╜«µÖé∩╝îσ╖ÑΣ╜£Σ╕ìσåìσìíΣ╜ÅπÇé
- πÇîµÄ¿τÉåσ╝╖σ║ªπÇìµ╗æµí┐Φ╗îΘüôτ£ïσ╛ùΦªïΣ║å∩╝îµ»Åτ┤Üµ£ëΦº╕µäƒσ¢₧ΘÑïπÇé
- Android 12 Σ╗ÑΣ╕ïµëôΘûï artifact Σ╕ìσåìΘûâΘÇÇπÇé
### en-US
- One dot, no numbers: white new, amber waits on you, coral failed; only your threads notify.
- Switch a thread's agent or login; bot-less threads reuse your last choice.
- Threads: context ring, Try again, ΓÇª menu with Rename.
- Tasks waiting near a usage limit say so, with Start anyway.
- New bot setting: Slow down near usage limit.
- No more waiting on an unread or reset usage limit.
- Effort slider: visible track, haptic ticks.
- Artifacts open on Android 12 and earlier.

## 2.55.0
### zh-Hant
- ΘÇÜτƒÑµö╣µêÉσ░Åσ£ôΘ╗₧∩╝ÜτÖ╜Φë▓µÿ»µû░σ¢₧Φªå∩╝îτÉÑτÅÇΦë▓τ¡ëΣ╜áσ¢₧µçë∩╝îτÅèτæÜτ┤àµÿ»Σ╜áΘûïτÜä thread σñ▒µòù∩╝¢σÅ¬µ£ëΣ╜áΘûïτÜä thread µ£âΘÇÜτƒÑπÇé
- Thread τÜä GitHub PR Σ╛¥τïÇµàïΣ╕èΦë▓Θí»τñ║∩╝îΘ╗₧Σ╕ÇΣ╕ïµëôΘûïπÇé
- µû░ thread σÅ»Θü╕Φ│çµûÖσñ╛∩╝îΣ╣ƒΦâ╜µÅ¢µ¿íσ₧ïπÇüagentπÇüτÖ╗σàÑ∩╝¢τäí bot τÜä thread µ▓┐τö¿Σ╕èµ¼íτÜä agent σÆîµ¿íσ₧ïπÇé
- ΦâîµÖ»σ╖ÑΣ╜£Θí»τñ║σ£¿Φ╝╕σàÑµíåΣ╕èµû╣πÇé
- Φ│çµûÖσñ╛Θü╕µôçσÖ¿µ£ëµ£ÇΦ┐æΦ│çµûÖσñ╛σÆîπÇîσÅûµ╢êπÇì∩╝¢πÇîσ┐½ΘÇƒµ¿íσ╝ÅπÇìµö╣µêÉΘûïΘù£πÇé
- τäí bot τÜä thread µ¡╕σ£¿πÇîNo botπÇì∩╝¢µû░Φ¿èµü»Σ╕ìσåìσÆîΦ╝╕σàÑµíåΘçìτûèπÇé
- µô┤σààσÑùΣ╗╢σñÜΣ║åπÇîτÖ╗σàÑΦ¿¡σ«ÜπÇì∩╝¢`/side` σÅ»σòÅσ┐Öτóî bot τÜäΘÇ▓σ║ªπÇé
- σ«ëΦú¥σ£¿ΦâîµÖ»τ╣╝τ║î∩╝îσñ▒µòùσÅ»ΘçìΦ⌐ª∩╝¢Routine Φ¿¡σ«Üµ¢┤τ░íσû«∩╝¢πÇîσÉîµÖéσ╣╛σÇï threadπÇìσÅ»Φ¿¡πÇîΣ╕ìΘÖÉπÇìπÇé
- MCP ΘûïσºïτÜä thread µ¿Öτñ║Σ╛åµ║É App∩╝îµëïµ⌐ƒσÅ»µÆñΘè╖ MCP AppπÇé
- πÇîτ╢▓Φ╖»πÇìΘáüσêùσç║Θ¢▓τ½»σè⌐τÉåπÇüσ«âτÜäΣ┐íΦêçσ¡ÿσÅûΦªÅσëçπÇé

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
