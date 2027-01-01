---
description: Read before you change the iPhone's onboarding, widgets, Live Activity or Dynamic Island (in Chinese).
---

# Mobile onboarding 與 Widgets 設計

連線與部署另見 [Cloudflare 測試](../guides/cloudflare-testing.md)。

## Contents

- [參考方向](#參考方向)
- [Onboarding 與帳號](#onboarding-與帳號)
- [Widget 與 App 內預覽](#widget-與-app-內預覽)
- [Live Activity 與 Dynamic Island](#live-activity-與-dynamic-island)
- [資料與互動](#資料與互動)
- [驗證](#驗證)
- [Halftone 與 Thinking Orbs](#halftone-與-thinking-orbs)

## 參考方向

透過 iPhone Mirroring 參考兩款 App：

- **Nowdex 的狀態首頁**：小型 provider 圖示、緊湊的用量卡片、細刻度進度條、標籤靠左／數值靠右、次要重置時間。
- **Nomo 的 Home 設定頁**：簡短介紹、依實際狀態完成的設定清單、加入 widget 與編輯 widget 的分段教學。

只參考上述頁面，未使用其程式碼或素材。

## Onboarding 與帳號

1. 首次開啟由 Welcome 提供 Apple／Google／GitHub 登入（必須登入；沒有 Clerk 的 build 才有 Get started），再進入配對／帳號電腦流程。
2. 儲存第一台配對電腦後，記錄此裝置的 `onboardingCompleted`。
3. 既有已配對安裝自動視為完成 onboarding。
4. 完成後才顯示帳號入口；切換到沒有電腦的帳號，或解除配對後，入口仍保留，避免無法切回原帳號。
5. 「帳號」代表 Codync 的 Google／Clerk 登入身分。帳號與 computer 是不同概念。

RootView 依帳號狀態選頁。完成配對不代表已登入或 host 在線。

## Widget 與 App 內預覽

| 類型 | Small | Medium | Large |
| --- | --- | --- | --- |
| Provider usage | provider、最接近上限的用量、細刻度條、重置時間 | 同一 provider 的兩個用量視窗與重置時間 | 主要用量摘要、最多四個用量視窗 |
| Bots | 待回應／工作中的數量與角色圖示 | 狀態摘要與最多三個 bot，待回應優先；每列右側是上色的狀態（Needs you 琥珀、Failed 紅、Working 主色、Ready 灰） | 數量摘要與最多六個 bot |
| Team | 2×2 角色格：最多四個 bot；「編輯 Widget」可為四個位置各選一個 bot（`TeamIntent`，選項來自目前帳號的 bot），沒選的位置自動補上待回應優先的 bot，被刪掉的 bot 退回自動，頭像顯示當下 mood、工作中的角落有狀態點；空位是淡化的角色；點擊開最需要你的 bot | — | — |

群組聊天室不是 bot：Bots、Team、Lock Screen widget 的數量、列表、Team 格子與選擇器，以及 Control Center 的「Bots」控制項和 Android 的 Quick Settings tile 都不含聊天室；以前選成聊天室的 Team 格子退回自動。

Widget 與 Live Activity 的頭像用 `CharacterAvatar(… still: true)`：畫出 mood（工作中、待回應的漣漪）但不動畫，因為 WidgetKit 只渲染一幀。Control Center 另有一個「Bots」控制項（`UrgentBotControl`，kind 仍是 `CodyncLeadBot`，已放好的控制項才不會消失）：顯示最需要你的 bot 與狀態，點擊開啟它；App 在 bot 狀態改變時重新載入 Bots、Team 與這個控制項。

既有 Usage limits 保留 Small／Medium 的跨 provider 用量摘要。Bots 與 Usage limits 另支援 Lock Screen 的圓形、矩形與行內形式；行內放在時鐘上方日期列。

- Provider usage 可在系統「編輯 Widget」選擇任何電腦回報過用量的 provider（清單來自 `SharedStore.Context.usageProviders`，Claude 與 Codex 永遠列出）；App 的 Widget 頁用同一份清單，超過三個時改用選單。
- Claude 使用既有暖色；Codex 使用藍色；其他 provider 用 accent 墨色；90% 以上顯示警示色。
- 採平面深淺色表面、小型圖示；標籤用 `mini` 到 `footnote`（10–13 pt）的文字樣式，不跟著系統字級放大；大字只用於主要數值。
- App 的 Usage 卡片同步縮小字級、圖示、內距，並使用同一款刻度條。
- 底部的 State 分頁以頂部切換呈現 Widget／Live Activity／Dynamic Island 三頁；用量上限從右上角圖示開成 sheet。設定分頁與電腦管理都不放這些入口。
- Widget 頁提供類型／provider／大小切換、三種主畫面尺寸預覽與設定教學。加入 widget 的教學（`WidgetSetupDemo.swift`）用 SwiftUI 畫出一支 iPhone，手指實際演出長按、Edit、Add Widget、找到 Codync、Add Widget、Done；整段由單一時鐘驅動，會循環，可暫停／播放，也可以拖曳進度條。
- 「Lock Screen widgets」頁可切換 Bots／Usage limits，預覽圓形、矩形與行內形式。正式 widget 與預覽共用 `AccessoryWidgetCard`；圓形的字見[介面語言](../guides/localization.md#limits)。
- 設定清單讀取實際電腦配對狀態與 `WidgetCenter` 的已安裝配置；不以點過教學當作完成。
- 查詢失敗時顯示錯誤與「Check again」，不會永久停在載入狀態。
- 預覽明確標示 Sample data。已安裝的 widget 不用範例資料掩蓋未配對或尚無用量的狀態。
- App 教學、設定清單與說明支援 Dynamic Type；無障礙大字體改用選單切換類型／provider。固定大小的 widget 保留緊湊數值，並提供完整的 VoiceOver 用量與重置描述。
- 教學涵蓋 Home Screen 與 Lock Screen；新增 WidgetKit 原生預覽涵蓋小／中尺寸、矩形／圓形／行內配件與空狀態。

`apps/ios/Kit/Sources/CodyncKit/Design/WidgetCards.swift` 是共用繪製元件；`apps/ios/Views/WidgetGalleryView.swift` 與 `apps/ios/Widgets/CodyncWidgets.swift` 共用它，減少預覽與實際 widget 的差異。

## Live Activity 與 Dynamic Island

State 分頁的 Live Activity 頁顯示鎖定畫面形式，Dynamic Island 頁顯示 Compact／Minimal／Expanded。這裡提供 Live Activities 開關、系統授權狀態，以及形式／任務狀態預覽。預覽明確標示 Sample task，不會啟動實際任務或 Live Activity。

| 形式 | 資訊與互動 |
| --- | --- |
| Lock Screen／橫幅 | bot 頭像（mood）與名稱、上色的一行說明與經過時間、右側 orb；待回應時下方多一個 Review 按鈕開啟請求；點擊回到對話 |
| Compact | 左側 bot（mood）、右側 orb；完成／錯誤時改為勾號／警告符號；島的外框（keyline）帶狀態色 |
| Minimal | 只有 orb（或結束符號），VoiceOver 包含 bot 名稱 |
| Expanded | bot、上色的一行說明、orb；底部是經過時間，待回應時換成 Review；整塊點擊回到對話 |

狀態色：待回應琥珀（`Palette.attention`）、失敗紅、完成綠；工作中的說明維持灰色，只有需要注意的狀態跳出來。經過時間用 `Text(startedAt, style: .timer)` 由系統自己往上數，不需要推播（`startedAt` 已在 remote content state 裡）。狀態切換時動的是 bot 本身：每個 mood 有固定的一幀姿勢（idle 光從左上、working 光掃到右側且眼睛往右看、needs you 正面光加漣漪），`still: true` 時每顆點是獨立的 view，系統會逐點插值大小與顏色，所以 halftone 的亮處會滑到新位置、眼睛移過去（`Motion.activityPhase`）。右側的 orb／勾號／警告只做淡入淡出。文字用 `.contentTransition(.interpolate)`，Review／時間列由下往上進場。全部在 iOS 給 activity 更新的 2 s 內，而且只用內建 transition，因為 Live Activity 不執行自訂 transition。展開島底部的時間是單一置中 Text（圖示內嵌），避免 timer Text 佔滿寬度後偏左。Review 只開啟對話，核准仍在 App 的 permission card。

**動態島上工作中的 bot 會動**：Live Activity 只畫一幀，唯一會自己更新的是計時器文字，所以 Compact 與 Expanded 的頭像在 working 時是一個從 `startedAt` 起算的 timer `Text`，用自訂字型畫：字型裡 `0`–`9` 是 bot 工作迴圈的十格（光繞球一圈、眼睛右看→回正→左看、最後一格眨眼），只露出秒數最後一位，所以每秒換一格、十秒一輪。每種外型兩套字型疊起來（`Ink` 灰點、`Tint` 亮點上 bot 顏色），右側的 thinking orb 也用同一招（`CodyncOrb-Ghost` 半透明的底紋點、`CodyncOrb-Dot` 上墨的點，來自 `ThinkingOrbGeometry.workingLoop`：光繞球一圈正好十格），和頭像同一個計時器所以同步換格；字型只畫計時器的最後一位（其他字元透過 contextual alternates 變成空白），整段文字剛好一格寬，不靠對齊或裁切。共 18 個 TTF 在 `apps/ios/Widgets/Resources/Fonts/`，由 widget 的 `UIAppFonts` 載入。格子來自 App 自己的繪圖（`DottedBody.workingLoop`），改了頭像畫法要重產：先跑 `exportBotFrames()` 測試輸出 JSON，再跑 `tools/timer-fonts.py`（步驟寫在檔頭）。展開島的計時器自成一行、置中（timer Text 會預留最寬寬度，跟圖示放一起就會偏）。這只用公開 API（自訂字型 + timer Text），不是 Apple 文件化的動畫方式，未來 iOS 改了 timer 的繪製可能失效；其他狀態與 Lock Screen 仍是靜態姿勢。iOS 26.5 模擬器的鎖定畫面把這個 timer 畫成「2 minutes」，看不到字型動畫：檢查字型改用 `ImageRenderer` 在 App 裡畫同一個 timer `Text`，真正的動態島要在真機上看。

模擬器截圖看不到 Live Activity，所以 Live Activity、動態島（各狀態 × Lock Screen／Compact／Minimal／Expanded，淺色與深色）和 widget 卡片改用 render 測試輸出 PNG 檢查：

```sh
cd apps/ios/Kit && TEST_RUNNER_CODYNC_RENDER_DIR=<輸出資料夾> ../../../tools/xcodebuild.sh test -scheme CodyncKit-Package \
  -derivedDataPath ../../../build/dd -destination 'platform=iOS Simulator,id=<sim-id>' '-only-testing:CodyncKitTests/renderSurfaces()'
```

實際形式由 iOS 根據裝置、活動數量與互動決定；App 內的形式選單只控制設計預覽。[Apple Live Activities 設計指南](https://developer.apple.com/design/human-interface-guidelines/live-activities)

所有形式共用 `BotActivityPresentation` 的狀態判斷：

- 狀態由 orb 表達，文字只有一行 `caption`：進行中是 bot 目前的步驟，沒有步驟或已結束時是狀態名稱。不顯示計時、固定說明句或連結文字。
- Working：working orb。
- Needs you：listening orb（琥珀色）；審批與文字回應在 App 處理。
- Update delayed／未知狀態：connecting orb，不顯示舊步驟，不宣稱任務完成。
- Done／Failed：orb 是進行中的指示，結束後改為勾號／警告符號，錯誤不會誤顯示成完成。

既有生命週期繼續由手機送出任務時啟動、App 接收事件時更新、完成時結束。App 本地更新設定 15 分鐘 stale date；沒有更新不代表工作失敗。遠端推播現在也設定 15 分鐘 stale date、保留錯誤結束狀態，並支援重新註冊活動票券；完整合約與通知設計見 [Notifications and Live Activities](push-and-live-activity.md)。關閉 Live Activities 會結束目前活動並阻止之後自動啟動。

Dynamic Island 固定黑底，文字採淺色；Lock Screen 卡片配合系統外觀。`ActivityCards.swift` 共用主要內容，正式 Dynamic Island 由系統 region 排版，App 裡顯示示意容器。[Apple DynamicIsland API](https://developer.apple.com/documentation/widgetkit/dynamicisland)

## 資料與互動

- Widgets 跟隨 App 目前選取的帳號，讀取該帳號的 App Group 快取；不合併不同帳號的 bots 或用量。
- 切換帳號時由既有 App 流程重載 widgets；非同步用量請求保留原 storage context，避免舊回應寫入新帳號。
- 切換或移除目前電腦時清除舊用量、bot 快取與偏好 URL；更新同一台電腦的地址則保留快取。
- App 與 widget 的非同步用量回應都核對原始帳號 context 與 computer ID，避免切換途中收到的舊資料覆蓋新電腦。
- Bot 名單、名稱、活動、`outside.status`（含 Thread）、摘要或頭像改變時刷新。Android 連續收到狀態時先發布第一筆，再每隔至少 350 ms 發布最新一筆。
- iOS 的最後使用電腦或其用量改變時，App 會一起通知 Usage、Provider、Claude 與 Codex。
- Bot 連結帶有帳號與電腦範圍，舊 widget 的連結不會直接開啟其他帳號的 bot。
- Provider widget 點擊開啟 Usage。Bot 的中尺寸可點擊個別 bot。
- Widgets 顯示最近回報的狀態；即時聊天與審批在 App 完成。WidgetKit 排程由系統決定，不保證即時更新。
- Bots 由 App 更新快取後重載；用量透過 HostConnector 連線（direct 或 relay），失敗時使用快取。

## 驗證

在 `apps/ios/Kit` 以 iOS 模擬器執行 `../../../tools/xcodebuild.sh test -scheme CodyncKit-Package` 檢查共用邏輯。系統 WidgetKit／ActivityKit 預覽在 `apps/ios/Widgets/WidgetPreviews.swift`。

實機仍需分別確認加入 Home／Lock Screen widget、編輯 provider、跨帳號切換、背景刷新，以及 Live Activity／APNs 更新。[歷史檢查紀錄](../archive/mobile-widgets-verification-2026-09-26.md)。

## Halftone 與 Thinking Orbs

Bot 的角色頭像使用 `CharacterAvatar` 點陣；provider 圖示由 `ProviderMascot` 選擇，小尺寸可使用隨 app 打包的官方 provider 圖示。18 pt 以下用 7 × 7，18 pt 以上不論多大一律用 9 × 9 的大點網格（點大、點與點之間留明顯間距），保留鏤空眼睛。桌面另依裝置像素限制密度（9 格至少 27 px），1x 螢幕上的小頭像因此用 7 × 7；2x 以下還把點距對齊整數像素，讓點間距一致，點落在像素中心或角落以保持銳利，貼邊的點若會超出框就縮到框內（`apps/desktop/src/renderer/lib/dot-grid.ts`）。iPhone 螢幕至少 2x，維持原本網格；Android 目前仍只依 dp 選網格。iOS App 與 widgets 共用 provider 呈現邏輯；桌面 App 的對應實作在 `apps/desktop/src/renderer/views/usage/ProviderMascot.tsx`。

狀態圖示是 halftone 的 thinking orb：方格點陣裁成圓形，比頭像粗一號（18 pt 以下 5 × 5、18 pt 以上 7 × 7、30 pt 以上 9 × 9），放在文字旁邊才看得清。點的位置固定，每個狀態是一個決定每顆點有多滿的場，只改點的大小和深淺（空的點留成半透明的細點，所以圓形輪廓一直在），光在點陣上流動。一種墨色、不分前後；琥珀色只留給 Needs you。

| 造型 | 動作 | 使用位置 |
| --- | --- | --- |
| Working | 被照亮的球，光每 2 s 繞一圈 | Bot 工作列、聊天工作提示、工具執行、一般安裝進度、Live Activity 工作狀態 |
| Searching | 一道光帶左右掃過 | 搜尋工具執行中 |
| Listening | 從中心一圈圈往外 | Bot 待回應列、聊天待回應、Live Activity／Dynamic Island Needs you |
| Connecting | 對角兩端亮著，訊號在中間來回 | 電腦連線提示、帳號登入、agent 登入狀態查詢、fetch 工具、Activity 等待更新／更新延遲 |
| Shaping | 實心的圓、三角、方輪流變形 | 編輯檔案的工具 |

角色頭像識別「哪一個 bot」；orb 表達「現在做什麼」。完成、錯誤繼續保留明確的勾號／錯誤符號，導航及操作按鈕保留語意圖示。所有 orb 均附於可讀狀態文字或具備外層 accessibility label。

App 內動畫最多 30 fps；離開畫面、App 非 active 或啟用 Reduce Motion 時停在每個狀態固定的一格（`ThinkingOrbGeometry.rest`），五個狀態靜止時也分得開；動畫也從這一格開始，開始動時不會跳。Widget、Live Activity 與 Dynamic Island 明確傳入 `animated: false`，不依賴持續動畫計時。狀態仍隨既有資料更新。

三個 client 的幾何逐行一致：iPhone `ThinkingOrbGeometry.swift`、Android `ThinkingOrbGeometry.kt`、桌面 `lib/thinking-orb.ts`（1x 螢幕沿用頭像的 `dotGrid` 對齊整數像素）。桌面測試寫出 `apps/ios/Kit/Tests/CodyncKitTests/Fixtures/thinking-orb-frames.json`（`CODYNC_WRITE_ORB_FRAMES=1`），三邊的測試都拿它比對每顆點的位置、半徑和深淺，以及每個狀態靜止的那一格。改了畫法要重產這個檔案，再照上面的步驟重產動態島字型。
