import SwiftUI

@main
struct DriftMacApp: App {
    @State private var store = NoteStore()
    @AppStorage("drift_theme_mode") private var appearanceRaw: String = DriftAppearanceMode.dark.rawValue
    @State private var focusCaptureTrigger = 0
    @State private var focusSearchTrigger = 0

    private var appearanceBinding: Binding<DriftAppearanceMode> {
        Binding(
            get: { DriftAppearanceMode(rawValue: appearanceRaw) ?? .dark },
            set: { appearanceRaw = $0.rawValue }
        )
    }

    var body: some Scene {
        WindowGroup("Drift") {
            ContentView(
                store: store,
                appearance: appearanceBinding,
                focusCaptureTrigger: $focusCaptureTrigger,
                focusSearchTrigger: $focusSearchTrigger
            )
            .preferredColorScheme(appearanceBinding.wrappedValue.colorScheme)
            .frame(minWidth: 780, minHeight: 540)
        }
        .defaultSize(width: 1020, height: 720)
        .commands {
            CommandGroup(replacing: .newItem) {
                Button("New Note") {
                    focusCaptureTrigger &+= 1
                }
                .keyboardShortcut("n", modifiers: .command)
            }

            CommandGroup(after: .textEditing) {
                Button("Find in Stream") {
                    focusSearchTrigger &+= 1
                }
                .keyboardShortcut("f", modifiers: .command)

                Button("Undo Delete") {
                    store.undoDelete()
                }
                .keyboardShortcut("z", modifiers: [.command, .shift])
                .disabled(!store.canUndoDelete)
            }

            CommandMenu("Sync") {
                Button("Sync Now") {
                    Task { await store.syncNow(manual: true) }
                }
                .keyboardShortcut("r", modifiers: .command)

                Divider()

                Button("Reveal notes.json in Finder") {
                    store.revealNotesInFinder()
                }
            }
        }

        Settings {
            SyncSettingsView(store: store)
                .preferredColorScheme(appearanceBinding.wrappedValue.colorScheme)
        }
    }
}
