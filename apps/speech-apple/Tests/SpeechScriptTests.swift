import Testing
@testable import CodyncSpeech

/// Everyday words the system's conversion gets wrong come out as Taiwan writes them.
@Test(arguments: [
    ("为了解决这个问题，我说明了两次", "為了解決這個問題，我說明了兩次"),
    ("字典里、文件夹里和 GitHub 里都有", "字典裡、文件夾裡和 GitHub 裡都有"),
    ("下周日开周会，每周跑五公里", "下週日開週會，每週跑五公里"),
    ("这只狗只是饿了，那两只猫也是", "這隻狗只是餓了，那兩隻貓也是"),
    ("启动后重复用旧账号回复他", "啟動後重複用舊帳號回覆他"),
    ("绘制图表，录制屏幕，定制制程", "繪製圖表，錄製屏幕，定製製程"),
    ("沉默很久，回圈里有递回", "沉默很久，迴圈裡有遞迴"),
    ("方面包括备注和标注，一并处理", "方面包括備註和標註，一併處理"),
    ("洗发水、泡面、松饼、咸酥鸡和姜茶", "洗髮水、泡麵、鬆餅、鹹酥雞和薑茶"),
    ("喂，你好，干嘛点赞", "喂，你好，幹嘛點讚"),
    ("精准校准，企划划线，可能干扰", "精準校準，企劃劃線，可能干擾"),
])
func everydayWordsComeOutTraditional(heard: String, shown: String) {
    #expect(SpeechScript.traditionalChinese.written(heard) == shown)
}

/// The same characters stay where they make another word.
@Test(arguments: [
    ("控制程序的强制备份", "控制程序的強制備份"),
    ("恢复选项，恢复用户，统一并且", "恢復選項，恢復用戶，統一並且"),
    ("愿意面对这方面团队的事", "願意面對這方面團隊的事"),
    ("关注明天的会，丢掉发票", "關注明天的會，丟掉發票"),
    ("四周都有人，周先生去克里斯家", "四周都有人，周先生去克里斯家"),
    ("这只是证书签名，这一发现很重要", "這只是證書簽名，這一發現很重要"),
    ("每日游泳，制定制度，衣服很干净", "每日游泳，制定制度，衣服很乾淨"),
])
func otherWordsStay(heard: String, shown: String) {
    #expect(SpeechScript.traditionalChinese.written(heard) == shown)
}

/// Latin words and numbers get a space on both sides, Chinese punctuation none, and 三点 isn't a time of day in digits.
@Test(arguments: [
    ("帮我把这个 pull request合并到 main ，再跑3个测试", "帮我把这个 pull request 合并到 main，再跑 3 个测试"),
    ("我有 3:00要说", "我有 3 点要说"),
    ("下午 3:30开会， Codync会提醒", "下午 3:30 开会，Codync 会提醒"),
])
func spacesAndNumbersAreTidied(heard: String, shown: String) {
    #expect(SpeechScript.simplifiedChinese.written(heard) == shown)
}

@Test func japaneseHasNoSpacesAroundNumbersAndLatinWords() {
    #expect(SpeechScript.japanese.written("明日の 3時までに GitHubの PRを見て") == "明日の3時までにGitHubのPRを見て")
}
