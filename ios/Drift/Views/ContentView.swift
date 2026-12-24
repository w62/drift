import SwiftUI

/// Main Drift screen tailored for iPhone 16: header with sync status,
/// instant capture trigger, live search, filter pills, scrollable note cards,
/// swipe actions, and floating Undo toast.
struct ContentView: View {
    @Bindable var store: NoteStore
    @Binding var appearance: DriftAppearanceMode
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.scenePhase) private var scenePhase

    @State private var showCaptureSheet = false
    @State private var editingNote: DriftNote?
    @State private var showBackupSheet = false

    private var palette: DriftPalette {
        DriftPalette.forScheme(colorScheme)
    }

    private var statsText: String {
        let total = store.allNotes.count
        let shown = store.filteredNotes.count
        let noun = total == 1 ? "note" : "notes"
        if shown != total {
            return "Showing \(shown) of \(total) \(noun) · \(store.totalWords) words"
        }
        return "\(total) \(noun) · \(store.totalWords) words"
    }

    var body: some View {
        ZStack(alignment: .bottom) {
            palette.canvas.ignoresSafeArea()

            VStack(spacing: 0) {
                headerBar
                    .padding(.horizontal, 16)
                    .padding(.top, 8)
                    .padding(.bottom, 12)

                quickCapturePrompt
                    .padding(.horizontal, 16)
                    .padding(.bottom, 10)

                searchBar
                    .padding(.horizontal, 16)
                    .padding(.bottom, 10)

                filterPillBar
                    .padding(.bottom, 8)

                notesList
            }

            // Floating Compose Button (iPhone 16 thumb-friendly bottom-right)
            HStack {
                Spacer()
                Button {
                    showCaptureSheet = true
                } label: {
                    Image(systemName: "plus")
                        .font(.title2.weight(.semibold))
                        .foregroundStyle(.white)
                        .frame(width: 56, height: 56)
                        .background(palette.accentBg, in: Circle())
                        .shadow(color: palette.accentBg.opacity(0.4), radius: 10, y: 4)
                }
                .accessibilityLabel("New note")
                .padding(.trailing, 20)
                .padding(.bottom, store.toast == nil ? 16 : 74)
            }
            .animation(.spring(duration: 0.25), value: store.toast)

            // Floating Toast Notification with optional Undo button
            if let toast = store.toast {
                toastBanner(toast)
                    .padding(.horizontal, 20)
                    .padding(.bottom, 14)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .animation(.spring(duration: 0.25), value: store.toast)
        .sheet(isPresented: $showCaptureSheet) {
            CaptureSheet(title: "New Note", palette: palette) { content in
                store.addNote(content: content)
            }
            .preferredColorScheme(appearance.colorScheme)
        }
        .sheet(item: $editingNote) { note in
            CaptureSheet(title: "Edit Note", initialText: note.content, palette: palette) { updated in
                store.updateNote(id: note.id, content: updated)
            }
            .preferredColorScheme(appearance.colorScheme)
        }
        .sheet(isPresented: $showBackupSheet) {
            BackupSheet(store: store, palette: palette)
                .preferredColorScheme(appearance.colorScheme)
        }
        .onChange(of: scenePhase) { _, newPhase in
            if newPhase == .active {
                store.syncNow(showFeedback: false)
            }
        }
    }

    // MARK: - Subviews

    private var headerBar: some View {
        HStack(spacing: 10) {
            ZStack {
                RoundedRectangle(cornerRadius: 10, style: .continuous)
                    .fill(palette.tagBg)
                    .overlay(
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .stroke(palette.accent.opacity(0.35), lineWidth: 1)
                    )
                Image(systemName: "bolt.fill")
                    .font(.subheadline.weight(.bold))
                    .foregroundStyle(palette.accent)
            }
            .frame(width: 34, height: 34)

            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text("Drift")
                        .font(.headline.weight(.semibold))
                        .foregroundStyle(palette.textStrong)

                    Image(systemName: store.syncBackend == .iCloudDrive ? "icloud.fill" : "iphone")
                        .font(.caption2)
                        .foregroundStyle(palette.accent)
                }
                Text(statsText)
                    .font(.caption)
                    .foregroundStyle(palette.textMuted)
                    .lineLimit(1)
            }

            Spacer()

            Button {
                showBackupSheet = true
            } label: {
                Image(systemName: "arrow.down.doc")
                    .font(.subheadline)
                    .foregroundStyle(palette.textMuted)
                    .frame(width: 36, height: 36)
                    .background(palette.surface, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .stroke(palette.border, lineWidth: 1)
                    )
            }
            .accessibilityLabel("Backup and sync")

            Button {
                appearance.toggle()
            } label: {
                Image(systemName: appearance == .dark ? "sun.max" : "moon")
                    .font(.subheadline)
                    .foregroundStyle(palette.textMuted)
                    .frame(width: 36, height: 36)
                    .background(palette.surface, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .stroke(palette.border, lineWidth: 1)
                    )
            }
            .accessibilityLabel("Toggle light or dark theme")
        }
    }

    private var quickCapturePrompt: some View {
        Button {
            showCaptureSheet = true
        } label: {
            HStack(spacing: 10) {
                Text("Jot down a thought, snippet, or #tag...")
                    .font(.subheadline)
                    .foregroundStyle(palette.textDim)
                Spacer()
                Text("Capture")
                    .font(.caption.weight(.semibold))
                    .foregroundStyle(.white)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 5)
                    .background(palette.accentBg, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 12)
            .background(palette.surface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 14, style: .continuous)
                    .stroke(palette.border, lineWidth: 1)
            )
        }
        .buttonStyle(.plain)
    }

    private var searchBar: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass")
                .font(.subheadline)
                .foregroundStyle(palette.textDim)

            TextField(
                "",
                text: $store.searchQuery,
                prompt: Text("Search notes or #tags...").foregroundStyle(palette.textDim)
            )
            .font(.subheadline)
            .foregroundStyle(palette.textStrong)
            .textInputAutocapitalization(.never)
            .autocorrectionDisabled()

            if !store.searchQuery.isEmpty {
                Button {
                    store.searchQuery = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .font(.subheadline)
                        .foregroundStyle(palette.textMuted)
                }
                .buttonStyle(.plain)
                .accessibilityLabel("Clear search")
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 10)
        .background(palette.surface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .stroke(palette.border, lineWidth: 1)
        )
    }

    private var filterPillBar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) {
                ForEach(store.filterPills) { pill in
                    let isActive = store.activeFilter == pill.id
                    Button {
                        store.toggleFilter(pill.id)
                    } label: {
                        HStack(spacing: 5) {
                            Text(pill.label)
                                .font(.caption.weight(.medium))
                            Text("\(pill.count)")
                                .font(.caption2.monospaced())
                                .foregroundStyle(isActive ? palette.tagFg : palette.textDim)
                        }
                        .foregroundStyle(isActive ? .white : palette.textMuted)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 7)
                        .background(isActive ? palette.accentBg : palette.surface, in: Capsule())
                        .overlay(
                            Capsule()
                                .stroke(isActive ? palette.accentBg : palette.border, lineWidth: 1)
                        )
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 16)
        }
    }

    @ViewBuilder
    private var notesList: some View {
        if store.filteredNotes.isEmpty {
            let isFiltered = !store.searchQuery.trimmingCharacters(in: .whitespaces).isEmpty
                || store.activeFilter != "all"
            ScrollView {
                VStack(spacing: 8) {
                    Text(isFiltered ? "No matching notes found" : "Your thought stream is empty")
                        .font(.subheadline.weight(.semibold))
                        .foregroundStyle(palette.textMuted)
                    Text(
                        isFiltered
                            ? "Try clearing your search or switching filter pills."
                            : "Tap Capture above or + to jot down your first note."
                    )
                    .font(.caption)
                    .foregroundStyle(palette.textDim)
                    .multilineTextAlignment(.center)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 44)
                .padding(.horizontal, 20)
                .background(palette.surface, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 16, style: .continuous)
                        .strokeBorder(style: StrokeStyle(lineWidth: 1, dash: [6]))
                        .foregroundStyle(palette.border)
                )
                .padding(.horizontal, 16)
                .padding(.top, 8)
            }
            .refreshable {
                store.syncNow(showFeedback: true)
            }
        } else {
            List {
                ForEach(store.filteredNotes) { note in
                    NoteCardView(
                        note: note,
                        palette: palette,
                        clockTick: store.clockTick,
                        onTapTag: { tag in store.toggleFilter(tag) },
                        onTogglePin: { store.togglePin(id: note.id) },
                        onCopy: { store.copyNote(note) },
                        onEdit: { editingNote = note },
                        onDelete: { store.deleteNote(id: note.id) }
                    )
                    .listRowSeparator(.hidden)
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets(top: 5, leading: 16, bottom: 5, trailing: 16))
                    .swipeActions(edge: .leading, allowsFullSwipe: true) {
                        Button {
                            store.togglePin(id: note.id)
                        } label: {
                            Label(note.pinned ? "Unpin" : "Pin", systemImage: note.pinned ? "star.slash" : "star.fill")
                        }
                        .tint(palette.accentBg)
                    }
                    .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                        Button(role: .destructive) {
                            store.deleteNote(id: note.id)
                        } label: {
                            Label("Delete", systemImage: "trash")
                        }
                    }
                }

                Color.clear
                    .frame(height: 80)
                    .listRowSeparator(.hidden)
                    .listRowBackground(Color.clear)
            }
            .listStyle(.plain)
            .scrollContentBackground(.hidden)
            .refreshable {
                store.syncNow(showFeedback: true)
            }
        }
    }

    private func toastBanner(_ toast: ToastNotice) -> some View {
        HStack(spacing: 12) {
            Text(toast.message)
                .font(.caption.weight(.semibold))
                .foregroundStyle(palette.toastFg)
            Spacer()
            if toast.canUndo {
                Button("Undo") {
                    store.undoDelete()
                }
                .font(.caption.weight(.bold))
                .foregroundStyle(.white)
                .padding(.horizontal, 12)
                .padding(.vertical, 6)
                .background(palette.accentBg, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .background(palette.toastBg, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .shadow(color: .black.opacity(0.25), radius: 12, y: 4)
    }
}
