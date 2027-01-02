use super::{
    AppLanguage, HANS, HANT, fill, is_own, keys, language_title, resolved_language, set_language, tr, translate,
    translate_with,
};
use std::borrow::Cow;
use unicode_width::UnicodeWidthStr;

#[test]
fn what_fill_puts_in_stays_as_written() {
    assert_eq!(
        fill("{name} and {other}", &[("name", "Build {other}"), ("other", "Reviewer")]),
        "Build {other} and Reviewer"
    );
    assert_eq!(fill("{name} and {missing} {", &[("name", "Build")]), "Build and {missing} {");
}

#[test]
fn a_line_of_keys_says_what_each_does_and_keeps_the_key() {
    let line = "↑↓ scroll · esc close · Shipped · f fetch it";
    assert_eq!(keys(line), line, "English is as written");
    for (language, shown) in [
        ("zh-Hant", "↑↓ 捲動 · esc 關閉 · Shipped · f fetch it"),
        ("fr", "↑↓ faire défiler · esc fermer · Shipped · f fetch it"),
        ("de", "↑↓ Scrollen · esc Schließen · Shipped · f fetch it"),
    ] {
        set_language(language);
        assert_eq!(keys(line), shown, "a label follows its key as the language writes one; the rest stays");
        assert_eq!(tr("esc close"), "esc close", "a line of keys is no phrase");
    }
}

/// What `view/fit.rs` asks about a text that is cut.
#[test]
fn a_phrase_and_a_line_of_keys_are_known_as_this_apps_own_in_every_language() {
    for language in ["en", "zh", "zh-Hant", "ja", "ko", "fr", "de", "es", "pt-BR", "ru", "it"] {
        set_language(language);
        for line in ["↑↓ scroll · esc close", "tab/⇧tab next · ^s save", "↵ send · esc NAV", "y copy"] {
            assert!(is_own(&keys(line)), "{language}: {}", keys(line));
        }
        for text in ["No usage yet.", "2 connected", "1/3 connected"] {
            assert!(is_own(&tr(text)), "{language}: {}", tr(text));
        }
    }
    for theirs in [
        "Ada · Crew",
        "~/code/shop · main",
        "f fetch it · esc close",
        "·  · Ask me",
        "New session · Settings",
        "새 세션 · 설정",
        "Pacer connected",
    ] {
        assert!(!is_own(theirs), "{theirs}");
    }
}

#[test]
fn a_count_in_a_phrase_is_a_number() {
    assert_eq!(translate_with("3 installed", &HANS), "已安装 3 个");
    let sentence = "The agent isn't installed";
    assert_eq!(translate_with(sentence, &HANS), sentence, "words before “installed” are no count");
}

#[test]
fn brazilian_portuguese_round_trips_its_saved_identifier() {
    assert_eq!(AppLanguage::parse("pt-BR").stored(), "pt-BR");
    assert_eq!(AppLanguage::parse("pt").stored(), "system");
    assert_eq!(AppLanguage::parse("pt-PT").stored(), "system");
}

#[test]
fn portuguese_system_locales_use_the_brazilian_catalog() {
    for locale in [
        "pt",
        "pt-BR",
        "pt_BR.UTF-8",
        "pt-PT",
        "pt_AO.UTF-8",
        "pt-CV",
        "pt-GW",
        "pt-MO",
        "pt-MZ",
        "pt-ST",
        "pt-TL",
        "PT_br.utf8",
    ] {
        assert_eq!(resolved_language(AppLanguage::System, locale).stored(), "pt-BR", "{locale}");
    }
    let portuguese = AppLanguage::parse("pt-BR");
    assert_eq!(resolved_language(portuguese, "zh_TW").stored(), "pt-BR");
    assert_eq!(resolved_language(AppLanguage::En, "pt_BR.UTF-8"), AppLanguage::En);
}

#[test]
fn the_language_cycle_appends_portuguese_after_spanish() {
    let mut choice = AppLanguage::System;
    for identifier in ["zh", "zh-Hant", "en", "ja", "ko", "fr", "de", "es", "pt-BR", "ru", "it", "system"] {
        choice = choice.next();
        assert_eq!(choice.stored(), identifier);
        assert_eq!(AppLanguage::parse(identifier), choice);
    }
}

#[test]
fn portuguese_selection_shows_its_native_title_and_loads_its_catalog() {
    let previous = set_language("pt-BR");
    let title = language_title();
    let uses_portuguese_catalog =
        super::active_phrases().is_some_and(|table| std::ptr::eq(table, &raw const *super::PT_BR));
    let settings = tr("Settings");
    let unknown = tr("Unknown phrase");
    set_language(previous);
    assert_eq!(title, "Português (Brasil)");
    assert!(uses_portuguese_catalog);
    assert_ne!(settings, "Settings");
    assert_eq!(unknown, "Unknown phrase");
}

#[test]
fn non_portuguese_system_locale_resolution_is_unchanged() {
    for (locale, expected) in [
        ("zh_CN.UTF-8", AppLanguage::Zh),
        ("zh_TW.UTF-8", AppLanguage::ZhHant),
        ("zh-Hant", AppLanguage::ZhHant),
        ("zh-HK", AppLanguage::ZhHant),
        ("zh_MO", AppLanguage::ZhHant),
        ("en_US.UTF-8", AppLanguage::En),
        ("ja_JP.UTF-8", AppLanguage::Ja),
        ("ko-KR", AppLanguage::Ko),
        ("fr_CA.UTF-8", AppLanguage::Fr),
        ("de-AT", AppLanguage::De),
        ("es_MX.UTF-8", AppLanguage::Es),
        ("ru_RU.UTF-8", AppLanguage::Ru),
        ("nl_NL.UTF-8", AppLanguage::En),
        ("C.UTF-8", AppLanguage::En),
        ("", AppLanguage::En),
    ] {
        assert_eq!(resolved_language(AppLanguage::System, locale), expected, "{locale}");
    }
}

#[test]
fn follow_up_notices_translate_around_the_wait_and_keep_the_note() {
    assert_eq!(translate_with("Follow-up in 1 minute: Settings", &HANS), "1 分钟后跟进：Settings");
    assert_eq!(translate_with("Follow-up in 20 minutes: Settings", &HANS), "20 分钟后跟进：Settings");
    // A note that reads like another wait stays a note: the wait ends at the first colon.
    assert_eq!(
        translate_with("Follow-up in about 3 hours: look again in 5 minutes: maybe", &HANS),
        "约 3 小时后跟进：look again in 5 minutes: maybe"
    );
    assert_eq!(
        translate_with("Follow-up in 1 minute: wait 5 minutes: then check", &HANS),
        "1 分钟后跟进：wait 5 minutes: then check"
    );
    assert_eq!(
        translate_with("Follow-up in about 2 days: rerun if 3 hours: passed", &HANS),
        "约 2 天后跟进：rerun if 3 hours: passed"
    );
    assert_eq!(translate_with("Follow-up in about 2 days: Plan", &HANS), "约 2 天后跟进：Plan");
    assert_eq!(translate_with("Follow-up · Plan", &HANS), "跟进 · Plan");
    assert_eq!(translate_with("Follow-up cancelled: Plan", &HANS), "已取消跟进：Plan");
    // A waiting follow-up's row in the routines list.
    assert_eq!(translate_with("Follow-up at 15:42", &HANS), "15:42 跟进");
    assert_eq!(translate_with("Follow-up due now", &HANS), "即将跟进");
    assert_eq!(translate_with("A follow-up is the bot's own: x cancels it", &HANS), "跟进由 Bot 自己设定：按 x 取消");
}

#[test]
fn bot_routine_and_message_slots_keep_what_the_user_wrote() {
    assert_eq!(translate_with("Created bot connected", &HANS), "已创建机器人 connected");
    assert!(translate_with("Created bot Reviewer", &HANS).ends_with("Reviewer"));
    assert_eq!(translate_with("Routine · Settings", &HANS), "例行任务 · Settings");
    assert_eq!(translate_with("Message from Reviewer: Settings", &HANS), "来自 Reviewer 的消息：Settings");
}

fn hant(text: &str) -> Cow<'_, str> {
    translate_with(text, &HANT)
}

#[test]
fn a_text_of_several_lines_is_translated_line_by_line() {
    // Until a phrase of several lines takes what someone wrote.
    assert_eq!(
        hant("Name: Reviewer\nModel: Default\nInstructions:\nName: the user\nBe brief."),
        "名稱：Reviewer\n模型：預設\n指令：\nName: the user\nBe brief."
    );
    // What no phrase has stays, such as a program's own output.
    assert_eq!(
        hant("The agent failed: exit 1\nthread 'main' panicked"),
        "Agent 執行失敗：exit 1\nthread 'main' panicked"
    );
    assert_eq!(hant("Routine · News\nSettings"), "例行任務 · News\n設定");
    // A long text is an agent's: only its first lines are looked up.
    let long = vec!["Fallbacks removed"; 45].join("\n");
    let left: Vec<usize> =
        hant(&long).lines().enumerate().filter(|(_, line)| *line == "Fallbacks removed").map(|(i, _)| i).collect();
    assert_eq!(left, [40, 41, 42, 43, 44]);
}

#[test]
fn what_fills_a_place_of_the_app_is_translated_too() {
    assert_eq!(hant("Updated Reviewer: Name, Model, Instructions"), "已更新 Reviewer：名稱, 模型, 指令");
    assert_eq!(hant("Updated Reviewer: Name, Mika"), "已更新 Reviewer：Name, Mika");
    assert_eq!(
        hant(
            "Sandbox isn't available on this computer: this Linux kernel has no Landlock (it needs 5.13 or later, \
             turned on), and bubblewrap isn't installed (`sudo apt install bubblewrap`)"
        ),
        "這臺電腦不能使用沙盒：這個 Linux 核心沒有 Landlock（需要 5.13 以上並已開啟），而且沒有安裝 \
         bubblewrap（`sudo apt install bubblewrap`）"
    );
}

#[test]
fn why_a_silent_agents_turn_failed_reads_translated() {
    let failed = format!("The agent failed: {}", crate::agent::bot::WentSilent);
    assert_eq!(hant(&failed), "Agent 執行失敗：很久沒有任何動靜");
}

#[test]
fn additional_languages_resolve_regions_and_load_catalogs() {
    for (language, table) in [
        (AppLanguage::Ja, &*super::JA),
        (AppLanguage::Ko, &*super::KO),
        (AppLanguage::Fr, &*super::FR),
        (AppLanguage::De, &*super::DE),
        (AppLanguage::Es, &*super::ES),
        (AppLanguage::Ru, &*super::RU),
        (AppLanguage::It, &*super::IT),
    ] {
        assert_eq!(resolved_language(AppLanguage::System, &format!("{}_XX.UTF-8", language.stored())), language);
        assert_eq!(resolved_language(language, "zh_TW"), language);
        assert_ne!(translate_with("Settings", table), "Settings");
        assert_eq!(translate_with("Unknown phrase", table), "Unknown phrase");
    }
    assert_eq!(resolved_language(AppLanguage::System, "nl_NL"), AppLanguage::En);
}

#[test]
fn chinese_replaces_a_known_phrase_and_leaves_the_rest() {
    assert_eq!(translate("Pair a computer", true).as_ref(), "配对一台电脑");
    assert_eq!(translate("Pair a computer", false).as_ref(), "Pair a computer");
    assert_eq!(translate("Not a phrase", true).as_ref(), "Not a phrase");
    assert_eq!(translate("Follow system", true).as_ref(), "跟随系统");
    assert_eq!(translate("Writing a reply…", true).as_ref(), "正在写回复…");
    assert_eq!(translate("Downloading Codebuddy Code…", true).as_ref(), "正在下载 Codebuddy Code…");
    assert_eq!(translate("Needs approval: Bash", true).as_ref(), "需要批准：Bash");
    assert_eq!(translate("Add task: Fix login", true).as_ref(), "开 task：Fix login");
    assert_eq!(translate("Needs approval: Ask Scout for help", true).as_ref(), "需要批准：请 Scout 帮忙");
    assert_eq!(translate("Open app: Safari", true).as_ref(), "打开 App：Safari");
    assert_eq!(translate("GitHub · Create pull request", true).as_ref(), "GitHub · Create pull request");
    assert_eq!(translate("Storage", true).as_ref(), "存储");
    assert_eq!(translate("New skill", true).as_ref(), "新建技能");
    assert_eq!(translate("Not connected", true).as_ref(), "未连接");
    assert_eq!(translate("Name your group", true).as_ref(), "给群聊起个名字");
    assert_eq!(translate("Nothing installed", true).as_ref(), "还没有安装");
    assert_eq!(translate("Codync 2.47.0 is available", true).as_ref(), "Codync 2.47.0 已推出");
    assert_eq!(translate("You have reached your limit.", true).as_ref(), "You have reached your limit.");
    assert_eq!(translate("No setup needed.", true).as_ref(), "无需设置。");
    assert_eq!(
        translate("Runs the official installer on this Mac.", true).as_ref(),
        "在 this Mac 上运行官方安装程序。"
    );
    assert_eq!(
        translate("Claude Code isn't set up on this computer. Install Claude Code and run `claude auth login`.", true)
            .as_ref(),
        "Claude Code 还没有在这台电脑上设置好。安装 Claude Code，然后运行 `claude auth login`。"
    );
    assert_eq!(super::compact_time("3h 20m").as_deref(), Some("3小时20分"));
    assert_eq!(super::compact_time("2d 6h").as_deref(), Some("2天6小时"));
    assert_eq!(super::compact_time("Sep 26"), None);
}

#[test]
fn the_palette_label_reads_the_choice_without_locking_twice() {
    let title = language_title();
    assert!(!title.is_empty());
}

#[test]
fn a_missing_choice_follows_the_computer() {
    assert_eq!(AppLanguage::parse(""), AppLanguage::System);
    assert_eq!(AppLanguage::parse("zh"), AppLanguage::Zh);
    assert_eq!(AppLanguage::parse("zh-Hans"), AppLanguage::Zh);
    assert_eq!(AppLanguage::parse("zh-Hant"), AppLanguage::ZhHant);
    assert_eq!(AppLanguage::parse("en"), AppLanguage::En);
    assert_eq!(AppLanguage::System.next(), AppLanguage::Zh);
    assert_eq!(AppLanguage::Zh.next(), AppLanguage::ZhHant);
    assert_eq!(AppLanguage::ZhHant.next(), AppLanguage::En);
    assert_eq!(AppLanguage::En.next(), AppLanguage::Ja);
    assert_eq!(AppLanguage::Es.next(), AppLanguage::PtBr);
    assert_eq!(AppLanguage::PtBr.next(), AppLanguage::Ru);
    assert_eq!(AppLanguage::Ru.next(), AppLanguage::It);
    assert_eq!(AppLanguage::It.next(), AppLanguage::System);
    assert_eq!(super::system_script_of("zh_TW.UTF-8"), Some(super::ChineseScript::Hant));
    assert_eq!(super::system_script_of("zh-HK"), Some(super::ChineseScript::Hant));
    assert_eq!(super::system_script_of("zh_CN.UTF-8"), Some(super::ChineseScript::Hans));
    assert_eq!(super::system_script_of("en_US.UTF-8"), None);
    assert_eq!(translate_with("Settings", &HANT).as_ref(), "設定");
    assert_eq!(translate_with("Files", &HANT).as_ref(), "檔案");
}

#[test]
fn catalogs_preserve_names_and_substitute_captured_values_once() {
    for table in [
        &*HANS,
        &*HANT,
        &*super::JA,
        &*super::KO,
        &*super::FR,
        &*super::DE,
        &*super::ES,
        &*super::PT_BR,
        &*super::RU,
        &*super::IT,
    ] {
        for name in ["Plan", "connected", "Standby", "$&", "{hint}"] {
            let expected = translate_with("Routine · {name}", table).replace("{name}", name);
            assert_eq!(translate_with(&format!("Routine · {name}"), table), expected);
            for notice in ["Planning · {title}", "Plan saved · v{version} · {title}"] {
                let expected = translate_with(notice, table);
                assert_ne!(expected, notice, "the computer says it in a plan's chat, so every language has it");
                let filled = |text: &str| text.replace("{version}", "2").replace("{title}", name);
                assert_eq!(translate_with(&filled(notice), table), filled(&expected));
            }
            let title = translate_with("Message about “{title}”", table).replace("{title}", name);
            assert_eq!(translate_with(&format!("Message about “{name}”"), table), title);
        }
        let hint = "Install Claude Code and run `claude auth login`.";
        let expected = translate_with("{name} isn't set up on this computer. {hint}", table)
            .replace("{hint}", &translate_with(hint, table))
            .replace("{name}", "{hint}");
        assert_eq!(translate_with(&format!("{{hint}} isn't set up on this computer. {hint}"), table), expected);
    }
}

#[test]
fn host_schedule_sentences_match_their_catalog_templates() {
    assert_eq!(
        translate_with("Every day at 09:00, 18:00 · Europe/Rome", &super::IT),
        "Ogni giorno alle 09:00, 18:00 · Europe/Rome"
    );
    assert_eq!(
        translate_with("Every Monday at 09:00 · Europe/Rome", &super::IT),
        "Ogni lunedì alle 09:00 · Europe/Rome"
    );
    assert_eq!(translate_with("When a webhook fires", &super::IT), "Quando arriva un webhook");
}

/// The iPhone's menus cut what they say after three lines: about 80 columns under a row, and 70 over a list, where the
/// font is larger.
#[test]
fn what_the_compaction_menu_says_is_translated_and_fits_on_the_iphone() {
    use crate::tui::view::{THRESHOLD_HELP, WARMING_HELP};
    let (reasons, costs) = crate::agent::idle_compaction::tests::everything_said();
    let under_a_row = reasons.iter().map(String::as_str).chain([THRESHOLD_HELP, WARMING_HELP]).map(|s| (s, 80));
    let over_a_list = costs.iter().map(|s| (s.as_str(), 70));
    let sentences: Vec<_> = under_a_row.chain(over_a_list).collect();
    for language in ["en", "zh-Hans", "zh-Hant", "ja", "ko", "fr", "de", "es", "pt-BR", "ru", "it"] {
        let before = set_language(language);
        for &(english, room) in &sentences {
            let said = tr(english);
            assert!(language == "en" || matches!(said, Cow::Owned(_)), "{language}: no translation of \"{english}\"");
            let columns = said.width();
            assert!(columns <= room, "{language}: {columns} columns, shorten the words or the provider's name: {said}");
        }
        set_language(before);
    }
}

#[test]
fn event_box_words_read_in_traditional_chinese() {
    for (english, chinese) in [
        ("Work", "工作"),
        ("Needs you", "需要你"),
        ("Threads", "Threads"),
        ("Event box", "Event Box"),
        ("Free", "空位"),
        ("Later", "之後"),
        ("Recent", "最近"),
        ("{count} working", "{count} 進行中"),
        ("{count} waiting", "{count} 等待中"),
        ("Waiting", "等待中"),
        ("Next up", "下一個"),
        ("{count} ahead", "前面還有 {count} 件"),
        ("Follows what it works on", "接在進行中的事後面"),
        ("Waiting: {agent} usage near limit", "等待中：{agent} 用量接近上限"),
        ("Start anyway", "仍然開始"),
        ("Slow down near usage limit", "接近用量上限時放慢"),
        ("Read only: another bot's request", "唯讀：另一個 bot 的請求"),
        ("Was cut in on; starts again", "被插隊，會重新開始"),
        ("First", "先做"),
        ("Cut in", "插隊"),
        ("Drop", "丟掉"),
        ("Threads at once", "同時幾個 thread"),
        ("Work", "工作"),
        ("Worktree per thread", "每個 thread 一個 worktree"),
        ("Projects", "專案"),
        ("Worktree mode", "worktree 模式"),
        ("Side by side", "並行時"),
        ("Always", "一律"),
        ("Threads work in the project itself", "thread 直接在專案裡工作"),
        ("Git repository", "Git repository"),
        ("Not a git repository", "不是 git repository"),
        ("Git isn't installed on this computer", "這台電腦沒有安裝 git"),
        (
            "Threads that work at once in this repository each get their own branch.",
            "同時在這個 repository 工作的 thread 各有自己的分支。",
        ),
        ("Let \"{title}\" cut in", "讓「{title}」插隊"),
        (
            "Every thread is busy. Pick the task that gives way: its thread closes and the task starts again later.",
            "所有 thread 都在忙。選一個讓位的 task：它的 thread 會關掉，task 之後重新開始。",
        ),
        ("Stop this task?", "停止這個 task？"),
        ("What it already changed stays.", "已經改的內容會留著。"),
        ("No work", "沒有工作"),
        ("Done", "完成"),
        ("Failed", "失敗"),
        ("Stopped", "已停止"),
    ] {
        assert_eq!(translate_with(english, &HANT), chinese);
    }
    // Counts fill in, and a title stays as the bot wrote it.
    assert_eq!(translate_with("2 working", &HANT), "2 進行中");
    assert_eq!(translate_with("3 ahead", &HANT), "前面還有 3 件");
    let title = fill(&translate_with("Let \"{title}\" cut in", &HANT), &[("title", "Fix login")]);
    assert_eq!(title, "讓「Fix login」插隊");
}

#[test]
fn fallback_lines_read_in_traditional_chinese() {
    use crate::agent::fallback::Reason;
    use crate::tui::view::{rest_phrase, using_phrase};
    // The reasons `rest::record` rests an agent for, and none; a missing model or mode never rests one.
    let rests = [
        Reason::UsageLimit,
        Reason::OutOfCredits,
        Reason::RateLimited,
        Reason::Overloaded,
        Reason::SignedOut,
        Reason::ProviderAuth,
        Reason::NotStarting,
        Reason::Silent,
    ];
    for rest in rests.map(Some).into_iter().chain([None]) {
        let key = using_phrase(rest);
        assert_ne!(translate_with(&key, &HANT), key, "{rest:?}");
    }
    for reason in [Reason::UsageLimit, Reason::SignedOut] {
        assert_ne!(translate_with(rest_phrase(reason), &HANT), rest_phrase(reason), "{reason:?}");
    }
    let key = using_phrase(Some(Reason::SignedOut));
    let line = fill(&translate_with(&key, &HANT), &[("to", "Codex"), ("own", "Kimi Code (Work while traveling)")]);
    assert_eq!(line, "正在使用 Codex，Kimi Code (Work while traveling) 已登出");
}

#[test]
fn pairing_reads_pair_phone_like_the_other_apps() {
    use crate::tui::app::{ACTIONS, Action};
    let (label, _, _) =
        ACTIONS.iter().find(|(_, _, action)| *action == Action::Pair).expect("the palette pairs a phone");
    // The desktop tray and Settings › Computers use these same keys, so every client says the same words.
    assert_eq!(*label, "Pair phone…");
    assert_eq!(translate_with(label, &HANT), "配對手機…");
    assert_eq!(translate_with("Pair phone", &HANT), "配對手機");
    assert_eq!(
        translate_with("Scan with the Codync app, or open on the phone:", &HANT),
        "用 Codync App 掃描，或在手機上打開："
    );
}

#[test]
fn the_update_check_that_keeps_work_reads_translated() {
    assert_eq!(
        translate_with(
            "Version 2.57.0 is available: run codync-host update. Bots and threads won't be interrupted.",
            &HANS
        ),
        "已有 2.57.0：请运行 codync-host update。机器人和 thread 不会中断。"
    );
}
