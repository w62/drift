import SwiftUI

/// Sheet editor used for both new note capture and editing an existing note.
struct CaptureSheet: View {
    let title: String
    let initialText: String
    let palette: DriftPalette
    let onSave: (String) -> Bool

    @Environment(\.dismiss) private var dismiss
    @State private var text: String
    @FocusState private var isFocused: Bool

    init(title: String, initialText: String = "", palette: DriftPalette, onSave: @escaping (String) -> Bool) {
        self.title = title
        self.initialText = initialText
        self.palette = palette
        self.onSave = onSave
        _text = State(initialValue: initialText)
    }

    private var metrics: DriftTextMetrics {
        DriftCoreBridge.wordCharCounts(for: text)
    }

    private var liveTags: [String] {
        DriftCoreBridge.extractTags(from: text)
    }

    private var canSave: Bool {
        !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                ZStack(alignment: .topLeading) {
                    if text.isEmpty {
                        Text("Jot down a thought, snippet, or #tag...")
                            .font(.body)
                            .foregroundStyle(palette.textDim)
                            .padding(.horizontal, 20)
                            .padding(.top, 16)
                            .allowsHitTesting(false)
                    }

                    TextEditor(text: $text)
                        .font(.body)
                        .foregroundStyle(palette.textStrong)
                        .scrollContentBackground(.hidden)
                        .padding(.horizontal, 14)
                        .padding(.top, 8)
                        .focused($isFocused)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .background(palette.surface)

                // Live detected #tags preview
                if !liveTags.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach(liveTags, id: \.self) { tag in
                                Text(tag)
                                    .font(.caption.weight(.medium))
                                    .foregroundStyle(palette.tagFg)
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 4)
                                    .background(palette.tagBg, in: Capsule())
                            }
                        }
                        .padding(.horizontal, 16)
                        .padding(.vertical, 8)
                    }
                    .background(palette.elevated)
                }

                // Bottom Metrics Bar
                HStack {
                    let wLabel = metrics.words == 1 ? "word" : "words"
                    let cLabel = metrics.chars == 1 ? "char" : "chars"
                    Text("\(metrics.words) \(wLabel) · \(metrics.chars) \(cLabel)")
                        .font(.caption.monospaced())
                        .foregroundStyle(palette.textMuted)

                    Spacer()

                    Button {
                        text.append(text.isEmpty || text.hasSuffix(" ") || text.hasSuffix("\n") ? "#" : " #")
                    } label: {
                        Text("#tag")
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(palette.accent)
                            .padding(.horizontal, 10)
                            .padding(.vertical, 5)
                            .background(palette.tagBg, in: Capsule())
                    }
                    .buttonStyle(.plain)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 10)
                .background(palette.canvas)
                .overlay(alignment: .top) {
                    Rectangle().fill(palette.border).frame(height: 1)
                }
            }
            .background(palette.canvas)
            .navigationTitle(title)
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                        .foregroundStyle(palette.textMuted)
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button("Save") {
                        if onSave(text) {
                            dismiss()
                        }
                    }
                    .fontWeight(.semibold)
                    .foregroundStyle(canSave ? palette.accent : palette.textDim)
                    .disabled(!canSave)
                }
            }
            .onAppear {
                isFocused = true
            }
        }
    }
}
