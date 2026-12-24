import Foundation
import Observation
import UIKit

enum SyncBackend: String {
    case iCloudDrive = "iCloud Drive"
    case onDevice = "On Device"
}

struct ToastNotice: Identifiable, Equatable {
    let id = UUID()
    let message: String
    let canUndo: Bool
}

/// Persistent iOS store backed by `notes.json` in iCloud Drive (with automatic
/// local Documents fallback) and powered by the shared Rust `drift-core` library.
///
/// All reads and writes go through `NSFileCoordinator` so iOS downloads
/// ubiquitous files on demand and stays conflict-free with `drift --icloud` on macOS.
@MainActor
@Observable
final class NoteStore {
    nonisolated static let iCloudContainerID = "iCloud.com.drift.notes"
    nonisolated static let notesFilename = "notes.json"

    private(set) var allNotes: [DriftNote] = []
    private(set) var filteredNotes: [DriftNote] = []
    private(set) var filterPills: [DriftFilterPill] = []
    private(set) var totalWords: Int = 0
    private(set) var syncBackend: SyncBackend = .onDevice
    private(set) var lastSyncedAt: Date?
    private(set) var toast: ToastNotice?
    private(set) var clockTick: Int = 0

    var searchQuery: String = "" {
        didSet { refreshQuery() }
    }

    var activeFilter: String = "all" {
        didSet { refreshQuery() }
    }

    private var notesFileURL: URL
    private var lastDeleted: (note: DriftNote, index: Int)?
    private var toastTask: Task<Void, Never>?
    private var clockTask: Task<Void, Never>?
    private var metadataQuery: NSMetadataQuery?
    private var queryObservers: [NSObjectProtocol] = []

    init() {
        let localURL = Self.localNotesURL()
        self.notesFileURL = localURL
        loadInitialNotes()
        resolveStorageLocationAndObserve()
        startRelativeTimeTicker()
    }

    var storagePathDescription: String {
        switch syncBackend {
        case .iCloudDrive:
            return "iCloud Drive / Drift / notes.json"
        case .onDevice:
            return "On My iPhone / Drift / notes.json"
        }
    }

    // MARK: - Core Note Mutations (via Rust drift-core)

    func addNote(content: String) -> Bool {
        do {
            let result = try DriftCoreBridge.addNote(to: allNotes, content: content)
            allNotes = result.notes
            refreshQuery()
            persistNotes()
            triggerHaptic(.light)
            showToast("Note saved", canUndo: false)
            return true
        } catch {
            showToast(error.localizedDescription, canUndo: false)
            return false
        }
    }

    func updateNote(id: String, content: String) -> Bool {
        do {
            allNotes = try DriftCoreBridge.updateNote(in: allNotes, id: id, content: content)
            refreshQuery()
            persistNotes()
            triggerHaptic(.light)
            showToast("Note updated", canUndo: false)
            return true
        } catch {
            showToast(error.localizedDescription, canUndo: false)
            return false
        }
    }

    func togglePin(id: String) {
        do {
            let result = try DriftCoreBridge.togglePin(in: allNotes, id: id)
            allNotes = result.notes
            refreshQuery()
            persistNotes()
            triggerHaptic(.light)
            showToast(result.pinned ? "Note pinned" : "Note unpinned", canUndo: false)
        } catch {
            showToast(error.localizedDescription, canUndo: false)
        }
    }

    func deleteNote(id: String) {
        do {
            let result = try DriftCoreBridge.deleteNote(in: allNotes, id: id)
            allNotes = result.notes
            lastDeleted = (result.removed, result.index)
            refreshQuery()
            persistNotes()
            triggerHaptic(.medium)
            showToast("Note deleted", canUndo: true, durationSeconds: 5.0)
        } catch {
            showToast(error.localizedDescription, canUndo: false)
        }
    }

    func undoDelete() {
        guard let deleted = lastDeleted else { return }
        do {
            allNotes = try DriftCoreBridge.restoreNote(deleted.note, at: deleted.index, into: allNotes)
            lastDeleted = nil
            refreshQuery()
            persistNotes()
            triggerHaptic(.light)
            showToast("Restored deleted note", canUndo: false)
        } catch {
            showToast(error.localizedDescription, canUndo: false)
        }
    }

    func copyNote(_ note: DriftNote) {
        UIPasteboard.general.string = note.content
        triggerHaptic(.light)
        showToast("Copied to clipboard", canUndo: false)
    }

    func toggleFilter(_ id: String) {
        if activeFilter == id && id != "all" {
            activeFilter = "all"
        } else {
            activeFilter = id
        }
        triggerHaptic(.selection)
    }

    // MARK: - Export & Import (via Rust drift-core)

    func exportMarkdown(filteredOnly: Bool) throws -> String {
        let source = filteredOnly ? filteredNotes : allNotes
        return try DriftCoreBridge.exportMarkdown(notes: source)
    }

    func exportJSONBackup() throws -> String {
        try DriftCoreBridge.exportJSONBackup(notes: allNotes)
    }

    func importJSONBackup(from url: URL) {
        let accessed = url.startAccessingSecurityScopedResource()
        defer {
            if accessed { url.stopAccessingSecurityScopedResource() }
        }
        do {
            let raw = try String(contentsOf: url, encoding: .utf8)
            let result = try DriftCoreBridge.importJSONBackup(existing: allNotes, incomingJSON: raw)
            allNotes = result.notes
            refreshQuery()
            persistNotes()
            let noun = result.added == 1 ? "note" : "notes"
            showToast("Imported \(result.added) \(noun)", canUndo: false)
        } catch {
            showToast(error.localizedDescription, canUndo: false)
        }
    }

    // MARK: - Persistence & iCloud Drive Sync

    func syncNow(showFeedback: Bool = false) {
        let url = notesFileURL
        Task.detached(priority: .userInitiated) {
            let text = Self.coordinatedReadString(at: url)
            await MainActor.run {
                self.applyReloadedText(text, showFeedback: showFeedback)
            }
        }
    }

    private func loadInitialNotes() {
        let text = Self.coordinatedReadString(at: notesFileURL)
        do {
            let seedIfMissing = (text == nil)
            allNotes = try DriftCoreBridge.parseOrSeedNotes(rawJSON: text, seedIfEmpty: seedIfMissing)
            refreshQuery()
            if seedIfMissing {
                persistNotes()
            }
            lastSyncedAt = Date()
        } catch {
            allNotes = []
            refreshQuery()
        }
    }

    private func resolveStorageLocationAndObserve() {
        // Apple recommends resolving `url(forUbiquityContainerIdentifier:)` off the main thread.
        Task.detached(priority: .utility) {
            let fm = FileManager.default
            guard let container = fm.url(forUbiquityContainerIdentifier: Self.iCloudContainerID) else {
                return
            }
            let docsDir = container.appendingPathComponent("Documents", isDirectory: true)
            try? fm.createDirectory(at: docsDir, withIntermediateDirectories: true)
            let cloudFileURL = docsDir.appendingPathComponent(Self.notesFilename)

            // Trigger iCloud download if the file exists in the cloud as a placeholder
            try? fm.startDownloadingUbiquitousItem(at: cloudFileURL)
            let cloudText = Self.coordinatedReadString(at: cloudFileURL)

            await MainActor.run {
                let previousNotes = self.allNotes
                self.notesFileURL = cloudFileURL
                self.syncBackend = .iCloudDrive

                if let cloudText, !cloudText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                    if let parsed = try? DriftCoreBridge.parseOrSeedNotes(rawJSON: cloudText, seedIfEmpty: false) {
                        self.allNotes = parsed
                        self.refreshQuery()
                    }
                } else if !previousNotes.isEmpty {
                    // First time enabling iCloud Drive: migrate existing local notes up to iCloud
                    self.persistNotes()
                }
                self.lastSyncedAt = Date()
                self.startMetadataQuery()
            }
        }
    }

    private func startMetadataQuery() {
        stopMetadataQuery()
        let query = NSMetadataQuery()
        query.searchScopes = [NSMetadataQueryUbiquitousDocumentsScope]
        query.predicate = NSPredicate(format: "%K == %@", NSMetadataItemFSNameKey, Self.notesFilename)

        let center = NotificationCenter.default
        let names: [Notification.Name] = [
            .NSMetadataQueryDidFinishGathering,
            .NSMetadataQueryDidUpdate
        ]
        for name in names {
            let obs = center.addObserver(forName: name, object: query, queue: .main) { [weak self] _ in
                Task { @MainActor in
                    self?.syncNow(showFeedback: false)
                }
            }
            queryObservers.append(obs)
        }
        metadataQuery = query
        query.start()
    }

    private func stopMetadataQuery() {
        metadataQuery?.stop()
        metadataQuery = nil
        for obs in queryObservers {
            NotificationCenter.default.removeObserver(obs)
        }
        queryObservers.removeAll()
    }

    private func applyReloadedText(_ text: String?, showFeedback: Bool) {
        guard let text, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
            if showFeedback {
                showToast("Notes are up to date", canUndo: false)
            }
            return
        }
        guard let reloaded = try? DriftCoreBridge.parseOrSeedNotes(rawJSON: text, seedIfEmpty: false) else {
            return
        }
        lastSyncedAt = Date()
        if reloaded != allNotes {
            allNotes = reloaded
            refreshQuery()
            showToast("Synced notes from \(syncBackend.rawValue)", canUndo: false)
        } else if showFeedback {
            showToast("Up to date (\(syncBackend.rawValue))", canUndo: false)
        }
    }

    private func persistNotes() {
        guard let pretty = try? DriftCoreBridge.serializeNotes(allNotes) else { return }
        let url = notesFileURL
        lastSyncedAt = Date()
        Task.detached(priority: .utility) {
            Self.coordinatedWriteString(pretty, to: url)
        }
    }

    nonisolated private static func localNotesURL() -> URL {
        let fm = FileManager.default
        let docs = fm.urls(for: .documentDirectory, in: .userDomainMask).first
            ?? fm.temporaryDirectory
        try? fm.createDirectory(at: docs, withIntermediateDirectories: true)
        return docs.appendingPathComponent(notesFilename)
    }

    nonisolated private static func coordinatedReadString(at url: URL) -> String? {
        let coordinator = NSFileCoordinator(filePresenter: nil)
        var coordinationError: NSError?
        var result: String?
        coordinator.coordinate(readingItemAt: url, options: [], error: &coordinationError) { readURL in
            result = try? String(contentsOf: readURL, encoding: .utf8)
        }
        return result
    }

    nonisolated private static func coordinatedWriteString(_ text: String, to url: URL) {
        let fm = FileManager.default
        try? fm.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
        let coordinator = NSFileCoordinator(filePresenter: nil)
        var coordinationError: NSError?
        coordinator.coordinate(writingItemAt: url, options: .forReplacing, error: &coordinationError) { writeURL in
            try? text.write(to: writeURL, atomically: true, encoding: .utf8)
        }
    }

    // MARK: - Derived Stream Query & Timers

    private func refreshQuery() {
        do {
            let snapshot = try DriftCoreBridge.queryStream(
                notes: allNotes,
                filter: activeFilter,
                searchQuery: searchQuery
            )
            filteredNotes = snapshot.filtered
            filterPills = snapshot.pills
            totalWords = snapshot.totalWords
            if snapshot.effectiveFilter != activeFilter {
                activeFilter = snapshot.effectiveFilter
            }
        } catch {
            filteredNotes = allNotes
        }
    }

    func showToast(_ message: String, canUndo: Bool, durationSeconds: Double = 3.0) {
        toastTask?.cancel()
        toast = ToastNotice(message: message, canUndo: canUndo)
        toastTask = Task { [weak self] in
            try? await Task.sleep(nanoseconds: UInt64(durationSeconds * 1_000_000_000))
            guard !Task.isCancelled else { return }
            self?.toast = nil
        }
    }

    private func startRelativeTimeTicker() {
        clockTask?.cancel()
        clockTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 60_000_000_000)
                guard !Task.isCancelled else { break }
                self?.clockTick &+= 1
            }
        }
    }

    private enum HapticStyle {
        case light, medium, selection
    }

    private func triggerHaptic(_ style: HapticStyle) {
        switch style {
        case .light:
            UIImpactFeedbackGenerator(style: .light).impactOccurred()
        case .medium:
            UIImpactFeedbackGenerator(style: .medium).impactOccurred()
        case .selection:
            UISelectionFeedbackGenerator().selectionChanged()
        }
    }
}
