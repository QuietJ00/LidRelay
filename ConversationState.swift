import Foundation

enum ConversationState {
    // A failed run can be resumed even though no worker is active.
    static func active(_ status: String, finished: Bool) -> Bool {
        !finished && (status == "running" || status == "queued")
    }

    static func canTrash(_ status: String, finished: Bool) -> Bool {
        finished || ["failed", "interrupted", "paused_quota"].contains(status)
    }

    static func hasDraft(_ text: String, hasFiles: Bool, hasReference: Bool, hasFork: Bool) -> Bool {
        hasFiles || hasReference || hasFork || !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    }
}
