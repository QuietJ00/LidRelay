import SwiftUI

// The running row alone owns this connection. A cancelled view closes its SSH
// process without cancelling the job. Normal sync remains the recovery path.
struct LiveAnswer: View {
    let turn: Turn
    let board: PreviewBoard
    let model: Studio
    let deferWebView: Bool
    @PanelState private var text: String?
    @Environment(\.scenePhase) private var phase

    private struct Frame: Decodable {
        let workspace: WorkFrame?
        let append: String?
        let replace: String?
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let value = text ?? turn.streamText, !value.isEmpty {
                AnswerBody(text: value, board: board, deferWebView: deferWebView).equatable()
            } else if !turn.answer.isEmpty {
                RunningSummary(text: turn.answer)
            }
        }
        .task(id: phase) {
            guard phase != .background else { return }
            while !Task.isCancelled {
                await follow()
                if Task.isCancelled { return }
                do { try await Task.sleep(for: .seconds(5)) } catch { return }
            }
        }
    }

    @MainActor private func follow() async {
        let process = Process()
        guard Endpoint.prepare(process, mode: "stream \(turn.id) live") == nil else { return }
        let output = Pipe()
        process.standardInput = FileHandle.nullDevice
        process.standardError = FileHandle.nullDevice
        process.standardOutput = output
        do { try process.run() } catch { return }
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
    }
}
