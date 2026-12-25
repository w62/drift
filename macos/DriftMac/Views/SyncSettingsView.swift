import SwiftUI

/// Native macOS Settings view configuring the Option 1 `drift-sync` server
/// connection (`POST /sync`), bearer token, and local storage visibility.
struct SyncSettingsView: View {
    @Bindable var store: NoteStore
    @State private var testStatus: String?
    @State private var isTesting = false

    var body: some View {
        Form {
            Section("Drift Sync Server (Option 1)") {
                TextField("Server URL", text: $store.syncServerURL, prompt: Text("http://127.0.0.1:8787"))
                    .textFieldStyle(.roundedBorder)

                SecureField("Bearer Token (optional)", text: $store.syncBearerToken, prompt: Text("Matches DRIFT_SYNC_TOKEN"))
                    .textFieldStyle(.roundedBorder)

                HStack(spacing: 10) {
                    Button {
                        Task {
                            isTesting = true
                            testStatus = nil
                            let result = await store.testConnection()
                            isTesting = false
                            switch result {
                            case .success(let count):
                                testStatus = "Connected — server holds \(count) active notes."
                            case .failure(let error):
                                testStatus = "Error: \(error.localizedDescription)"
                            }
                        }
                    } label: {
                        if isTesting {
                            ProgressView().controlSize(.small)
                        } else {
                            Text("Test Connection")
                        }
                    }
                    .disabled(store.syncServerURL.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || isTesting)

                    Button("Sync Now") {
                        Task { await store.syncNow(manual: true) }
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(store.syncServerURL.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                }

                if let testStatus {
                    Text(testStatus)
                        .font(.caption)
                        .foregroundStyle(testStatus.hasPrefix("Error") ? .red : .secondary)
                }

                Text("Run `cargo run -p drift-sync` on your Mac, VPS, or Tailscale host, then point the TUI (`--sync-url`), macOS app, and future mobile apps to the same URL.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
            }

            Section("Local Cache") {
                LabeledContent("File Path") {
                    Text(store.notesFileURL.path)
                        .font(.caption.monospaced())
                        .textSelection(.enabled)
                        .lineLimit(2)
                }

                LabeledContent("Status") {
                    Label(store.syncState.label, systemImage: store.syncState.systemImage)
                        .font(.caption)
                }

                Button("Reveal notes.json in Finder") {
                    store.revealNotesInFinder()
                }
            }
        }
        .formStyle(.grouped)
        .frame(minWidth: 480, minHeight: 320)
        .padding(8)
    }
}
