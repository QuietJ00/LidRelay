import Foundation

struct RunStage: Decodable {
    struct Usage: Decodable {
        let reported: String?
        let input, output, cached: Int?
    }
    let effort: String?
    let usage: [Usage]?
    let skills: [String]?, helpers: [String: Int]?, capabilityWarning: String?
    let name: String, cycle: Int, provider: String, model: String, status: String, duration: String, retries: Int
}
struct PublishedFile: Equatable, Decodable {
    var working: Bool? = nil
    var baseSHA: String? = nil
    var key: String? = nil
    let name: String
    let bytes: Int
    let sha: String
}
struct PendingRequest: Equatable, Decodable {
    var mode: String? = nil
    var impact: String? = nil
    let description: String
    let nonce: String
}
struct VisualPage: Decodable {
    let id, source: String
    let noted: Bool
}
struct RunDetail: Decodable {
    let visualCoverage: [VisualPage]?
    let attachmentNotes: [String]?
    var hasRecording: Bool? = nil
    let baselines: [Bool]?
    let mission: MissionReport?
    let platformChecks: [PlatformResult]?, screenNames: [String]?
    let approval: PendingRequest?
    let agent: Bool?
    let files: [PublishedFile]?
    var filesError: String? = nil
    var wholeProject: Bool? = nil
    let id: String, name: String, label: String, phase: String, cycle: Int, max: Int, elapsed: String, started: String
    struct Course: Codable { let mode: String?, by: String?, reason: String?, hardest: String?, checked: String?, escalated: Bool?, split: String?, splitReason: String? }
    let course: Course?
    let approvedAt: String?, archived: Bool?, finished: Bool?, version: Int?, originalLabel: String?, parent: String?,
        child: String?
    let tokens: UInt64?
    let reason: String, verification: String, review: String, stages: [RunStage], result: String?, wake: String?
}
