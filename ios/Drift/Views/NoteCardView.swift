import SwiftUI

/// Renders a single Drift note card with metadata, Markdown formatting,
/// fenced code blocks, and tappable `#tag` chips.
struct NoteCardView: View {
    let note: DriftNote
    let palette: DriftPalette
    let clockTick: Int
    let onTapTag: (String) -> Void
    let onTogglePin: () -> Void
    let onCopy: () -> Void
    let onEdit: () -> Void
    let onDelete: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            // Card Top Metadata & Quick Actions
            HStack(spacing: 6) {
                if note.pinned {
                    Label("Pinned", systemImage: "star.fill")
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(palette.accent)
                    Text("·")
                        .font(.caption2)
                        .foregroundStyle(palette.textDim)
                }

                // Accessing `clockTick` refreshes relative timestamps once per minute
                let _ = clockTick
                Text(DriftCoreBridge.formatRelativeTime(note.createdAt))
                    .font(.caption2.monospaced())
                    .foregroundStyle(palette.textMuted)

                if note.isEdited {
                    Text("· edited")
                        .font(.caption2.monospaced())
                        .foregroundStyle(palette.textDim)
                }

                Spacer(minLength: 4)

                HStack(spacing: 12) {
                    Button(action: onTogglePin) {
                        Image(systemName: note.pinned ? "star.fill" : "star")
                            .font(.caption)
                            .foregroundStyle(note.pinned ? palette.accent : palette.textMuted)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(note.pinned ? "Unpin note" : "Pin note")

                    Button(action: onCopy) {
                        Image(systemName: "doc.on.doc")
                            .font(.caption)
                            .foregroundStyle(palette.textMuted)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Copy note")

                    Button(action: onEdit) {
                        Image(systemName: "pencil")
                            .font(.caption)
                            .foregroundStyle(palette.textMuted)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Edit note")

                    Button(action: onDelete) {
                        Image(systemName: "trash")
                            .font(.caption)
                            .foregroundStyle(palette.textMuted)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel("Delete note")
                }
            }

            // Markdown Body
            MarkdownNoteBody(content: note.content, palette: palette)

            // Tappable #tag Chips
            if !note.tags.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(note.tags, id: \.self) { tag in
                            Button {
                                onTapTag(tag)
                            } label: {
                                Text(tag)
                                    .font(.caption.weight(.medium))
                                    .foregroundStyle(palette.tagFg)
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 4)
                                    .background(palette.tagBg, in: Capsule())
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
                .padding(.top, 2)
            }
        }
        .padding(14)
        .background(palette.surface, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 16, style: .continuous)
                .stroke(note.pinned ? palette.borderPinned : palette.border, lineWidth: 1)
        )
        .contextMenu {
            Button(note.pinned ? "Unpin" : "Pin", systemImage: note.pinned ? "star.slash" : "star") {
                onTogglePin()
            }
            Button("Copy", systemImage: "doc.on.doc") {
                onCopy()
            }
            Button("Edit", systemImage: "pencil") {
                onEdit()
            }
            Divider()
            Button("Delete", systemImage: "trash", role: .destructive) {
                onDelete()
            }
        }
    }
}

/// Splits raw Markdown into prose blocks, bullet lists, and fenced code blocks
/// for crisp typography on iPhone 16.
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
                        .font(.subheadline)
                        .foregroundStyle(palette.text)
                        .fixedSize(horizontal: false, vertical: true)

                case .bullet(_, let text):
                    HStack(alignment: .firstTextBaseline, spacing: 7) {
                        Text("•")
                            .font(.subheadline.weight(.bold))
                            .foregroundStyle(palette.accent)
                        renderedInlineText(text)
                            .font(.subheadline)
                            .foregroundStyle(palette.text)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    .padding(.leading, 4)

                case .code(_, let language, let code):
                    VStack(alignment: .leading, spacing: 4) {
                        if !language.isEmpty {
                            Text(language)
                                .font(.caption2.monospaced())
                                .foregroundStyle(palette.textDim)
                        }
                        ScrollView(.horizontal, showsIndicators: false) {
                            Text(code)
                                .font(.caption.monospaced())
                                .foregroundStyle(palette.text)
                                .textSelection(.enabled)
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(10)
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
