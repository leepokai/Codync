import Testing
@testable import CodyncUI

@Test func usageChangesRefreshEveryProviderAndTheSummary() {
    #expect(Set(UsageWidgets.kinds) == ["CodyncUsage", "CodyncProviderUsage", "CodyncClaudeUsage", "CodyncCodexUsage"])
}
