import SwiftUI

@main
struct DriftApp: App {
    @State private var store = NoteStore()
    @AppStorage("drift_theme_mode") private var appearanceRaw: String = DriftAppearanceMode.dark.rawValue

    private var appearanceBinding: Binding<DriftAppearanceMode> {
        Binding(
            get: { DriftAppearanceMode(rawValue: appearanceRaw) ?? .dark },
            set: { appearanceRaw = $0.rawValue }
        )
    }

    var body: some Scene {
        WindowGroup {
            ContentView(store: store, appearance: appearanceBinding)
                .preferredColorScheme(appearanceBinding.wrappedValue.colorScheme)
        }
    }
}
