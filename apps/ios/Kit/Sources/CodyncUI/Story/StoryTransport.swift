#if DEBUG
import CodyncKit
import Foundation

/// The link to a computer of a `UIStory`: always up, with everything said from the start.
struct StoryTransport: HostTransport {
    let computer: StoryComputer

    func call(_ method: String, body: Data, timeout: TimeInterval) async throws -> Data {
        let asked = try JSONDecoder().decode([String: JSONValue].self, from: body)
        guard let answer = computer.answer(method, asked) else {
            await UIStory.report("The UI story has no answer to \(method) \(JSONValue.object(asked).text): add it (docs/guides/ui-screenshots.md)")
            throw HostError.unreachable
        }
        // A computer takes a while to keep a key: what the form shows meanwhile is what this probe looks at.
        if method == "setLoginProfileKeys" { try? await Task.sleep(for: .seconds(3)) }
        return try JSONEncoder().encode(answer)
    }

    func stream(_ request: HostStreamRequest) -> AsyncThrowingStream<Data, Error> {
        AsyncThrowingStream { said in
            guard case .events = request else { return }
            do {
                for event in computer.events { said.yield(try JSONEncoder().encode(event)) }
            } catch {
                said.finish(throwing: error)
            }
        }
    }

    func states() -> AsyncStream<LinkState> {
        AsyncStream { $0.yield(.ready(.direct)) }
    }
}

/// Turns every web request away at once, so no picture depends on what a server says, or on how fast.
final class StoryOffline: URLProtocol {
    override static func canInit(with request: URLRequest) -> Bool { true }
    override static func canonicalRequest(for request: URLRequest) -> URLRequest { request }
    override func startLoading() { client?.urlProtocol(self, didFailWithError: URLError(.notConnectedToInternet)) }
    override func stopLoading() {}
}
#endif
