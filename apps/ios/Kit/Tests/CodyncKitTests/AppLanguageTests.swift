import Observation
import Synchronization
import Foundation
import Testing
@testable import CodyncKit

struct AppLanguageTests {
    @Test func whatFillPutsInStaysAsWritten() {
        #expect(L10n.fill("{name} and {other}", ["name": "Build {other}", "other": "Reviewer"]) == "Build {other} and Reviewer")
        #expect(L10n.fill("{name} and {missing}", ["name": "Build"]) == "Build and {missing}")
    }

    @Test func theLanguageChoiceIsReadFromTheStoreItWasWrittenTo() {
        let name = "AppLanguageTests.\(UUID().uuidString)"
        let suite = UserDefaults(suiteName: name)!
        defer { suite.removePersistentDomain(forName: name) }
        #expect(AppLanguage.preference(in: suite) == .system)
        suite.set(AppLanguage.zh.rawValue, forKey: AppLanguage.storageKey)
        #expect(AppLanguage.preference(in: suite) == .zh)
        #expect(L10n.tr("Pair a computer", preference: AppLanguage.preference(in: suite), systemIsChinese: false) == "配对一台电脑")
    }

    @Test func theSharedLanguageStoreIsTheAppGroup() {
        let probe = "appLanguageProbe.\(UUID().uuidString)"
        defer { AppLanguage.defaults.removeObject(forKey: probe) }
        AppLanguage.defaults.set("1", forKey: probe)
        let group = UserDefaults(suiteName: SharedStore.appGroup)
        #expect(group?.string(forKey: probe) == "1")
        #expect(UserDefaults.standard.string(forKey: probe) == nil)
    }

    @Test func chineseFollowsTheChoiceNotTheOtherLanguage() {
        #expect(AppLanguage.usesChinese(preference: .zh, systemIsChinese: false))
        #expect(AppLanguage.usesChinese(preference: .zhHant, systemIsChinese: false))
        #expect(!AppLanguage.usesChinese(preference: .en, systemIsChinese: true))
        #expect(AppLanguage.usesChinese(preference: .system, systemIsChinese: true))
        #expect(!AppLanguage.usesChinese(preference: .system, systemIsChinese: false))
    }

    @Test func systemChineseIsThePreferredLanguagePrefix() {
        #expect(AppLanguage.systemIsChinese(languages: ["zh-Hans-CN", "en"]))
        #expect(AppLanguage.systemIsChinese(languages: ["zh-Hant-TW"]))
        #expect(AppLanguage.systemScript(languages: ["zh-Hant-TW"]) == .hant)
        #expect(AppLanguage.systemScript(languages: ["zh-TW"]) == .hant)
        #expect(AppLanguage.systemScript(languages: ["zh-HK"]) == .hant)
        #expect(AppLanguage.systemScript(languages: ["zh-Hans-CN"]) == .hans)
        #expect(AppLanguage.systemScript(languages: ["zh-CN"]) == .hans)
        #expect(AppLanguage.systemScript(languages: ["en-US"]) == nil)
        #expect(!AppLanguage.systemIsChinese(languages: ["en-US", "zh-Hans"]))
        #expect(!AppLanguage.systemIsChinese(languages: []))
    }

    @Test func phrasesUseSimplifiedChineseOnlyWhenThatLanguageIsActive() {
        #expect(L10n.tr("Pair a computer", preference: .zh, systemIsChinese: false) == "配对一台电脑")
        #expect(L10n.tr("Pair a computer", preference: .en, systemIsChinese: true) == "Pair a computer")
        #expect(L10n.tr("Pair a computer", preference: .system, systemIsChinese: true, systemLanguages: ["zh-Hans-CN"]) == "配对一台电脑")
        #expect(L10n.tr("Settings", preference: .system, systemIsChinese: true, systemLanguages: ["zh-Hant-TW"]) == "設定")
        #expect(L10n.tr("Not a phrase", preference: .zh, systemIsChinese: false) == "Not a phrase")
        #expect(AppLanguage.menuTitle(.zh, preference: .en, systemIsChinese: true) == "简体中文")
        #expect(AppLanguage.menuTitle(.zhHant, preference: .en, systemIsChinese: true) == "繁體中文")
        #expect(AppLanguage.menuTitle(.system, preference: .zh, systemIsChinese: false) == "跟随系统")
    }

    @Test func usageCaptionAndScannerHintTranslateAsTheirOwnPhrases() {
        #expect(L10n.tr("Weekly", preference: .zh, systemIsChinese: false) == "每周")
        #expect(L10n.tr("highest usage", preference: .zh, systemIsChinese: false) == "用量最高")
        #expect(L10n.tr("Weekly · highest usage", preference: .zh, systemIsChinese: false) == "Weekly · highest usage")
        #expect(L10n.tr("Find nearby barcodes.", preference: .zh, systemIsChinese: false) == "寻找附近的条形码。")
        #expect(L10n.tr("Open Codync to connect a computer and check {provider} usage.", preference: .zh, systemIsChinese: false)
            == "打开 Codync，连接一台电脑后即可查看 {provider} 用量。")
    }

    @Test func settingsAndBotChromeTranslateAsTheirOwnPhrases() {
        #expect(L10n.tr("Personal", preference: .zh, systemIsChinese: false) == "个人")
        #expect(L10n.tr("This Mac", preference: .zh, systemIsChinese: false) == "这台 Mac")
        #expect(L10n.tr("Show in notch", preference: .zh, systemIsChinese: false) == "在屏幕顶部显示")
        #expect(L10n.tr("Show in Notch", preference: .zh, systemIsChinese: false) == "在屏幕顶部显示")
        #expect(L10n.tr("Voice input shortcut", preference: .zh, systemIsChinese: false) == "语音输入快捷键")
        #expect(L10n.tr("Right ⌘ twice", preference: .zh, systemIsChinese: false) == "右 ⌘ 两次")
        #expect(L10n.tr("Claude Code (not installed)", preference: .zh, systemIsChinese: false) == "Claude Code（未安装）")
        #expect(L10n.tr("Pi (needs Node.js)", preference: .zh, systemIsChinese: false) == "Pi（需要 Node.js）")
        #expect(L10n.tr("Copy template", preference: .zh, systemIsChinese: false) == "复制模板")
        #expect(L10n.tr("Siri and Dictation are disabled", preference: .zh, systemIsChinese: false) == "Siri 和听写已关闭")
        #expect(L10n.tr("the Codync cloud refused (403 forbidden): Sign in on the computer to use remote screen relay.", preference: .zh, systemIsChinese: false) == "Codync 云拒绝了（403 禁止）：请先在电脑上登录，才能使用远程屏幕中继。")
        #expect(L10n.tr("Privacy", preference: .zh, systemIsChinese: false) == "隐私")
        #expect(L10n.tr("Share usage analytics", preference: .zh, systemIsChinese: false) == "共享用量分析")
        #expect(L10n.tr("Own folder", preference: .zh, systemIsChinese: false) == "专属文件夹")
        #expect(L10n.tr("Fast mode", preference: .zh, systemIsChinese: false) == "快速模式")
        #expect(L10n.tr("Use the computer", preference: .zh, systemIsChinese: false) == "使用电脑")
        #expect(L10n.tr("{size} pt (Default)", preference: .zh, systemIsChinese: false) == "{size} pt（默认）")
        #expect(L10n.tr("Cursor · Own folder", preference: .zh, systemIsChinese: false) == "Cursor · Own folder")
    }

    @Test func chatMenuAndMemoryTranslateAsTheirOwnPhrases() {
        #expect(L10n.tr("Settings", preference: .zh, systemIsChinese: false) == "设置")
        #expect(L10n.tr("Settings", preference: .zhHant, systemIsChinese: false) == "設定")
        #expect(L10n.tr("Files", preference: .zhHant, systemIsChinese: false) == "檔案")
        #expect(L10n.tr("Delete bot", preference: .zh, systemIsChinese: false) == "删除 Bot")
        #expect(L10n.tr("Connected", preference: .zh, systemIsChinese: false) == "已连接")
        #expect(L10n.tr("Ask {name}", preference: .zh, systemIsChinese: false) == "问 {name}")
        #expect(L10n.tr("Said", preference: .zh, systemIsChinese: false) == "说了")
        #expect(L10n.tr("Stopped.", preference: .zh, systemIsChinese: false) == "已停止。")
        #expect(L10n.tr("Today", preference: .zh, systemIsChinese: false) == "今天")
        #expect(L10n.tr("Yesterday", preference: .zh, systemIsChinese: false) == "昨天")
        #expect(L10n.tr("No dreams yet.", preference: .zh, systemIsChinese: false) == "还没有梦境。")
        #expect(L10n.tr("Standing instructions", preference: .zh, systemIsChinese: false) == "常驻指令")
        #expect(L10n.tr("Agent", preference: .zh, systemIsChinese: false) == "智能体")
        #expect(L10n.tr("Manage the team", preference: .zh, systemIsChinese: false) == "管理团队")
        #expect(L10n.tr("Skills", preference: .zh, systemIsChinese: false) == "技能")
        #expect(L10n.tr("Search agents, connectors and skills", preference: .zh, systemIsChinese: false) == "搜索智能体、连接器和技能")
        #expect(L10n.tr("Apps", preference: .zh, systemIsChinese: false) == "应用")
        #expect(L10n.tr("Agents", preference: .zh, systemIsChinese: false) == "智能体")
        #expect(L10n.tr("Installed", preference: .zh, systemIsChinese: false) == "已安装")
        #expect(L10n.tr("3 installed", preference: .zh, systemIsChinese: false) == "已安装 3 个")
        #expect(L10n.tr("Error: the host service isn't installed", preference: .zh, systemIsChinese: false) == "Error: the host service isn't installed")
        #expect(L10n.tr("Codync 2.47.0 is available", preference: .zh, systemIsChinese: false) == "Codync 2.47.0 已推出")
        #expect(L10n.tr("You have reached your limit.", preference: .zh, systemIsChinese: false) == "You have reached your limit.")
        #expect(L10n.tr("Not installed", preference: .zh, systemIsChinese: false) == "未安装")
        #expect(L10n.tr("Set up", preference: .zh, systemIsChinese: false) == "设置")
        #expect(L10n.tr("Writing a reply…", preference: .zh, systemIsChinese: false) == "正在写回复…")
        #expect(L10n.tr("Downloading Codebuddy Code…", preference: .zh, systemIsChinese: false) == "正在下载 Codebuddy Code…")
        #expect(L10n.tr("Needs approval: Bash", preference: .zh, systemIsChinese: false) == "需要批准：Bash")
        #expect(L10n.tr("Storage", preference: .zh, systemIsChinese: false) == "存储")
        #expect(L10n.tr("New skill", preference: .zh, systemIsChinese: false) == "新建技能")
        #expect(L10n.tr("Composio API key", preference: .zh, systemIsChinese: false) == "Composio API 密钥")
        #expect(L10n.tr("When to use it", preference: .zh, systemIsChinese: false) == "何时使用")
        #expect(L10n.tr("Not connected", preference: .zh, systemIsChinese: false) == "未连接")
        #expect(L10n.tr("Name your group", preference: .zh, systemIsChinese: false) == "给群聊起个名字")
        #expect(L10n.tr("Nothing installed", preference: .zh, systemIsChinese: false) == "还没有安装")
        #expect(L10n.tr("No setup needed.", preference: .zh, systemIsChinese: false) == "无需设置。")
        #expect(L10n.tr("FORWARDXU-MC3 · Connected", preference: .zh, systemIsChinese: false) == "FORWARDXU-MC3 · Connected")
    }
}


extension AppLanguageTests {
@Test func additionalLanguagesResolveRegionsAndLoadBundledCatalogs() {
    for language in [AppLanguage.ja, .ko, .fr, .de, .es, .ru, .it] {
        #expect(AppLanguage.resolved(preference: .system, languages: [language.rawValue + "-XX"]) == language)
        #expect(AppLanguage.resolved(preference: language, languages: ["zh-TW"]) == language)
        let translated = L10n.tr("Settings", preference: language, systemIsChinese: false)
        #expect(translated != "Settings")
        #expect(L10n.tr("Settings", preference: .system, systemIsChinese: false, systemLanguages: [language.rawValue]) == translated)
        #expect(L10n.tr("An unknown phrase", preference: language) == "An unknown phrase")
        #expect(AppLanguage.locale(preference: language, systemIsChinese: true).language.languageCode?.identifier == language.rawValue)
    }
    #expect(AppLanguage.resolved(preference: .system, languages: ["nl-NL"]) == .en)
    #expect(AppLanguage.resolved(preference: .system, languages: ["ru_RU.UTF-8"]) == .ru)
    #expect(AppLanguage.menuTitle(.ru, preference: .en, systemIsChinese: true) == "Русский")
    #expect(AppLanguage.resolved(preference: .system, languages: ["it_IT.UTF-8"]) == .it)
    #expect(AppLanguage.menuTitle(.it, preference: .en, systemIsChinese: true) == "Italiano")
}

}


extension AppLanguageTests {
    @Test func brazilianPortuguesePersistsAndLoadsItsBundledCatalog() {
        let name = "AppLanguageTests.Portuguese.\(UUID().uuidString)"
        let suite = UserDefaults(suiteName: name)!
        defer { suite.removePersistentDomain(forName: name) }
        AppLanguage.setPreference(.ptBR, in: suite)
        #expect(suite.string(forKey: AppLanguage.storageKey) == "pt-BR")
        #expect(AppLanguage.preference(in: suite) == .ptBR)
        #expect(AppLanguage(rawValue: "pt-BR") == .ptBR)
        #expect(AppLanguage.ptBR.catalogName == "pt-BR")
        #expect(Array(AppLanguage.allCases.suffix(4)) == [.es, .ptBR, .ru, .it])
        #expect(AppLanguage.menuTitle(.ptBR, preference: .en, systemIsChinese: true) == "Português (Brasil)")
        #expect(!AppLanguage.usesChinese(preference: .ptBR, systemIsChinese: true))
        let locale = AppLanguage.locale(preference: .ptBR, systemIsChinese: true)
        #expect(locale.language.languageCode?.identifier == "pt")
        #expect(locale.region?.identifier == "BR")
        let translated = L10n.tr("Settings", preference: AppLanguage.preference(in: suite), systemIsChinese: false)
        #expect(translated != "Settings")
        #expect(L10n.tr("An unknown phrase", preference: .ptBR) == "An unknown phrase")
        for tag in ["pt", "pt-BR", "pt_BR.UTF-8", "pt-PT", "pt-AO", "pt-MZ", "PT_cv.UTF-8"] {
            #expect(AppLanguage.resolved(preference: .system, languages: [tag]) == .ptBR)
            #expect(L10n.tr("Settings", preference: .system, systemIsChinese: false, systemLanguages: [tag]) == translated)
        }
        #expect(AppLanguage.resolved(preference: .ptBR, languages: ["zh-TW"]) == .ptBR)
        #expect(L10n.tr("Settings", preference: .en, systemLanguages: ["pt-BR"]) == "Settings")
        #expect(AppLanguage.resolved(preference: .system, languages: ["en-US"]) == .en)
        #expect(AppLanguage.resolved(preference: .system, languages: []) == .en)
    }

    @Test func changingLanguageInvalidatesObservedTranslationConsumers() {
        let store = UserDefaults(suiteName: "language-observation-\(UUID().uuidString)")!
        let changed = Mutex(false)
        withObservationTracking {
            _ = AppLanguage.preference(in: store)
        } onChange: {
            changed.withLock { $0 = true }
        }
        AppLanguage.setPreference(.ja, in: store)
        #expect(changed.withLock { $0 })
        #expect(AppLanguage.preference(in: store) == .ja)
        store.removeObject(forKey: AppLanguage.storageKey)
    }

    /// The widget extension is another process: it sees the app's choice only through the App Group.
    @Test func aChoiceAnotherProcessWroteIsReadWithoutARestart() {
        let key = AppLanguage.storageKey
        let before = AppLanguage.defaults.string(forKey: key)
        defer { AppLanguage.defaults.set(before, forKey: key) }
        // Both read as English: the tests beside this one read the same store.
        AppLanguage.defaults.set(AppLanguage.en.rawValue, forKey: key)
        #expect(AppLanguage.preference() == .en)
        UserDefaults(suiteName: SharedStore.appGroup)?.set(AppLanguage.system.rawValue, forKey: key)
        #expect(AppLanguage.preference() == .system)
    }

    @Test func followUpNoticesTranslateAroundTheWaitAndKeepTheNote() {
        func hant(_ text: String) -> String { L10n.tr(text, preference: .zhHant, systemIsChinese: false) }
        #expect(hant("Follow-up in 1 minute: Settings") == "1 分鐘後跟進：Settings")
        #expect(hant("Follow-up in 20 minutes: Settings") == "20 分鐘後跟進：Settings")
        // A note that reads like another wait stays a note: the wait ends at the first colon.
        #expect(hant("Follow-up in about 3 hours: look again in 5 minutes: maybe")
            == "約 3 小時後跟進：look again in 5 minutes: maybe")
        #expect(hant("Follow-up in 1 minute: wait 5 minutes: then check")
            == "1 分鐘後跟進：wait 5 minutes: then check")
        #expect(hant("Follow-up in about 2 days: rerun if 3 hours: passed")
            == "約 2 天後跟進：rerun if 3 hours: passed")
        #expect(hant("Follow-up in about 2 days: Plan") == "約 2 天後跟進：Plan")
        #expect(hant("Follow-up · Plan") == "跟進 · Plan")
        #expect(hant("Follow-up cancelled: Plan") == "已取消跟進：Plan")
        // A waiting follow-up's row in the routines list.
        #expect(hant("Follow-up at 15:42") == "15:42 跟進")
        #expect(hant("Follow-up due now") == "即將跟進")
    }

    /// Until a phrase of several lines takes what someone wrote.
    @Test func aTextOfSeveralLinesIsTranslatedLineByLine() {
        func hant(_ text: String) -> String { L10n.tr(text, preference: .zhHant, systemIsChinese: false) }
        #expect(hant("Name: Reviewer\nModel: Default\nInstructions:\nName: the user\nBe brief.")
            == "名稱：Reviewer\n模型：預設\n指令：\nName: the user\nBe brief.")
        // What no phrase has stays, such as a program's own output.
        #expect(hant("The agent failed: exit 1\nthread 'main' panicked") == "Agent 執行失敗：exit 1\nthread 'main' panicked")
        #expect(hant("Routine · News\nSettings") == "例行任務 · News\n設定")
        // A long text is an agent's: only its first lines are looked up.
        let long = Array(repeating: "Fallbacks removed", count: 45).joined(separator: "\n")
        #expect(hant(long).split(separator: "\n").map { $0 == "Fallbacks removed" } == (0..<45).map { $0 >= 40 })
    }

    @Test func whatFillsAPlaceOfTheAppIsTranslatedToo() {
        func hant(_ text: String) -> String { L10n.tr(text, preference: .zhHant, systemIsChinese: false) }
        #expect(hant("Updated Reviewer: Name, Model, Instructions") == "已更新 Reviewer：名稱, 模型, 指令")
        #expect(hant("Updated Reviewer: Name, Mika") == "已更新 Reviewer：Name, Mika")
        #expect(hant("Sandbox isn't available on this computer: this Linux kernel has no Landlock (it needs 5.13 or later, turned on), and bubblewrap isn't installed (`sudo apt install bubblewrap`)")
            == "這臺電腦不能使用沙盒：這個 Linux 核心沒有 Landlock（需要 5.13 以上並已開啟），而且沒有安裝 bubblewrap（`sudo apt install bubblewrap`）")
    }

    @Test func botRoutineAndMessageSlotsKeepWhatTheUserWrote() {
        func ru(_ text: String) -> String { L10n.tr(text, preference: .ru, systemIsChinese: false) }
        #expect(ru("Created bot connected") == "Создан бот connected")
        #expect(ru("Created bot Reviewer").hasSuffix("Reviewer"))
        #expect(ru("Routine · Проверка почты") == "Рутина · Проверка почты")
        #expect(ru("Routine · Settings") == "Рутина · Settings")
        #expect(ru("Message from Reviewer: Settings") == "Сообщение от Reviewer: Settings")
    }
}

extension AppLanguageTests {
    @Test func filledTemplatesPreserveNamesAndSubstituteValuesOnlyOnce() {
        for language in AppLanguage.allCases where language != .system && language != .en {
            for name in ["Plan", "connected", "Standby", "$&", "{hint}"] {
                let expected = L10n.tr("Routine · {name}", preference: language)
                    .replacingOccurrences(of: "{name}", with: name)
                #expect(L10n.tr("Routine · \(name)", preference: language) == expected)
                let title = L10n.tr("Message about “{title}”", preference: language)
                    .replacingOccurrences(of: "{title}", with: name)
                #expect(L10n.tr("Message about “\(name)”", preference: language) == title)
            }
            let hint = "Install Claude Code and run `claude auth login`."
            let expected = L10n.tr("{name} isn't set up on this computer. {hint}", preference: language)
                .replacingOccurrences(of: "{hint}", with: L10n.tr(hint, preference: language))
                .replacingOccurrences(of: "{name}", with: "{hint}")
            #expect(L10n.tr("{hint} isn't set up on this computer. \(hint)", preference: language) == expected)
        }
    }
}
