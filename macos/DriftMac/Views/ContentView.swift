import SwiftUI

/// Native macOS 27+ two-column Drift desktop window (`NavigationSplitView`):
/// sidebar for Streams & `#tags` + sync status, and a centered reading column
/// with instant capture, live search, Markdown cards, inline editing, and Undo toast.
struct ContentView: View {
    @Bindable var store: NoteStore
    @Binding var appearance: DriftAppearanceMode
    @Binding var focusCaptureTrigger: Int
    @Binding var focusSearchTrigger: Int
    @Environment(\.colorScheme) private var colorScheme
    @Environment(\.openSettings) private var openSettings

    @State private var captureDraft = ""
    @State private var editingNoteID: String?
    @State private var showBackupSheet = false
    @FocusState private var captureFocused: Bool
    @FocusState private var searchFocused: Bool

    private var palette: DriftPalette {
        DriftPalette.forScheme(colorScheme)
    }

    private var statsSubtitle: String {
        let total = store.totalActiveNotes
        let shown = store.filteredNotes.count
        let noun = total == 1 ? "note" : "notes"
        if shown != total {
            return "Showing \(shown) of \(total) \(noun) · \(store.totalWords) words"
        }
        return "\(total) \(noun) · \(store.totalWords) words"
    }

    var body: some View {
        NavigationSplitView {
            sidebarView
                .navigationSplitViewColumnWidth(min: 200, ideal: 230, max: 290)
        } detail: {
            detailStreamView
        }
        .toolbar {
            ToolbarItem(placement: .navigation) {
                VStack(alignment: .leading, spacing: 1) {
                    Text("Drift")
                        .font(.headline.weight(.semibold))
                    Text(statsSubtitle)
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }
            }

            ToolbarItemGroup(placement: .primaryAction) {
                Button {
                    Task { await store.syncNow(manual: true) }
                } label: {
                    Label(store.syncState.label, systemImage: store.syncState.systemImage)
                }
                .help("Sync with drift-sync server (⌘R)")

                Button {
                    showBackupSheet = true
                } label: {
                    Label("Backup", systemImage: "arrow.down.doc")
                }
                .help("Export Markdown/JSON or Import JSON")

                Button {
                    openSettings()
                } label: {
                    Label("Sync Settings", systemImage: "gearshape")
                }
                .help("Configure sync server (⌘,)")

                Button {
                    appearance.toggle()
                } label: {
                    Label(
                        appearance == .dark ? "Light Mode" : "Dark Mode",
                        systemImage: appearance == .dark ? "sun.max" : "moon"
                    )
                }
                .help("Toggle Light / Dark theme")
            }
        }
        .sheet(isPresented: $showBackupSheet) {
            BackupSheet(store: store)
                .preferredColorScheme(appearance.colorScheme)
        }
        .onChange(of: focusCaptureTrigger) { _, _ in
            captureFocused = true
        }
        .onChange(of: focusSearchTrigger) { _, _ in
            searchFocused = true
        }
        .onAppear {
            captureFocused = true
        }
    }

    // MARK: - Sidebar

    private var sidebarView: some View {
        let streamPills = store.filterPills.filter { $0.id == "all" || $0.id == "pinned" }
        let tagPills = store.filterPills.filter { $0.id.hasPrefix("#") }

        return VStack(spacing: 0) {
            List {
                Section("Streams") {
                    ForEach(streamPills) { pill in
                        sidebarRow(
                            pill: pill,
                            systemImage: pill.id == "pinned" ? "star.fill" : "bolt.fill"
                        )
                    }
                }

                if !tagPills.isEmpty {
                    Section("Tags") {
                        ForEach(tagPills) { pill in
                            sidebarRow(pill: pill, systemImage: "number")
                        }
                    }
                }
            }
            .listStyle(.sidebar)

            Divider()

            // Bottom Sync Status Card
            HStack(spacing: 8) {
                Image(systemName: store.syncState.systemImage)
                    .foregroundStyle(syncAccentColor)
                VStack(alignment: .leading, spacing: 1) {
                    Text(store.syncState.label)
                        .font(.caption.weight(.semibold))
                    if case .synced(let date) = store.syncState {
                        Text("at \(date.formatted(date: .omitted, time: .shortened))")
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                    } else if case .error = store.syncState {
                        Text("Check Settings (⌘,)")
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                    } else if store.syncState == .localOnly {
                        Text("Click gear to connect")
                            .font(.caption2)
                            .foregroundStyle(.secondary)
                    }
                }
                Spacer()
                Button {
                    openSettings()
                } label: {
                    Image(systemName: "slider.horizontal.3")
                        .font(.caption)
                }
                .buttonStyle(.borderless)
                .help("Sync Settings (⌘,)")
            }
            .padding(12)
        }
    }

    private var syncAccentColor: Color {
        switch store.syncState {
        case .localOnly: return palette.textMuted
        case .syncing, .synced: return palette.accent
        case .error: return palette.danger
        }
    }

    private func sidebarRow(pill: DriftFilterPill, systemImage: String) -> some View {
        let isActive = store.activeFilter == pill.id
        return Button {
            store.selectFilter(pill.id)
        } label: {
            HStack {
                Image(systemName: systemImage)
                    .font(.caption)
                    .foregroundStyle(isActive ? palette.accent : palette.textMuted)
                    .frame(width: 16)
                Text(pill.label)
                    .font(.subheadline.weight(isActive ? .semibold : .regular))
                    .foregroundStyle(isActive ? palette.textStrong : palette.text)
                Spacer()
                Text("\(pill.count)")
                    .font(.caption2.monospaced())
                    .foregroundStyle(isActive ? palette.accent : palette.textDim)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(
                        isActive ? palette.tagBg : Color.clear,
                        in: Capsule()
                    )
            }
            .padding(.vertical, 3)
            .padding(.horizontal, 6)
            .background(
                isActive ? palette.accent.opacity(0.14) : Color.clear,
                in: RoundedRectangle(cornerRadius: 7, style: .continuous)
            )
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    // MARK: - Detail Stream

    private var detailStreamView: some View {
        ZStack(alignment: .bottom) {
            palette.canvas.ignoresSafeArea()

            ScrollView {
                VStack(spacing: 14) {
                    instantCaptureBox
                    searchFieldBar

                    if store.filteredNotes.isEmpty {
                        emptyStateCard
                    } else {
                        LazyVStack(spacing: 12) {
                            ForEach(store.filteredNotes) { note in
                                NoteCardView(
                                    note: note,
                                    palette: palette,
                                    clockTick: store.clockTick,
                                    isEditing: editingNoteID == note.id,
                                    onStartEdit: { editingNoteID = note.id },
                                    onSaveEdit: { updated in
                                        if store.updateNote(id: note.id, content: updated) {
                                            editingNoteID = nil
                                        }
                                    },
                                    onCancelEdit: { editingNoteID = nil },
                                    onTapTag: { tag in store.toggleTagFilter(tag) },
                                    onTogglePin: { store.togglePin(id: note.id) },
                                    onCopy: { store.copyNote(note) },
                                    onDelete: {
                                        if editingNoteID == note.id {
                                            editingNoteID = nil
                                        }
                                        store.deleteNote(id: note.id)
                                    }
                                )
                            }
                        }
                    }
                }
                .frame(maxWidth: 740)
                .frame(maxWidth: .infinity)
                .padding(.horizontal, 24)
                .padding(.top, 18)
                .padding(.bottom, 72)
            }

            if let toast = store.toast {
                toastBanner(toast)
                    .padding(.bottom, 18)
                    .transition(.move(edge: .bottom).combined(with: .opacity))
            }
        }
        .animation(.spring(duration: 0.22), value: store.toast)
    }

    private var instantCaptureBox: some View {
        let metrics = DriftCoreBridge.wordCharCounts(for: captureDraft)
        let liveTags = DriftCoreBridge.extractTags(from: captureDraft)
        let canSave = !captureDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty

        return VStack(alignment: .leading, spacing: 0) {
            ZStack(alignment: .topLeading) {
                if captureDraft.isEmpty {
                    Text("Jot down a thought, snippet, or #tag...")
                        .font(.body)
                        .foregroundStyle(palette.textDim)
                        .padding(.horizontal, 16)
                        .padding(.top, 14)
                        .allowsHitTesting(false)
                }

                TextEditor(text: $captureDraft)
                    .font(.body)
                    .foregroundStyle(palette.textStrong)
                    .scrollContentBackground(.hidden)
                    .frame(minHeight: 74, maxHeight: 190)
                    .padding(.horizontal, 11)
                    .padding(.vertical, 8)
                    .focused($captureFocused)
            }

            if !liveTags.isEmpty {
                HStack(spacing: 6) {
                    ForEach(liveTags, id: \.self) { tag in
                        Text(tag)
                            .font(.caption2.weight(.medium))
                            .foregroundStyle(palette.tagFg)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 2)
                            .background(palette.tagBg, in: Capsule())
                    }
                    Spacer()
                }
                .padding(.horizontal, 14)
                .padding(.bottom, 8)
            }

            Divider().overlay(palette.border)

            HStack(spacing: 10) {
                let wLabel = metrics.words == 1 ? "word" : "words"
                let cLabel = metrics.chars == 1 ? "char" : "chars"
                Text("\(metrics.words) \(wLabel) · \(metrics.chars) \(cLabel)")
                    .font(.caption.monospaced())
                    .foregroundStyle(palette.textDim)

                Text("|")
                    .font(.caption)
                    .foregroundStyle(palette.border)

                Text("Supports #tags & Markdown")
                    .font(.caption)
                    .foregroundStyle(palette.textDim)

                Spacer()

                Text("⌘↵")
                    .font(.caption2.monospaced())
                    .foregroundStyle(palette.textDim)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(palette.elevated, in: RoundedRectangle(cornerRadius: 5))

                Button("Save") {
                    if store.addNote(content: captureDraft) {
                        captureDraft = ""
                        captureFocused = true
                    }
                }
                .buttonStyle(.borderedProminent)
                .tint(palette.accentBg)
                .disabled(!canSave)
                .keyboardShortcut(.return, modifiers: .command)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)
        }
        .background(palette.surface, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .stroke(captureFocused ? palette.accent : palette.border, lineWidth: captureFocused ? 1.5 : 1)
        )
    }

    private var searchFieldBar: some View {
        HStack(spacing: 8) {
            Image(systemName: "magnifyingglass")
                .font(.subheadline)
                .foregroundStyle(palette.textDim)

            TextField(
                "",
                text: $store.searchQuery,
                prompt: Text("Search notes or #tags...").foregroundStyle(palette.textDim)
            )
            .textFieldStyle(.plain)
            .font(.subheadline)
            .foregroundStyle(palette.textStrong)
            .focused($searchFocused)

            if !store.searchQuery.isEmpty {
                Button {
                    store.searchQuery = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .foregroundStyle(palette.textMuted)
                }
                .buttonStyle(.plain)
            } else {
                Text("⌘F")
                    .font(.caption2.monospaced())
                    .foregroundStyle(palette.textDim)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(palette.elevated, in: RoundedRectangle(cornerRadius: 5))
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 9)
        .background(palette.surface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .stroke(searchFocused ? palette.accent : palette.border, lineWidth: 1)
        )
    }

    private var emptyStateCard: some View {
        let isFiltered = !store.searchQuery.trimmingCharacters(in: .whitespaces).isEmpty
            || store.activeFilter != "all"

        return VStack(spacing: 6) {
            Text(isFiltered ? "No matching notes found" : "Your thought stream is empty")
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(palette.textMuted)
            Text(
                isFiltered
                    ? "Try clearing your search or selecting All in the sidebar."
                    : "Start typing in the capture box above and press ⌘↵ to save."
            )
            .font(.caption)
            .foregroundStyle(palette.textDim)
        }
        .frame(maxWidth: .infinity)
        .padding(.vertical, 48)
        .background(palette.surface, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .strokeBorder(style: StrokeStyle(lineWidth: 1, dash: [6]))
                .foregroundStyle(palette.border)
        )
    }

    private func toastBanner(_ toast: ToastNotice) -> some View {
        HStack(spacing: 12) {
            Text(toast.message)
                .font(.caption.weight(.semibold))
                .foregroundStyle(palette.toastFg)

            if toast.canUndo {
                Button("Undo") {
                    store.undoDelete()
                }
                .font(.caption.weight(.bold))
                .foregroundStyle(.white)
                .padding(.horizontal, 10)
                .padding(.vertical, 4)
                .background(palette.accentBg, in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                .buttonStyle(.plain)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .background(palette.toastBg, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .shadow(color: .black.opacity(0.25), radius: 12, y: 4)
    }
}
