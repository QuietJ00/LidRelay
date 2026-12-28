import SwiftUI

// Split long files before TextKit builds paragraph and glyph caches.
// Each slice preserves the original line number, including split long lines.
struct SourceSlice {
    let text: String
    let firstLine: Int
    static func split(_ text: String) -> [SourceSlice] {
        var pages = [SourceSlice]()
        var start = text.startIndex
        var first = 1
        var line = 1
        var count = 0
        for index in text.indices {
            if count >= 24000 || line - first >= 480 {
                pages.append(SourceSlice(text: String(text[start..<index]), firstLine: first))
                start = index
                first = line
                count = 0
            }
            if text[index].isNewline { line += 1 }
            count += 1
        }
        pages.append(SourceSlice(text: String(text[start...]), firstLine: first))
        return pages
    }
}
struct SourcePages: View {
    let text: String
    let target: FeedbackTarget
    @PanelState private var slices = [SourceSlice]()
    @PanelState private var page = 0
    var body: some View {
        VStack(spacing: 0) {
            if slices.isEmpty {
                ProgressView().controlSize(.small).frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                if slices.count > 1 {
                    HStack(spacing: 10) {
                        Text("\(slices[page].firstLine)행부터")
                        Spacer()
                        Button {
                            page -= 1
                        } label: {
                            Image(systemName: "chevron.left").frame(width: 24, height: 24)
                        }.disabled(page == 0).named("이전 구간")
                        Text("\(page+1) / \(slices.count)").monospacedDigit()
                        Button {
                            page += 1
                        } label: {
                            Image(systemName: "chevron.right").frame(width: 24, height: 24)
                        }.disabled(page + 1 >= slices.count).named("다음 구간")
                    }.font(.caption).foregroundStyle(.secondary).padding(.horizontal, 14).frame(height: 32)
                    Divider()
                }
                SourceView(text: slices[page].text, target: target, firstLine: slices[page].firstLine).id(page)
            }
        }.task {
            let pages = await Task.detached(priority: .userInitiated) { SourceSlice.split(text) }.value
            if !Task.isCancelled { slices = pages }
        }
    }
}
