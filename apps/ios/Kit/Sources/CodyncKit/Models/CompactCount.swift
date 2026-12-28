/// A count in a few characters: 812, 42.3k, 1.2M (a subagent's tokens, a thread's context).
func compactCount(_ n: Int64) -> String {
    guard n >= 1000 else { return String(n) }
    let (div, unit) = n < 1_000_000 ? (1000.0, "k") : (1_000_000.0, "M")
    let tenths = Int64((Double(n) / (div / 10)).rounded())
    guard tenths < 1000 else { return String(Int64((Double(n) / div).rounded())) + unit }
    return (tenths % 10 == 0 ? String(tenths / 10) : "\(tenths / 10).\(tenths % 10)") + unit
}
