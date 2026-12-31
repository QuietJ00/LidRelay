import SwiftUI

// The running row alone owns this connection. A cancelled view closes its SSH
// process without cancelling the job. Normal sync remains the recovery path.
struct LiveAnswer: View {
    let turn: Turn
    let board: PreviewBoard
    let model: Studio
    let deferWebView: Bool
    @PanelState private var text: String?

    private struct Frame: Decodable {
        let workspace: WorkFrame?
        let append: String?
        let replace: String?
    }

    /// The answer without a formula or mark that has only half arrived. Shown as they are, they
    /// would flash as raw signs and change the height of the line a moment later.
    static func steady(_ text: String) -> String {
        guard text.components(separatedBy: "```").count % 2 == 1 else { return text }
        var out = text[...]
        for (open, close) in [("\\(", "\\)"), ("\\[", "\\]")] {
            // A long rest is not a formula on its way, so it stays visible.
            if let start = out.range(of: open, options: .backwards), out[start.upperBound...].range(of: close) == nil,
               out[start.upperBound...].count < 400 { out = out[..<start.lowerBound] }
        }
        if out.hasSuffix("\\") { out = out.dropLast() }
        let from = out.lastIndex(of: "\n").map(out.index(after:)) ?? out.startIndex
        let line = out[from...]
        if !line.contains("`"), line.components(separatedBy: "**").count % 2 == 0, let mark = line.range(of: "**", options: .backwards) {
            return String(out[..<mark.lowerBound] + out[mark.upperBound...])
        }
        return String(out)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let value = (text ?? turn.streamText).map(Self.steady), !value.isEmpty {
                AnswerBody(text: value, board: board, deferWebView: deferWebView).equatable()
            } else if !turn.answer.isEmpty {
                RunningSummary(text: turn.answer)
            }
        }
        .task(id: turn.id) {
            var pause = 5
            while !Task.isCancelled {
                let connected = await follow()
                if Task.isCancelled { return }
                // Offline, every attempt fails. Do not start a connection every five seconds.
                pause = connected ? 5 : min(40, pause * 2)
                do { try await Task.sleep(for: .seconds(pause)) } catch { return }
            }
        }
    }

    /// Returns false when the runner could not be reached.
    @MainActor private func follow() async -> Bool {
        let process = Process()
        guard Endpoint.prepare(process, mode: "stream \(turn.id) live") == nil else { return false }
        let output = Pipe()
        process.standardInput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        process.standardOutput = output
        do { try process.run() } catch { return false }
        defer { if process.isRunning { process.terminate() } }
        await withTaskCancellationHandler {
            do {
                for try await line in output.fileHandleForReading.bytes.lines {
                    guard !Task.isCancelled, line.utf8.count <= 400_000 else { return }
                    let frame = try JSONDecoder().decode(Frame.self, from: Data(line.utf8))
                    if let work = frame.workspace, model.current?.id == turn.id,
                       model.current?.status == "running",
                       model.current?.attemptID == nil || model.current?.attemptID == work.attempt {
                        if board.feed.receive(work,run:turn.id), !board.visible,
                           !board.tabs.contains(where: { $0.liveRun == turn.id }) {
                            board.workspace(turn.id)
                        }
                    }
                    if let replacement = frame.replace {
                        text = replacement
                    } else if let delta = frame.append, let count = text?.utf8.count {
                        guard count + delta.utf8.count <= 192_000 else { return }
                        text?.append(delta)
                    }
                }
            } catch { return }
        } onCancel: {
            if process.isRunning { process.terminate() }
        }
        // The output closes a moment before the process ends.
        for _ in 0..<10 where process.isRunning && !Task.isCancelled { try? await Task.sleep(for: .milliseconds(50)) }
        return process.isRunning || process.terminationStatus == 0
    }
}
