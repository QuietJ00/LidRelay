import Foundation

enum ConversationState {
    enum Mark: Equatable {
        case running, waiting, attention, failed, done
        /// A decision is still open, or something ended that needs a look.
        var needsLook: Bool { self == .attention || self == .failed }
    }
    static func mark(_ status: String) -> Mark? {
        switch status {
        case "running", "queued": return .running
        case "paused_quota", "waiting_reset": return .waiting
        case "awaiting_action", "needs_user", "review_incomplete", "review_required": return .attention
        case "tests_failed", "needs_fix", "failed", "interrupted", "agent_denied": return .failed
        case "verified", "agent_done", "ai_reviewed": return .done
        default: return nil
        }
    }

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
