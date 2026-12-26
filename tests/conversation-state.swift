for status in ["running", "queued", "failed", "interrupted", "paused_quota", "waiting_reset", "approval", "unknown"] {
    precondition(ConversationState.active(status, finished: false) == ["running", "queued"].contains(status))
    precondition(ConversationState.canTrash(status, finished: false) == ["failed", "interrupted", "paused_quota"].contains(status))
    precondition(!ConversationState.active(status, finished: true))
}
precondition(ConversationState.canTrash("verified", finished: true))
for text in ["", " ", "\n", "\t \u{3000}"] {
    precondition(!ConversationState.hasDraft(text, hasFiles: false, hasReference: false, hasFork: false))
    precondition(ConversationState.hasDraft(text, hasFiles: true, hasReference: false, hasFork: false))
    precondition(ConversationState.hasDraft(text, hasFiles: false, hasReference: true, hasFork: false))
    precondition(ConversationState.hasDraft(text, hasFiles: false, hasReference: false, hasFork: true))
}
precondition(ConversationState.hasDraft(" 가 ", hasFiles: false, hasReference: false, hasFork: false))
print("PASS conversation activity, trash eligibility and protected drafts")
