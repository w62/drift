import SwiftUI

/// Renders a single Drift note card with hover-revealed actions, rich Markdown,
/// fenced code blocks, tappable `#tag` pills, and inline editing on macOS.
struct NoteCardView: View {
    let note: DriftNote
    let palette: DriftPalette
    let clockTick: Int
    let isEditing: Bool
    let onStartEdit: () -> Void
    let onSaveEdit: (String) -> Void
    let onCancelEdit: () -> Void
    let onTapTag: (String) -> Void
    let onTogglePin: () -> Void
    let onCopy: () -> Void
    let onDelete: () -> Void

    @State private var isHovering = false
    @State private var editDraft = ""
    @FocusState private var editFocused: Bool

    var body: some View {
        Group {
            if isEditing {
                inlineEditorCard
            } else {
                displayCard
            }
        }
        .onChange(of: isEditing) { _, editing in
            if editing {
                editDraft = note.content
                editFocused = true
            }
        }
    }

    private var inlineEditorCard: some View {
        let metrics = DriftCoreBridge.wordCharCounts(for: editDraft)
        let canSave = !editDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty

        return VStack(alignment: .leading, spacing: 10) {
            TextEditor(text: $editDraft)
                .font(.body)
                .foregroundStyle(palette.textStrong)
                .scrollContentBackground(.hidden)
                .frame(minHeight: 88, maxHeight: 240)
                .focused($editFocused)

            Divider().overlay(palette.border)

            HStack {
                Text("\(metrics.words)w · \(metrics.chars)c  ·  ⌘↵ Save · Esc Cancel")
                    .font(.caption.monospaced())
                    .foregroundStyle(palette.textDim)

                Spacer()

                Button("Cancel") {
                    onCancelEdit()
                }
                .keyboardShortcut(.cancelAction)

                Button("Save") {
                    onSaveEdit(editDraft)
                }
                .buttonStyle(.borderedProminent)
                .tint(palette.accentBg)
                .disabled(!canSave)
                .keyboardShortcut(.return, modifiers: .command)
            }
        }
        .padding(14)
        .background(palette.surface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .stroke(palette.accent, lineWidth: 1.5)
        )
    }

    private var displayCard: some View {
        VStack(alignment: .leading, spacing: 10) {
            // Card Header Metadata & Hover Actions
            HStack(spacing: 6) {
                if note.pinned {
                    Label("Pinned", systemImage: "star.fill")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(palette.accent)
                    Text("·")
                        .font(.caption)
                        .foregroundStyle(palette.textDim)
                }

                let _ = clockTick
                Text(DriftCoreBridge.formatRelativeTime(note.createdAt))
                    .font(.caption.monospaced())
                    .foregroundStyle(palette.textMuted)
                Text("·")
                    .font(.caption)
                    .foregroundStyle(palette.textDim)
                Text(DriftCoreBridge.formatExactTime(note.createdAt))
                    .font(.caption.monospaced())
                    .foregroundStyle(palette.textDim)

                if note.isEdited {
                    Text("· edited")
                        .font(.caption.monospaced())
                        .foregroundStyle(palette.textDim)
                }

                Spacer(minLength: 8)

                HStack(spacing: 6) {
                    iconButton(
                        systemName: note.pinned ? "star.fill" : "star",
                        help: note.pinned ? "Unpin note" : "Pin note",
                        tint: note.pinned ? palette.accent : palette.textMuted,
                        action: onTogglePin
                    )
                    iconButton(
                        systemName: "doc.on.doc",
                        help: "Copy note",
                        tint: palette.textMuted,
                        action: onCopy
                    )
                    iconButton(
                        systemName: "pencil",
                        help: "Edit note",
                        tint: palette.textMuted,
                        action: onStartEdit
                    )
                    iconButton(
                        systemName: "trash",
                        help: "Delete note",
                        tint: isHovering ? palette.danger : palette.textMuted,
                        action: onDelete
                    )
                }
                .opacity(isHovering || note.pinned ? 1.0 : 0.45)
                .animation(.easeInOut(duration: 0.15), value: isHovering)
            }

            // Markdown Body
            MarkdownNoteBody(content: note.content, palette: palette)

            // Tappable #tag Chips
            if !note.tags.isEmpty {
                HStack(spacing: 6) {
                    ForEach(note.tags, id: \.self) { tag in
                        Button {
                            onTapTag(tag)
                        } label: {
                            Text(tag)
                                .font(.caption.weight(.medium))
                                .foregroundStyle(palette.tagFg)
                                .padding(.horizontal, 8)
                                .padding(.vertical, 3)
                                .background(palette.tagBg, in: Capsule())
                        }
                        .buttonStyle(.plain)
                    }
                    Spacer(minLength: 0)
                }
                .padding(.top, 2)
            }
        }
        .padding(16)
        .background(palette.surface, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 14, style: .continuous)
                .stroke(
                    note.pinned
                        ? palette.borderPinned
                        : (isHovering ? palette.accent.opacity(0.35) : palette.border),
                    lineWidth: 1
                )
        )
        .onHover { hovering in
            isHovering = hovering
        }
        .onTapGesture(count: 2) {
            onStartEdit()
        }
        .contextMenu {
            Button(note.pinned ? "Unpin" : "Pin", systemImage: note.pinned ? "star.slash" : "star") {
                onTogglePin()
            }
            Button("Copy", systemImage: "doc.on.doc") {
                onCopy()
            }
            Button("Edit", systemImage: "pencil") {
                onStartEdit()
            }
            Divider()
            Button("Delete", systemImage: "trash", role: .destructive) {
                onDelete()
            }
        }
    }

    private func iconButton(
        systemName: String,
        help: String,
        tint: Color,
        action: @escaping () -> Void
    ) -> some View {
        Button(action: action) {
            Image(systemName: systemName)
                .font(.caption)
                .foregroundStyle(tint)
                .frame(width: 24, height: 24)
                .background(palette.elevated.opacity(isHovering ? 0.9 : 0.0), in: RoundedRectangle(cornerRadius: 6))
        }
        .buttonStyle(.plain)
        .help(help)
    }
}

private struct MarkdownNoteBody: View {
    let content: String
    let palette: DriftPalette

    enum Block: Identifiable {
        case prose(id: Int, text: String)
        case bullet(id: Int, text: String)
        case code(id: Int, language: String, body: String)

        var id: Int {
            switch self {
            case .prose(let id, _), .bullet(let id, _), .code(let id, _, _):
                return id
            }
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            ForEach(parseBlocks(content)) { block in
                switch block {
                case .prose(_, let text):
                    renderedInlineText(text)
                        .font(.body)
                        .foregroundStyle(palette.text)
                        .textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)

                case .bullet(_, let text):
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text("•")
                            .font(.body.weight(.bold))
                            .foregroundStyle(palette.accent)
                        renderedInlineText(text)
                            .font(.body)
                            .foregroundStyle(palette.text)
                            .textSelection(.enabled)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .padding(.leading, 6)

                case .code(_, let language, let code):
                    VStack(alignment: .leading, spacing: 4) {
                        if !language.isEmpty {
                            Text(language)
                                .font(.caption2.monospaced())
                                .foregroundStyle(palette.textDim)
                        }
                        ScrollView(.horizontal, showsIndicators: false) {
                            Text(code)
                                .font(.system(.callout, design: .monospaced))
                                .foregroundStyle(palette.text)
                                .textSelection(.enabled)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(12)
                    .background(palette.codeBg, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .stroke(palette.border, lineWidth: 1)
                    )
                }
            }
        }
    }

    private func renderedInlineText(_ raw: String) -> Text {
        if let attributed = try? AttributedString(
            markdown: raw,
            options: AttributedString.MarkdownParsingOptions(interpretedSyntax: .inlineOnlyPreservingWhitespace)
        ) {
            return Text(attributed)
        }
        return Text(raw)
    }

    private func parseBlocks(_ raw: String) -> [Block] {
        let lines = raw.components(separatedBy: .newlines)
        var blocks: [Block] = []
        var i = 0
        var nextID = 0

        while i < lines.count {
            let line = lines[i]
            let trimmed = line.trimmingCharacters(in: .whitespaces)

            if trimmed.hasPrefix("```") {
                let lang = String(trimmed.dropFirst(3)).trimmingCharacters(in: .whitespaces)
                i += 1
                var codeLines: [String] = []
                while i < lines.count {
                    if lines[i].trimmingCharacters(in: .whitespaces).hasPrefix("```") {
                        i += 1
                        break
                    }
                    codeLines.append(lines[i])
                    i += 1
                }
                blocks.append(.code(id: nextID, language: lang, body: codeLines.joined(separator: "\n")))
                nextID += 1
                continue
            }

            if trimmed.isEmpty {
                i += 1
                continue
            }

            if trimmed.hasPrefix("- ") || trimmed.hasPrefix("* ") {
                let item = String(trimmed.dropFirst(2))
                blocks.append(.bullet(id: nextID, text: item))
                nextID += 1
                i += 1
                continue
            }

            blocks.append(.prose(id: nextID, text: line))
            nextID += 1
            i += 1
        }

        return blocks
    }
}
