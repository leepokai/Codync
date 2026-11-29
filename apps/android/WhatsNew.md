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
- Thread 在背景跑的指令、workflow 和監看會顯示在輸入框上方的膠囊；跑完後 Claude Code 會接著回報。
- 選工作資料夾時，最近用過的集中在一張卡片，並多了「取消」。
- 推理強度旁直接顯示目前程度；「快速模式」改成開關。
- 沒有 bot 的 thread 用 Codync 建的資料夾時顯示「專屬資料夾」，不是 ID。
- 打字時收到新回覆，訊息不會再和輸入框重疊。
- 擴充套件多了「登入設定」分頁。
- 登入代理時終端機下方多了「複製連結」和「貼上」；離開 app 再回來文字不會消失。
- 在 bot 聊天輸入 `/side` 加問題，可在它忙時問進度（Claude Code 的 bot）。

### en-US
- New thread picks a folder and model; switch a thread's model in its chat.
- A thread's background work shows above its message box.
- The folder picker groups recent folders and has Cancel.
- Effort shows its level beside its name; Fast mode is a switch.
- Bot-less threads in a folder Codync made show Own folder.
- New replies no longer overlap the message box.
- Login profiles tab; agent sign-in has Copy link and Paste.
- `/side` asks a busy Claude Code bot about its progress.
