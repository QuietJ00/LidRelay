import Foundation

// One read-only worker per app, attached to a local pipe or the existing SSH
// endpoint. Writes, approvals and file transfers never enter the retry path.
final class RelaySession: @unchecked Sendable {
    static let shared = RelaySession()
    static let changed = Notification.Name("LidRelay.workerChanged")
    private let serial = DispatchQueue(label: "org.lidrelay.session")
    private var connection: Connection?
    private var retryAfter = Date.distantPast
    private let state = NSLock()
    private var watching = false
    private var scheduled = false
    var live: Bool { state.withLock { watching } }

    private func invalidateViews() {
        DispatchQueue.main.async {
            guard !self.scheduled else { return }
            self.scheduled = true
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.22) {
                self.scheduled = false
                NotificationCenter.default.post(name: Self.changed, object: nil)
            }
        }
    }

    func reset() {
        serial.async {
            self.connection?.close()
            self.connection = nil
            self.retryAfter = .distantPast
            self.state.withLock { self.watching = false }
        }
    }

    func read(_ mode: String, body: Data?) -> Data? {
        let request: [String: String]
        if mode == "jobs" {
            request = ["op":"jobs"]
        } else if mode.hasPrefix("detail ") {
            request = ["op":"detail","id":String(mode.dropFirst(7))]
        } else if mode == "projects", let body,
                  var fields = try? JSONDecoder().decode([String:String].self, from: body),
                  fields.removeValue(forKey:"action") == "sync" {
            fields["op"] = "sync"
            request = fields
        } else { return nil }
        guard var bytes = try? JSONEncoder().encode(request), bytes.count < 65536 else { return nil }
        bytes.append(10)
        // fetch() runs on a background queue. One outstanding request keeps
        // memory bounded and an old reply cannot cross a reconnect.
        return serial.sync {
            guard Date() >= retryAfter else { return nil }
            if connection == nil {
                connection = Connection(changed: { [weak self] in self?.invalidateViews() },
                                        disconnected: { [weak self] channel in self?.disconnected(channel) })
            }
            guard let channel = connection, let value = channel.exchange(bytes) else {
                connection?.close()
                connection = nil
                retryAfter = Date().addingTimeInterval(30)
                state.withLock { watching = false }
                return nil
            }
            state.withLock { watching = channel.hasEvents }
            return value
        }
    }

    private func disconnected(_ channel: Connection) {
        // The previous listener may finish after a reset and a successful reconnect.
        serial.async {
            guard self.connection === channel else { return }
            self.connection = nil
            self.state.withLock { self.watching = false }
            channel.close()
            self.invalidateViews()
        }
    }

    private final class Connection: @unchecked Sendable {
        private let process = Process()
        private let input = Pipe(), output = Pipe()
        private let ready = DispatchSemaphore(value: 0)
        private let received = DispatchSemaphore(value: 0)
        private var reply: Data?
        private var handshaken = false
        private(set) var hasEvents = false
        private let changed: () -> Void

        private let disconnected: (Connection) -> Void

        init?(changed: @escaping () -> Void, disconnected: @escaping (Connection) -> Void) {
            self.disconnected = disconnected
            self.changed = changed
            guard Endpoint.prepare(process, mode: "session") == nil else { return nil }
            process.standardInput = input
            process.standardOutput = output
            process.standardError = FileHandle.nullDevice
            _ = fcntl(input.fileHandleForWriting.fileDescriptor, F_SETNOSIGPIPE, 1)
            do { try process.run() } catch { return nil }
            DispatchQueue.global(qos:.utility).async { self.listen() }
            guard ready.wait(timeout:.now() + 7) == .success, handshaken, process.isRunning else {
                close()
                return nil
            }
        }

        func close() {
            try? input.fileHandleForWriting.close()
            if process.isRunning { process.terminate() }
        }

        func exchange(_ bytes: Data) -> Data? {
            guard process.isRunning else { return nil }
            reply = nil
            do { try input.fileHandleForWriting.write(contentsOf:bytes) } catch { return nil }
            guard received.wait(timeout:.now() + 12) == .success else { return nil }
            return reply
        }

        private func listen() {
            var pending = Data()
            var expected: Int?
            var started = false
            defer {
                if started {
                    received.signal()
                    disconnected(self)
                } else { ready.signal() }
            }
            // A pipe can stay open for hours. Consume one available chunk
            // without waiting for a full buffer or end of file.
            let fd = output.fileHandleForReading.fileDescriptor
            var buffer = [UInt8](repeating:0, count:65536)
            while true {
                let n = buffer.withUnsafeMutableBytes { Darwin.read(fd, $0.baseAddress, $0.count) }
                if n < 0 && errno == EINTR { continue }
                guard n > 0 else { return }
                pending.append(contentsOf:buffer.prefix(n))
                while true {
                    if let size = expected {
                        guard pending.count >= size else { break }
                        reply = Data(pending.prefix(size))
                        pending.removeFirst(size)
                        expected = nil
                        received.signal()
                        continue
                    }
                    guard let end = pending.firstIndex(of:10) else {
                        if pending.count > 64 { return }
                        break
                    }
                    let header = String(decoding: pending[..<end], as: UTF8.self)
                    pending.removeSubrange(...end)
                    if !started {
                        guard header == "ready 1 1" || header == "ready 1 0" else { return }
                        started = true
                        handshaken = true
                        hasEvents = header == "ready 1 1"
                        ready.signal()
                    } else if header == "change" {
                        changed()
                    } else if header.hasPrefix("data "), let size = Int(header.dropFirst(5)),
                              (1...33554432).contains(size) {
                        expected = size
                    } else { return }
                }
            }
        }
    }
}

// Keep the existing order even after a partial update. Fail closed when a
// different selection, evicted cache, or an interrupted refresh changed it.
struct RowPatch<Row: Decodable & Identifiable>: Decodable where Row.ID == String {
    let base: String
    let order: [String]
    let changed: [Row]
    func applying(to rows: [Row], token: String?) -> [Row]? {
        guard token == base, Set(order).count == order.count else { return nil }
        var index = Dictionary(rows.map { ($0.id,$0) }, uniquingKeysWith: { _, new in new })
        for item in changed { index[item.id] = item }
        let result = order.compactMap { index[$0] }
        return result.count == order.count ? result : nil
    }
}
