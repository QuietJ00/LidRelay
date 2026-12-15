import Foundation

// Exercise the same payload boundary as libraryCall, including older runners.
func checkEnvironmentContract() throws {
    func decode(_ json: String) throws -> LibraryReply {
        try JSONDecoder().decode(LibraryReply.self, from: Data(json.utf8))
    }
    var patch = FilePatch("test", Data("처음\n같음\n끝\n".utf8), Data("시작\n같음\n완료\n".utf8))
    precondition(patch.sections.count == 2)
    patch.selected = [1]
    precondition(patch.output() == Data("처음\n같음\n완료\n".utf8))
    patch.selected = []
    precondition(patch.output() == patch.before)
    let active = try JSONDecoder().decode(Conversation.self, from: Data("""
        {"id":"job","thread":"t","folder":"","title":"Test","status":"running","label":"running",
         "profile":"balanced","pinned":false,"archived":false,"finished":false,"time":1,
         "attemptID":"test","resumable":false}
        """.utf8))
    precondition(active.isActive && active.attemptID == "test" && active.resumable == false)
    let scan = try decode("""
        {"tools":[{"id":"node","name":"Node.js","found":true,"version":"24.21.0","installable":true,"relevant":false},
                  {"id":"go","name":"Go","found":false}],
         "cliUpdates":[{"id":"codex","state":"waiting"}],"automaticCLI":true}
        """)
    precondition(scan.tools?.count == 2 && scan.tools?.first?.version == "24.21.0")
    precondition(scan.pendingCLI && scan.automaticCLI == true)
    let list = try decode("""
        {"upgrades":{"formula:node":"25"},"tools":[{"id":"cask:test","name":"Test","found":false,
          "pendingUpgrades":{"node":"25"},"upgrades":{"node":"25"},"installable":true}]}
        """)
    precondition(list.upgrades?["formula:node"] == "25")
    precondition(list.tools?.first?.pendingUpgrades.isEmpty == true && list.tools?.first?.installable == false)
    let approval = try decode(#"{"upgradeNeeded":{"node":"25"}}"#)
    precondition(approval.upgradeNeeded?["node"] == "25")
    do {
        _ = try decode(#"{"tools":[{"id":"node","name":"Node.js"}]}"#)
        preconditionFailure("Missing detection state accepted")
    } catch DecodingError.keyNotFound(let key, _) {
        precondition(key.stringValue == "found")
    }
    print("Environment response checks passed")
}
