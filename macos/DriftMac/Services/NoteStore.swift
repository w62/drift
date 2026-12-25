import AppKit
import Foundation
import Observation

enum SyncState: Equatable {
    case localOnly
    case syncing
    case synced(Date)
    case error(String)

    var label: String {
        switch self {
        case .localOnly: return "Local Only"
        case .syncing: return "Syncing…"
        case .synced: return "Synced"
        case .error: return "Sync Offline"
        }
    }

    var systemImage: String {
        switch self {
        case .localOnly: return "internaldrive"
        case .syncing: return "arrow.triangle.2.circlepath"
        case .synced: return "checkmark.icloud"
        case .error: return "exclamationmark.icloud"
        }
    }
}

struct ToastNotice: Identifiable, Equatable {
    let id = UUID()
    let message: String
    let canUndo: Bool
}

private struct SyncCursorFile: Codable {
    var lastSyncAt: String?
}

/// Local-first macOS note store powered by `DriftCore.xcframework` with
/// Option 1 HTTP delta synchronization against `drift-sync` (`POST /sync`).
@MainActor
@Observable
final class NoteStore {
    private static let syncURLKey = "drift_sync_url"
    private static let syncTokenKey = "drift_sync_token"
    private static let customPathKey = "drift_local_notes_path"

    private(set) var allNotes: [DriftNote] = []
    private(set) var filteredNotes: [DriftNote] = []
    private(set) var filterPills: [DriftFilterPill] = []
    private(set) var totalActiveNotes: Int = 0
    private(set) var totalWords: Int = 0
    private(set) var syncState: SyncState = .localOnly
    private(set) var toast: ToastNotice?
    private(set) var clockTick: Int = 0

    var searchQuery: String = "" {
        didSet { refreshQuery() }
    }

    var activeFilter: String = "all" {
        didSet { refreshQuery() }
    }

    var syncServerURL: String {
        didSet {
            UserDefaults.standard.set(syncServerURL, forKey: Self.syncURLKey)
            if syncServerURL.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                syncState = .localOnly
            }
        }
    }

    var syncBearerToken: String {
        didSet {
            UserDefaults.standard.set(syncBearerToken, forKey: Self.syncTokenKey)
        }
    }

    private(set) var notesFileURL: URL
    private var syncCursor: String?
    private var lastDeletedID: String?
    private var isSyncInFlight = false
    private var toastTask: Task<Void, Never>?
    private var autoSyncTask: Task<Void, Never>?
    private var clockTask: Task<Void, Never>?

    init() {
        let savedURL = UserDefaults.standard.string(forKey: Self.syncURLKey) ?? ""
        let savedToken = UserDefaults.standard.string(forKey: Self.syncTokenKey) ?? ""
        self.syncServerURL = savedURL
        self.syncBearerToken = savedToken
        self.notesFileURL = Self.resolveNotesFileURL()

        loadFromDisk()
        startBackgroundTimers()

        if !savedURL.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            Task { await syncNow(manual: false) }
        }
    }

    var canUndoDelete: Bool {
        lastDeletedID != nil
    }

    // MARK: - Core Note Mutations (via Rust drift-core)

    @discardableResult
    func addNote(content: String) -> Bool {
        do {
            let result = try DriftCoreBridge.addNote(to: allNotes, content: content)
            allNotes = result.notes
            refreshQuery()
            persistAndTriggerSync()
            showToast("Note saved", canUndo: false)
            return true
        } catch {
            showToast(error.localizedDescription, canUndo: false)
            return false
        }
    }

    @discardableResult
    func updateNote(id: String, content: String) -> Bool {
        do {
            allNotes = try DriftCoreBridge.updateNote(in: allNotes, id: id, content: content)
            refreshQuery()
            persistAndTriggerSync()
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
            persistAndTriggerSync()
            showToast(result.pinned ? "Note pinned" : "Note unpinned", canUndo: false)
        } catch {
            showToast(error.localizedDescription, canUndo: false)
        }
    }

    func deleteNote(id: String) {
        do {
            let result = try DriftCoreBridge.deleteNote(in: allNotes, id: id)
            allNotes = result.notes
            lastDeletedID = result.deletedId
            refreshQuery()
            persistAndTriggerSync()
            showToast("Note deleted", canUndo: true, durationSeconds: 5.0)
        } catch {
            showToast(error.localizedDescription, canUndo: false)
        }
    }

    func undoDelete() {
        guard let id = lastDeletedID else { return }
        do {
            allNotes = try DriftCoreBridge.restoreNote(in: allNotes, id: id)
            lastDeletedID = nil
            refreshQuery()
            persistAndTriggerSync()
            showToast("Restored deleted note", canUndo: false)
        } catch {
            showToast(error.localizedDescription, canUndo: false)
        }
    }

    func copyNote(_ note: DriftNote) {
        let pb = NSPasteboard.general
        pb.clearContents()
        pb.setString(note.content, forType: .string)
        showToast("Copied to clipboard", canUndo: false)
    }

    func selectFilter(_ id: String) {
        activeFilter = id
    }

    func toggleTagFilter(_ tag: String) {
        activeFilter = (activeFilter == tag) ? "all" : tag
    }

    // MARK: - Option 1 HTTP Sync (`POST /sync`)

    func syncNow(manual: Bool = true) async {
        let base = syncServerURL.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !base.isEmpty else {
            syncState = .localOnly
            if manual {
                showToast("Configure a drift-sync server URL in Settings (⌘,)", canUndo: false)
            }
            return
        }
        guard !isSyncInFlight else { return }
        isSyncInFlight = true
        syncState = .syncing
        defer { isSyncInFlight = false }

        do {
            let cleanBase = base.hasSuffix("/") ? String(base.dropLast()) : base
            guard let endpoint = URL(string: "\(cleanBase)/sync") else {
                throw DriftCoreError.rustError("Invalid sync server URL.")
            }

            let syncReq = try DriftCoreBridge.buildSyncRequest(notes: allNotes, since: syncCursor)
            let bodyData = try JSONEncoder().encode(syncReq)

            var request = URLRequest(url: endpoint)
            request.httpMethod = "POST"
            request.timeoutInterval = 10
            request.setValue("application/json", forHTTPHeaderField: "Content-Type")
            let token = syncBearerToken.trimmingCharacters(in: .whitespacesAndNewlines)
            if !token.isEmpty {
                request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
            }
            request.httpBody = bodyData

            let (data, response) = try await URLSession.shared.data(for: request)
            guard let http = response as? HTTPURLResponse else {
                throw DriftCoreError.rustError("Unexpected network response.")
            }
            guard (200..<300).contains(http.statusCode) else {
                let serverMsg = String(data: data, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                throw DriftCoreError.rustError("HTTP \(http.statusCode)\(serverMsg.isEmpty ? "" : ": \(serverMsg)")")
            }

            guard let responseJSON = String(data: data, encoding: .utf8) else {
                throw DriftCoreError.decodingFailed("Sync response was not UTF-8.")
            }

            // Re-merge against the latest `allNotes` so concurrent edits are never lost
            let outcome = try DriftCoreBridge.applySyncResponse(notes: allNotes, responseJSON: responseJSON)
            allNotes = outcome.notes
            syncCursor = outcome.serverTime
            saveSyncCursor()
            persistOnly()
            refreshQuery()
            syncState = .synced(Date())

            if outcome.appliedRemote > 0 {
                let noun = outcome.appliedRemote == 1 ? "update" : "updates"
                showToast("Synced (\(outcome.appliedRemote) remote \(noun))", canUndo: false)
            } else if manual {
                showToast("Up to date", canUndo: false)
            }
        } catch {
            syncState = .error(error.localizedDescription)
            if manual {
                showToast("Sync failed: \(error.localizedDescription)", canUndo: false, durationSeconds: 4.0)
            }
        }
    }

    func testConnection() async -> Result<Int, Error> {
        let base = syncServerURL.trimmingCharacters(in: .whitespacesAndNewlines)
        let cleanBase = base.hasSuffix("/") ? String(base.dropLast()) : base
        guard !cleanBase.isEmpty, let url = URL(string: "\(cleanBase)/health") else {
            return .failure(DriftCoreError.rustError("Enter a valid server URL first."))
        }
        struct HealthResp: Decodable {
            let status: String
            let notes: Int
        }
        do {
            var req = URLRequest(url: url)
            req.timeoutInterval = 6
            let (data, resp) = try await URLSession.shared.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200..<300).contains(http.statusCode) else {
                return .failure(DriftCoreError.rustError("Server health check failed."))
            }
            let decoded = try JSONDecoder().decode(HealthResp.self, from: data)
            return .success(decoded.notes)
        } catch {
            return .failure(error)
        }
    }

    // MARK: - Backup & Local Storage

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
            persistAndTriggerSync()
            let noun = result.added == 1 ? "note" : "notes"
            showToast("Imported \(result.added) \(noun)", canUndo: false)
        } catch {
            showToast(error.localizedDescription, canUndo: false)
        }
    }

    func revealNotesInFinder() {
        NSWorkspace.shared.activateFileViewerSelecting([notesFileURL])
    }

    private func loadFromDisk() {
        let raw = try? String(contentsOf: notesFileURL, encoding: .utf8)
        let seedIfMissing = (raw == nil)
        do {
            allNotes = try DriftCoreBridge.parseOrSeedNotes(rawJSON: raw, seedIfEmpty: seedIfMissing)
            refreshQuery()
            if seedIfMissing {
                persistOnly()
            }
        } catch {
            allNotes = []
            refreshQuery()
        }
        loadSyncCursor()
    }

    private func persistOnly() {
        guard let pretty = try? DriftCoreBridge.serializeNotes(allNotes) else { return }
        let dir = notesFileURL.deletingLastPathComponent()
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try? pretty.write(to: notesFileURL, atomically: true, encoding: .utf8)
    }

    private func persistAndTriggerSync() {
        persistOnly()
        if !syncServerURL.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            Task { await syncNow(manual: false) }
        }
    }

    private var cursorFileURL: URL {
        notesFileURL.deletingLastPathComponent()
            .appendingPathComponent("\(notesFileURL.lastPathComponent).sync.json")
    }

    private func loadSyncCursor() {
        guard let data = try? Data(contentsOf: cursorFileURL),
              let parsed = try? JSONDecoder().decode(SyncCursorFile.self, from: data) else {
            syncCursor = nil
            return
        }
        syncCursor = parsed.lastSyncAt
    }

    private func saveSyncCursor() {
        let payload = SyncCursorFile(lastSyncAt: syncCursor)
        if let data = try? JSONEncoder().encode(payload) {
            try? data.write(to: cursorFileURL, options: .atomic)
        }
    }

    private static func resolveNotesFileURL() -> URL {
        if let custom = UserDefaults.standard.string(forKey: customPathKey),
           !custom.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return URL(fileURLWithPath: custom)
        }
        let fm = FileManager.default
        let appSupport = fm.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? fm.homeDirectoryForCurrentUser
        let dir = appSupport.appendingPathComponent("Drift", isDirectory: true)
        try? fm.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.appendingPathComponent("notes.json")
    }

    // MARK: - Derived Stream Query & Background Timers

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
            totalActiveNotes = snapshot.totalNotes
            if snapshot.effectiveFilter != activeFilter {
                activeFilter = snapshot.effectiveFilter
            }
        } catch {
            filteredNotes = allNotes.filter { !$0.isDeleted }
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

    private func startBackgroundTimers() {
        clockTask?.cancel()
        clockTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 60_000_000_000)
                guard !Task.isCancelled else { break }
                self?.clockTick &+= 1
            }
        }

        autoSyncTask?.cancel()
        autoSyncTask = Task { [weak self] in
            while !Task.isCancelled {
                try? await Task.sleep(nanoseconds: 30_000_000_000)
                guard !Task.isCancelled else { break }
                await self?.syncNow(manual: false)
            }
        }
    }
}
