import SwiftUI
import UniformTypeIdentifiers

struct ExportTextDocument: FileDocument {
    static var readableContentTypes: [UTType] { [.plainText, .json] }
    var text: String

    init(text: String = "") {
        self.text = text
    }

    init(configuration: ReadConfiguration) throws {
        if let data = configuration.file.regularFileContents,
           let str = String(data: data, encoding: .utf8) {
            text = str
        } else {
            text = ""
        }
    }

    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper {
        FileWrapper(regularFileWithContents: Data(text.utf8))
    }
}

/// Modal sheet exposing iCloud sync status, Markdown/JSON exports, and JSON backup import.
struct BackupSheet: View {
    let store: NoteStore
    let palette: DriftPalette

    @Environment(\.dismiss) private var dismiss
    @State private var exportDoc = ExportTextDocument()
    @State private var exportContentType: UTType = .plainText
    @State private var exportFilename = "drift-export.md"
    @State private var showExporter = false
    @State private var showImporter = false

    var body: some View {
        NavigationStack {
            List {
                // Persistence & iCloud Sync Status
                Section {
                    HStack(spacing: 12) {
                        Image(systemName: store.syncBackend == .iCloudDrive ? "icloud.fill" : "iphone")
                            .font(.title3)
                            .foregroundStyle(palette.accent)
                            .frame(width: 28)

                        VStack(alignment: .leading, spacing: 3) {
                            Text(store.syncBackend.rawValue)
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(palette.textStrong)
                            Text(store.storagePathDescription)
                                .font(.caption.monospaced())
                                .foregroundStyle(palette.textMuted)
                            if let synced = store.lastSyncedAt {
                                Text("Last updated \(synced.formatted(date: .omitted, time: .shortened))")
                                    .font(.caption2)
                                    .foregroundStyle(palette.textDim)
                            }
                        }
                    }
                    .listRowBackground(palette.surface)

                    Button {
                        store.syncNow(showFeedback: true)
                    } label: {
                        Label("Sync Now", systemImage: "arrow.triangle.2.circlepath")
                            .foregroundStyle(palette.accent)
                    }
                    .listRowBackground(palette.surface)
                } header: {
                    Text("Persistence & Sync")
                } footer: {
                    Text("On Mac, run `drift --icloud` to share the exact same `notes.json` via iCloud Drive.")
                }

                // Markdown & JSON Exports
                Section("Export") {
                    Button {
                        prepareMarkdownExport(filteredOnly: false)
                    } label: {
                        HStack {
                            Label("Export All as Markdown", systemImage: "doc.richtext")
                                .foregroundStyle(palette.text)
                            Spacer()
                            Text(".md")
                                .font(.caption.monospaced())
                                .foregroundStyle(palette.textDim)
                        }
                    }
                    .listRowBackground(palette.surface)

                    Button {
                        prepareMarkdownExport(filteredOnly: true)
                    } label: {
                        HStack {
                            Label("Export Filtered as Markdown", systemImage: "line.3.horizontal.decrease.circle")
                                .foregroundStyle(palette.text)
                            Spacer()
                            Text(".md")
                                .font(.caption.monospaced())
                                .foregroundStyle(palette.textDim)
                        }
                    }
                    .listRowBackground(palette.surface)

                    Button {
                        prepareJSONExport()
                    } label: {
                        HStack {
                            Label("Export JSON Backup", systemImage: "curlybraces")
                                .foregroundStyle(palette.text)
                            Spacer()
                            Text(".json")
                                .font(.caption.monospaced())
                                .foregroundStyle(palette.textDim)
                        }
                    }
                    .listRowBackground(palette.surface)
                }

                // Merge Import
                Section("Import") {
                    Button {
                        showImporter = true
                    } label: {
                        HStack {
                            Label("Import JSON Backup", systemImage: "square.and.arrow.down")
                                .foregroundStyle(palette.text)
                            Spacer()
                            Text("merge")
                                .font(.caption.monospaced())
                                .foregroundStyle(palette.accent)
                        }
                    }
                    .listRowBackground(palette.surface)
                }
            }
            .scrollContentBackground(.hidden)
            .background(palette.canvas)
            .navigationTitle("Backup & Sync")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                        .foregroundStyle(palette.accent)
                }
            }
            .fileExporter(
                isPresented: $showExporter,
                document: exportDoc,
                contentType: exportContentType,
                defaultFilename: exportFilename
            ) { result in
                switch result {
                case .success:
                    store.showToast("Exported \(exportFilename)", canUndo: false)
                    dismiss()
                case .failure(let error):
                    store.showToast(error.localizedDescription, canUndo: false)
                }
            }
            .fileImporter(
                isPresented: $showImporter,
                allowedContentTypes: [.json],
                allowsMultipleSelection: false
            ) { result in
                switch result {
                case .success(let urls):
                    if let url = urls.first {
                        store.importJSONBackup(from: url)
                        dismiss()
                    }
                case .failure(let error):
                    store.showToast(error.localizedDescription, canUndo: false)
                }
            }
        }
    }

    private func todayStamp() -> String {
        let formatter = DateFormatter()
        formatter.dateFormat = "yyyy-MM-dd"
        return formatter.string(from: Date())
    }

    private func prepareMarkdownExport(filteredOnly: Bool) {
        do {
            let md = try store.exportMarkdown(filteredOnly: filteredOnly)
            exportDoc = ExportTextDocument(text: md)
            exportContentType = .plainText
            exportFilename = "drift-notes-\(filteredOnly ? "filtered" : "all")-\(todayStamp()).md"
            showExporter = true
        } catch {
            store.showToast(error.localizedDescription, canUndo: false)
        }
    }

    private func prepareJSONExport() {
        do {
            let json = try store.exportJSONBackup()
            exportDoc = ExportTextDocument(text: json)
            exportContentType = .json
            exportFilename = "drift-backup-\(todayStamp()).json"
            showExporter = true
        } catch {
            store.showToast(error.localizedDescription, canUndo: false)
        }
    }
}
