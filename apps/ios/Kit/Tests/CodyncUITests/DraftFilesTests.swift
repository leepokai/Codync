import CodyncKit
import Foundation
import Testing
@testable import CodyncUI

@MainActor @Test func aDraftsFilesComeBackAfterReopeningAndGoWithItsMessage() async throws {
    let (storage, suite) = context()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let computer = randomComputer("Mac")
    let folder = storage.draftFilesFolder(computer.id)
    let photo = OutgoingFile(name: "photo.jpg", data: Data("jpeg".utf8))
    let notes = OutgoingFile(name: "notes.txt", data: Data("notes".utf8))
    let store = BotStore(computer: computer, storage: storage) { _ in FakeRemote(.connecting) }
    store.setComposerDraft("Look at these", for: "first")
    store.addComposerFiles([photo], for: "first")
    store.addComposerFiles([notes], for: "first/artifact/a1")
    // Each draft's copies are written on their own, in no order.
    #expect(await until { [photo, notes].allSatisfy { FileManager.default.fileExists(atPath: folder.appending(path: $0.id.uuidString).path()) } })
    store.retire()

    let reopened = BotStore(computer: computer, storage: storage) { _ in FakeRemote(.connecting) }
    defer { reopened.retire() }
    let back = reopened.composerFiles(for: "first")
    #expect(back.map(\.id) == [photo.id])
    #expect(back.first?.name == "photo.jpg")
    #expect(back.first?.data == photo.data)
    #expect(reopened.composerFiles(for: "first/artifact/a1").map(\.id) == [notes.id])

    // Deleting the bot takes its chat's and its artifacts' files, copies included.
    reopened.removeComposerDrafts(for: "first")
    #expect(reopened.composerFiles(for: "first").isEmpty)
    #expect(storage.composerDraftFiles[computer.id] == nil)
    #expect(await until { !FileManager.default.fileExists(atPath: folder.appending(path: photo.id.uuidString).path()) })
}

@MainActor @Test func aDraftFileWhoseCopyIsGoneIsLeftOut() async throws {
    let (storage, suite) = context()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let computer = randomComputer("Mac")
    let folder = storage.draftFilesFolder(computer.id)
    let kept = OutgoingFile(name: "a.png", data: Data("a".utf8))
    let gone = OutgoingFile(name: "b.png", data: Data("b".utf8))
    let store = BotStore(computer: computer, storage: storage) { _ in FakeRemote(.connecting) }
    store.addComposerFiles([kept, gone], for: "first")
    #expect(await until { FileManager.default.fileExists(atPath: folder.appending(path: gone.id.uuidString).path()) })
    store.retire()
    try FileManager.default.removeItem(at: folder.appending(path: gone.id.uuidString))

    let reopened = BotStore(computer: computer, storage: storage) { _ in FakeRemote(.connecting) }
    defer { reopened.retire() }
    #expect(reopened.composerFiles(for: "first").map(\.id) == [kept.id])
    #expect(storage.composerDraftFiles[computer.id]?["first"]?.map(\.id) == [kept.id])
    storage.erase()
    #expect(!FileManager.default.fileExists(atPath: folder.path()))
}

@MainActor @Test func sendingADraftSendsItsFilesAndClearsThem() async throws {
    let (storage, suite) = context()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let fake = FakeRemote(.ready(.direct))
    let store = BotStore(computer: randomComputer("Mac"), storage: storage) { _ in fake }
    defer { store.retire() }
    store.setActive(true)
    #expect(await until { await fake.subscribed })
    await fake.emit(botEvent("first", name: "First", rev: 1))
    #expect(await until { store.connection == .online })
    store.addComposerFiles([OutgoingFile(name: "a.png", data: Data("a".utf8))], for: "first")
    #expect(store.sendComposerDraft(to: "first"))
    #expect(store.composerFiles(for: "first").isEmpty)
    #expect(store.chat("first").last?.data.attachments?.map(\.name) == ["a.png"])
}

@MainActor @Test func aRemovedDraftFileStaysGoneAfterReopening() async throws {
    let (storage, suite) = context()
    defer { storage.erase(); UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
    let computer = randomComputer("Mac")
    let folder = storage.draftFilesFolder(computer.id)
    let kept = OutgoingFile(name: "a.png", data: Data("a".utf8))
    let removed = OutgoingFile(name: "b.png", data: Data("b".utf8))
    let store = BotStore(computer: computer, storage: storage) { _ in FakeRemote(.connecting) }
    store.addComposerFiles([kept, removed], for: "first")
    #expect(await until { FileManager.default.fileExists(atPath: folder.appending(path: removed.id.uuidString).path()) })
    store.removeComposerFile(removed.id, for: "first")
    #expect(await until { !FileManager.default.fileExists(atPath: folder.appending(path: removed.id.uuidString).path()) })
    store.retire()

    let reopened = BotStore(computer: computer, storage: storage) { _ in FakeRemote(.connecting) }
    defer { reopened.retire() }
    #expect(reopened.composerFiles(for: "first").map(\.id) == [kept.id])
}
