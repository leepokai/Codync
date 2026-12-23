import Foundation

/// How the Chinese and Japanese that `SpeechTranscriber` writes are shown: it leaves a space before every number and Latin
/// word, and none after.
enum SpeechScript {
    case simplifiedChinese
    /// As Taiwan writes it, from the recognizer's Simplified.
    case traditionalChinese
    case japanese

    /// What `SpeechTranscriber` writes in `locale` needs, nil for nothing.
    init?(writtenIn locale: Locale) {
        switch (locale.language.languageCode, locale.language.script) {
        case (.chinese, .hanTraditional), (.cantonese, .hanTraditional): self = .traditionalChinese
        case (.chinese, _), (.cantonese, _): self = .simplifiedChinese
        case (.japanese, _): self = .japanese
        default: return nil
        }
    }

    func written(_ text: String) -> String {
        switch self {
        case .simplifiedChinese: Self.chinese.reduce(text) { $1.applied(to: $0) }
        case .traditionalChinese: Self.traditional(Self.chinese.reduce(text) { $1.applied(to: $0) })
        case .japanese: Self.unspaced.applied(to: text)
        }
    }

    private static let unspaced = Rule("(?<=[\\p{Han}\\p{Hiragana}\\p{Katakana}ー、。！？]) +(?=[\\p{Latin}\\d])", "")

    private static let chinese = [
        // 三点 is written 3:00, in "three points" as in "three o'clock".
        Rule("(?<![\\d:.])(\\d{1,2}):00(?![\\d:])", "$1点"),
        // No spaces around Chinese punctuation, and one on each side of a Latin word or a number.
        Rule(" +(?=[，。！？、；：」』）])|(?<=[，。！？、；：「『（]) +", ""),
        Rule("(?<=[\\p{Latin}\\d%])(?=\\p{Han})|(?<=\\p{Han})(?=[\\p{Latin}\\d])", " "),
    ]

    private static func traditional(_ simplified: String) -> String {
        // The system's conversion goes by phrase (头发 → 頭髮, 开发 → 開發), but turns every 沉 into 沈 and 为了解决 into
        // 為瞭解決: these two are the same in both scripts, so they stay out of it.
        let hidden = unchanged.reduce(simplified) { $0.replacingOccurrences(of: $1.character, with: $1.stand) }
        let converted = hidden.applyingTransform(StringTransform("Hans-Hant"), reverse: false) ?? hidden
        let shown = unchanged.reduce(converted) { $0.replacingOccurrences(of: $1.stand, with: $1.character) }
        return fixes.reduce(shown) { $1.applied(to: $0) }
    }

    private static let unchanged = [(character: "沉", stand: "\u{E000}"), (character: "了", stand: "\u{E001}")]

    /// What the system's conversion gets wrong in everyday words. One character has several Traditional forms, so each is
    /// changed only where the characters next to it leave no other reading: 制程 → 製程, but 控制程式.
    private static let fixes = [
        Rule("啓", "啟"), Rule("賬", "帳"),
        // 房間里, GitHub 里 → 裡, but 公里, 三里, 里程, and names (克里斯, 佛羅里達).
        Rule("(?<=嘴巴|[表規風價]格|[\\p{Latin}」）]|\\p{Latin} )里|(?<=\\p{Han})(?<![公英鄰鄉故\\d一二三四五六七八九十百千萬兩幾半])"
            + "(?<![阿克斯布馬巴加哈拉亨亞羅維比米尼卡多蒂特德伊薩格普莫塔帕波托貝瑪費佛希喬安艾埃奧蘇魯凱科達雷萊朱提切查弗梅])里(?![程長民])", "裡"),
        // 下周, 周日 → 週, but 周圍, and 四周 (all around) unless it counts weeks.
        Rule("(?<=[上下每這那兩一二三五六七八九十幾數隔半雙單整本\\d]|\\d |[第三]四)周(?![圍邊遭到全密詳旋折知傑長])"
            + "|周(?=[日天會報次休年])", "週"),
        // 這只狗, 犬只 → 隻, but 這只是.
        Rule("(?<=[這那每整一兩三四五六七八九十幾\\d]|\\d )只(?=[小大黑白黃花老]?[狗貓鳥雞鴨鵝豬牛羊馬兔鼠虎獅熊猴蟲蛙龜蛇蝦蟹蜂蝶蚊手腳眼耳鞋襪])"
            + "|(?<=犬)只", "隻"),
        // 重復 → 重複, 反復 → 反覆; 回復 stays where a state comes back, and answers otherwise.
        Rule("(?<=[重繁])復|(?<![恢康回修報往光平收反答])復(?=[用合選審檢查習本述寫試診賽])", "複"),
        Rule("(?<=[反答])復|(?<=回)復(?![原正到健平成以])", "覆"),
        // 繪制, 制程 → 製, but 控制程式, 制定制度, 自制力.
        Rule("(?<=[繪客錄研監調印縫精燒醃仿木])制(?![度約式服裁])|(?<=[定配])制(?![度約式服裁定])|(?<=(?<!來)自)制(?![度約式服裁力能])"
            + "|(?<![控限體機強管節牽抑規法編建學])制(?=[程備冰藥])", "製"),
        // 泡面 → 麵, but 裡面糊掉, 方面團隊. The other way, 方麵包括 → 面.
        Rule("(?<=[泡吃煮拌碗杯肉龍利便食仔醬削]|吃完)面(?![對前試談板試向臨積])"
            + "|(?<![裡外上下對前後門方畫表全當見介頁])面(?=攤|糊|店|團(?![隊體結員購]))|(?<=[仔腸腳油])面(?=線)", "麵"),
        Rule("麵(?=包[括含圍裹])", "面"),
        // 洗發 → 髮, but 丟掉發票. The other way, 這一髮展 → 發.
        Rule("(?<=[洗脫吹剪])發(?![票現布佈送生給出])|(?<=掉)發(?![票現布佈送生給出起])|(?<=銀)發(?!放)|發(?=[絲際蠟夾尾](?!款))", "髮"),
        Rule("(?<=散)髮|(?<=(?<!千鈞|牽)一)髮(?!千鈞)", "發"),
        // 乾嘛 → 幹, 幹擾 → 干.
        Rule("乾(?=嘛|活|架)|(?<=不)乾(?=了)|(?<=軀)乾", "幹"), Rule("幹(?=擾)", "干"),
        // 標注 → 註, but 關注明天.
        Rule("(?<=[標備批])注(?![意重入射定])|(?<![關專投下灌傾加])注(?=[釋明腳記])", "註"),
        // 一並 → 併, but 統一並且, 並購買. The other way, 併發展 → 並.
        Rule("(?<=(?<!統)一)並(?![且不沒非])|(?<=[兼歸])並|並(?=購(?![買入物置票]))", "併"),
        Rule("併(?=發[展佈布送現生出行表起揮動])", "並"),
        Rule("回(?=圈|避|旋)|(?<=[巡輪])回|(?<=遞)回(?![來去給])", "迴"),
        Rule("余(?=弦|數|下)|(?<=[冗富課])余", "餘"),
        Rule("(?<=[校瞄精])准|准(?=則|心|點)", "準"),
        Rule("(?<=[企刻])划|划(?=線|重|掉)", "劃"),
        Rule("(?<=[蓬寬])松|松(?=餅|開|懈|口)", "鬆"),
        Rule("衝(?=泡|水|咖|澡|走|一[杯壺]|刷(?!新))|(?<=對)衝", "沖"),
        Rule("咸(?=[魚味酥蛋的淡])|(?<=[太很好點不偏])咸", "鹹"),
        Rule("姜(?=[茶母黃絲片汁湯餅])|(?<=[老蔥嫩])姜", "薑"),
        Rule("卷(?=餅)|(?<=壽司|花)卷", "捲"),
        Rule("贊(?![成同助許])", "讚"),
        Rule("(?<=[鄰旅寒])捨", "舍"),
        Rule("(?<=行事|農)歷", "曆"), Rule("(?<=[書牙])簽(?![名字署章約發到核收訂])", "籤"),
        Rule("(?<=煙)鬥|鬥(?=篷)|(?<![戰奮爭搏格])鬥(?=六)", "斗"),
        Rule("托(?=管)", "託"), Rule("(?<!慶)幸(?=存)", "倖"), Rule("惡(?=心)", "噁"), Rule("咨(?=詢)", "諮"),
        Rule("(?<=抵)御", "禦"), Rule("傢(?=具)", "家"), Rule("(?<=必)鬚", "須"), Rule("(?<=方)嚮", "向"),
        Rule("(?<=介)繫", "系"), Rule("系(?=鞋帶|安全帶)", "繫"), Rule("(?<=字母)后", "後"), Rule("(?<=世界)杯", "盃"),
        Rule("(?<=日)游(?!泳)", "遊"),
        // 餵 is to feed, 喂 the greeting on the phone.
        Rule("餵(?=[，。！？,!? ]|[你您]好|$)", "喂"),
    ]
}

/// Every match of a pattern, replaced.
private struct Rule: Sendable {
    private let pattern: NSRegularExpression
    private let replacement: String

    init(_ pattern: String, _ replacement: String) {
        // The patterns are the constants above; the tests convert text through every one of them.
        self.pattern = try! NSRegularExpression(pattern: pattern)
        self.replacement = replacement
    }

    func applied(to text: String) -> String {
        pattern.stringByReplacingMatches(in: text, range: NSRange(text.startIndex..., in: text), withTemplate: replacement)
    }
}
