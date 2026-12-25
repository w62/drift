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

/// Modal sheet for exporting Markdown/JSON backups and importing/merging JSON files.
struct BackupSheet: View {
    let store: NoteStore
    @Environment(\.dismiss) private var dismiss

    @State private var exportDoc = ExportTextDocument()
    @State private var exportContentType: UTType = .plainText
    @State private var exportFilename = "drift-export.md"
    @State private var showExporter = false
    @State private var showImporter = false

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack {
                Text("Backup & Export")
                    .font(.headline)
                Spacer()
                Button("Done") { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }

            Divider()

            VStack(spacing: 8) {
                actionRow(
                    title: "Export All as Markdown",
                    badge: ".md",
                    systemImage: "doc.richtext"
                ) {
                    prepareMarkdownExport(filteredOnly: false)
                }

                actionRow(
                    title: "Export Filtered as Markdown",
                    badge: ".md",
                    systemImage: "line.3.horizontal.decrease.circle"
                ) {
                    prepareMarkdownExport(filteredOnly: true)
                }

                Divider().padding(.vertical, 4)

                actionRow(
                    title: "Export JSON Backup",
                    badge: ".json",
                    systemImage: "curlybraces"
                ) {
                    prepareJSONExport()
                }

                actionRow(
                    title: "Import JSON Backup",
                    badge: "merge",
                    systemImage: "square.and.arrow.down"
                ) {
                    showImporter = true
                }
            }
        }
        .padding(20)
        .frame(width: 380)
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

    private func actionRow(
        title: String,
        badge: String,
        systemImage: String,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            HStack {
                Label(title, systemImage: systemImage)
                Spacer()
                Text(badge)
                    .font(.caption.monospaced())
                    .foregroundStyle(.secondary)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .contentShape(Rectangle())
        }
        .buttonStyle(.bordered)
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
