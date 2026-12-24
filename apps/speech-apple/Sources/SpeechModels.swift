import Foundation
import Network
import Speech

@available(macOS 26, *)
extension SpeechLanguage {
    /// Gets the model that hears this language onto the device, where it isn't yet: the system downloads it, shares it
    /// between apps and keeps it up to date. `downloading` runs as it comes, with how much is here (0…1), or nil until
    /// that's known; it doesn't run for a model already here. Cancelling the task stops the download.
    public func prepare(downloading: @escaping @MainActor (Double?) -> Void) async throws {
        do {
            let request = try await AssetInventory.assetInstallationRequest(supporting: [module])
            // An app may only hold a few languages at once.
            for other in await AssetInventory.reservedLocales where other.identifier(.bcp47) != locale.identifier(.bcp47) {
                await AssetInventory.release(reservedLocale: other)
            }
            if let request { try await install(request, downloading) }
        } catch {
            try Task.checkCancellation()
            // The system tries one that failed again later, by itself.
            log.error("speech model: \(error.localizedDescription, privacy: .public)")
            throw await Self.isOnline ? SpeechFailure.download : .offline
        }
        guard await AssetInventory.status(forModules: [module]) == .installed else { throw SpeechFailure.language }
    }

    private func install(_ request: AssetInstallationRequest, _ downloading: @escaping @MainActor (Double?) -> Void) async throws {
        guard await Self.isOnline else { throw SpeechFailure.offline }
        let progress = request.progress
        let watch = Task { @MainActor in
            downloading(nil)
            var here = 0.0
            while !Task.isCancelled {
                if progress.fractionCompleted > here {
                    here = progress.fractionCompleted
                    downloading(here)
                }
                try? await Task.sleep(for: .milliseconds(250))
            }
        }
        defer { watch.cancel() }
        try await withTaskCancellationHandler {
            try await request.downloadAndInstall()
        } onCancel: {
            // Neither the task nor its progress stops the download: only no longer asking for the language does.
            Task { await AssetInventory.release(reservedLocale: locale) }
        }
    }

    private static var isOnline: Bool {
        get async {
            for await path in NWPathMonitor() { return path.status != .unsatisfied }
            return false
        }
    }
}
