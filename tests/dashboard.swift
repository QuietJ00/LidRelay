import Foundation

// Drive the real store through its asynchronous callback, without a live endpoint.
@MainActor func checkDashboard() async throws {
    let name = "dashboard-tests." + UUID().uuidString
    let defaults = UserDefaults(suiteName: name)!
    defer { defaults.removePersistentDomain(forName: name) }
    func idle(_ store: Store) async throws {
        for _ in 0..<250 {
            if store.busy.isEmpty { return }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        fatalError("Dashboard did not finish refreshing")
    }
    let groups = Store.providerKeys.map { Group(key: $0, title: $0, rows: []) }
    let usage = try JSONEncoder().encode(Packet(jobs: nil, skipped: nil, groups: groups))
    let jobs = try JSONEncoder().encode(Packet(jobs: [], skipped: 2, groups: nil))
    let initial = Store(defaults: defaults, fetchMode: { _ in fatalError("Unexpected fetch") })
    precondition(initial.enabled == Set(Store.providerKeys))
    initial.errors["usage"] = "error"
    Store.providerKeys.forEach { initial.setEnabled($0, false) }
    precondition(initial.problem == nil && defaults.stringArray(forKey: "enabledProviders") == [])
    defaults.set(usage, forKey: "usage")
    defaults.set(Date(), forKey: "usageTime")
    let restored = Store(defaults: defaults) { mode in
        precondition(mode == "jobs")
        return (jobs, nil)
    }
    precondition(restored.enabled.isEmpty && restored.groups.isEmpty && restored.bar.isEmpty)
    var responses = 0
    restored.update = { responses += 1 }
    restored.all()
    precondition(!restored.busy.contains("usage"))
    for _ in 0..<20 { restored.refreshAfterChange() }
    try await idle(restored)
    precondition(responses == 2 && restored.skipped == 2, "Missed or duplicate refresh")

    for (data, error) in [(nil, "offline" as String?), (Data("{".utf8), nil), (usage, nil)] as [(Data?, String?)] {
        let broken = Store(defaults: defaults) { _ in (data, error) }
        let last = broken.last["jobs"]
        broken.refresh("jobs")
        try await idle(broken)
        precondition(broken.problem != nil && broken.skipped == 2 && broken.last["jobs"] == last)
        precondition(defaults.data(forKey: "jobs") == jobs, "Failed fetch replaced valid cache")
    }

    defaults.removePersistentDomain(forName: name)
    defaults.set(["CODEX", "CLAUDE", "INVALID"], forKey: "enabledProviders")
    let changing = Store(defaults: defaults) { mode in
        precondition(["usage CLAUDE,CODEX", "usage CODEX,ANTIGRAVITY"].contains(mode))
        return (usage, nil)
    }
    precondition(changing.enabled == ["CLAUDE", "CODEX"])
    changing.refresh("usage")
    changing.setEnabled("CLAUDE", false)
    changing.setEnabled("ANTIGRAVITY", true)
    var snapshots = [[String]]()
    changing.update = { [weak changing] in snapshots.append(changing!.groups.map(\.key)) }
    try await idle(changing)
    precondition(snapshots == [["CODEX"], ["CODEX", "ANTIGRAVITY"]])
    defaults.set(["ANTIGRAVITY"], forKey: "enabledProviders")
    precondition(Store(defaults: defaults).groups.map(\.key) == ["ANTIGRAVITY"])

    defaults.removePersistentDomain(forName: name)
    let toggled = Store(defaults: defaults) { mode in
        precondition(mode == "usage" || mode == "usage CODEX")
        return (usage, nil)
    }
    toggled.refresh("usage")
    Store.providerKeys.forEach { toggled.setEnabled($0, false) }
    toggled.setEnabled("CODEX", true)
    responses = 0
    toggled.update = { responses += 1 }
    try await idle(toggled)
    precondition(responses == 2 && toggled.groups.map(\.key) == ["CODEX"])

    // A failed lookup keeps the last reading and marks it; a later success clears the mark.
    defaults.removePersistentDomain(forName: name)
    defaults.set(["CODEX"], forKey: "enabledProviders")
    func reading(_ rows: [WindowRow], _ stale: Bool) throws -> Data {
        try JSONEncoder().encode(Packet(jobs: nil, skipped: nil, groups: [Group(key: "CODEX", title: "Codex", rows: rows, stale: stale)]))
    }
    let row = WindowRow(window: "1440분", remaining: 40, reset: nil, text: nil)
    var answers = [try reading([], true), try reading([row], false), try reading([], true), try reading([row], false)]
    let failing = Store(defaults: defaults) { _ in (answers.removeFirst(), nil) }
    for (rows, stale) in [(0, true), (1, false), (1, true), (1, false)] {
        failing.refresh("usage")
        try await idle(failing)
        precondition(failing.groups.count == 1 && failing.groups[0].ordered.count == rows && failing.groups[0].stale == stale)
    }
    print("PASS dashboard refresh, recovery and provider changes")
}
