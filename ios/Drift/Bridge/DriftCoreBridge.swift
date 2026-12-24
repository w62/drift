import Foundation
import DriftCoreFFI

/// Domain model mirroring `drift_core::model::Note` across the C FFI boundary.
struct DriftNote: Identifiable, Codable, Equatable, Sendable {
    let id: String
    var content: String
    var tags: [String]
    var pinned: Bool
    var createdAt: String
    var updatedAt: String

    var isEdited: Bool {
        !updatedAt.isEmpty && updatedAt != createdAt
    }
}

/// Filter pill mirroring `drift_core::query::FilterPill`.
struct DriftFilterPill: Identifiable, Codable, Equatable, Sendable {
    let id: String
    let label: String
    let count: Int
}

/// Result returned by `drift_query_stream`.
struct DriftStreamSnapshot: Codable, Sendable {
    let filtered: [DriftNote]
    let pills: [DriftFilterPill]
    let totalWords: Int
    let totalNotes: Int
    let effectiveFilter: String
}

/// Result returned by `drift_word_char_counts`.
struct DriftTextMetrics: Codable, Sendable {
    let words: Int
    let chars: Int
}

/// Result returned by `drift_add_note`.
struct DriftAddResult: Codable, Sendable {
    let notes: [DriftNote]
    let note: DriftNote
}

/// Result returned by `drift_toggle_pin`.
struct DriftTogglePinResult: Codable, Sendable {
    let notes: [DriftNote]
    let pinned: Bool
}

/// Result returned by `drift_delete_note`.
struct DriftDeleteResult: Codable, Sendable {
    let notes: [DriftNote]
    let removed: DriftNote
    let index: Int
}

/// Result returned by `drift_import_json_backup`.
struct DriftImportResult: Codable, Sendable {
    let notes: [DriftNote]
    let added: Int
}

enum DriftCoreError: LocalizedError {
    case rustError(String)
    case encodingFailed
    case decodingFailed(String)

    var errorDescription: String? {
        switch self {
        case .rustError(let message):
            return message
        case .encodingFailed:
            return "Failed to encode payload for Drift core."
        case .decodingFailed(let detail):
            return "Failed to decode Drift core response: \(detail)"
        }
    }
}

private struct FFIEnvelope<T: Decodable>: Decodable {
    let ok: Bool
    let data: T?
    let error: String?
}

/// Safe Swift wrapper around the C FFI exported by `DriftCore.xcframework`.
///
/// Every returned C string is copied into a Swift `String` and immediately
/// released via `drift_string_free`, guaranteeing zero heap leaks.
enum DriftCoreBridge {
    private static let encoder = JSONEncoder()
    private static let decoder = JSONDecoder()

    private static func takeString(_ ptr: UnsafeMutablePointer<CChar>?) -> String {
        guard let ptr else { return "{}" }
        defer { drift_string_free(ptr) }
        return String(cString: ptr)
    }

    private static func decodeEnvelope<T: Decodable>(_ raw: String, as type: T.Type) throws -> T {
        guard let data = raw.data(using: .utf8) else {
            throw DriftCoreError.decodingFailed("Response was not valid UTF-8.")
        }
        let envelope: FFIEnvelope<T>
        do {
            envelope = try decoder.decode(FFIEnvelope<T>.self, from: data)
        } catch {
            throw DriftCoreError.decodingFailed(error.localizedDescription)
        }
        if envelope.ok, let payload = envelope.data {
            return payload
        }
        throw DriftCoreError.rustError(envelope.error ?? "Unknown Drift core error.")
    }

    private static func encodeJSON<T: Encodable>(_ value: T) throws -> String {
        let data = try encoder.encode(value)
        guard let json = String(data: data, encoding: .utf8) else {
            throw DriftCoreError.encodingFailed
        }
        return json
    }

    static func parseOrSeedNotes(rawJSON: String?, seedIfEmpty: Bool) throws -> [DriftNote] {
        let raw: String
        if let rawJSON {
            raw = rawJSON.withCString { cStr in
                takeString(drift_parse_or_seed_notes(cStr, seedIfEmpty))
            }
        } else {
            raw = takeString(drift_parse_or_seed_notes(nil, seedIfEmpty))
        }
        return try decodeEnvelope(raw, as: [DriftNote].self)
    }

    static func serializeNotes(_ notes: [DriftNote]) throws -> String {
        let json = try encodeJSON(notes)
        let raw = json.withCString { takeString(drift_serialize_notes($0)) }
        return try decodeEnvelope(raw, as: String.self)
    }

    static func addNote(to notes: [DriftNote], content: String) throws -> DriftAddResult {
        let json = try encodeJSON(notes)
        let raw = json.withCString { notesPtr in
            content.withCString { contentPtr in
                takeString(drift_add_note(notesPtr, contentPtr))
            }
        }
        return try decodeEnvelope(raw, as: DriftAddResult.self)
    }

    static func updateNote(in notes: [DriftNote], id: String, content: String) throws -> [DriftNote] {
        let json = try encodeJSON(notes)
        let raw = json.withCString { notesPtr in
            id.withCString { idPtr in
                content.withCString { contentPtr in
                    takeString(drift_update_note(notesPtr, idPtr, contentPtr))
                }
            }
        }
        return try decodeEnvelope(raw, as: [DriftNote].self)
    }

    static func togglePin(in notes: [DriftNote], id: String) throws -> DriftTogglePinResult {
        let json = try encodeJSON(notes)
        let raw = json.withCString { notesPtr in
            id.withCString { idPtr in
                takeString(drift_toggle_pin(notesPtr, idPtr))
            }
        }
        return try decodeEnvelope(raw, as: DriftTogglePinResult.self)
    }

    static func deleteNote(in notes: [DriftNote], id: String) throws -> DriftDeleteResult {
        let json = try encodeJSON(notes)
        let raw = json.withCString { notesPtr in
            id.withCString { idPtr in
                takeString(drift_delete_note(notesPtr, idPtr))
            }
        }
        return try decodeEnvelope(raw, as: DriftDeleteResult.self)
    }

    static func restoreNote(_ note: DriftNote, at index: Int, into notes: [DriftNote]) throws -> [DriftNote] {
        let notesJSON = try encodeJSON(notes)
        let noteJSON = try encodeJSON(note)
        let raw = notesJSON.withCString { notesPtr in
            noteJSON.withCString { notePtr in
                takeString(drift_restore_note(notesPtr, notePtr, max(0, index)))
            }
        }
        return try decodeEnvelope(raw, as: [DriftNote].self)
    }

    static func queryStream(notes: [DriftNote], filter: String, searchQuery: String) throws -> DriftStreamSnapshot {
        let json = try encodeJSON(notes)
        let raw = json.withCString { notesPtr in
            filter.withCString { filterPtr in
                searchQuery.withCString { searchPtr in
                    takeString(drift_query_stream(notesPtr, filterPtr, searchPtr))
                }
            }
        }
        return try decodeEnvelope(raw, as: DriftStreamSnapshot.self)
    }

    static func extractTags(from content: String) -> [String] {
        let raw = content.withCString { takeString(drift_extract_tags($0)) }
        return (try? decodeEnvelope(raw, as: [String].self)) ?? []
    }

    static func wordCharCounts(for content: String) -> DriftTextMetrics {
        let raw = content.withCString { takeString(drift_word_char_counts($0)) }
        return (try? decodeEnvelope(raw, as: DriftTextMetrics.self)) ?? DriftTextMetrics(words: 0, chars: 0)
    }

    static func formatRelativeTime(_ iso: String) -> String {
        let raw = iso.withCString { takeString(drift_format_relative_time($0)) }
        return (try? decodeEnvelope(raw, as: String.self)) ?? iso
    }

    static func formatExactTime(_ iso: String) -> String {
        let raw = iso.withCString { takeString(drift_format_exact_time($0)) }
        return (try? decodeEnvelope(raw, as: String.self)) ?? iso
    }

    static func exportMarkdown(notes: [DriftNote]) throws -> String {
        let json = try encodeJSON(notes)
        let raw = json.withCString { takeString(drift_export_markdown($0)) }
        return try decodeEnvelope(raw, as: String.self)
    }

    static func exportJSONBackup(notes: [DriftNote]) throws -> String {
        let json = try encodeJSON(notes)
        let raw = json.withCString { takeString(drift_export_json_backup($0)) }
        return try decodeEnvelope(raw, as: String.self)
    }

    static func importJSONBackup(existing: [DriftNote], incomingJSON: String) throws -> DriftImportResult {
        let existingJSON = try encodeJSON(existing)
        let raw = existingJSON.withCString { existingPtr in
            incomingJSON.withCString { incomingPtr in
                takeString(drift_import_json_backup(existingPtr, incomingPtr))
            }
        }
        return try decodeEnvelope(raw, as: DriftImportResult.self)
    }
}
