// Fixture for the read-only transport. Never reach a configured host.
enum Endpoint {
    static var starts = 0
    static func prepare(_ task: Process, mode: String) -> String? {
        precondition(mode == "session")
        starts += 1
        task.executableURL = URL(fileURLWithPath:"/bin/sh")
        let script = #"""
        printf 'ready 1 1\n'
        while IFS= read -r _; do
            printf 'change\ndata 11\n{"ok":'
            sleep 0.01
            printf 'true}'
        done
        """#
        let drop = "printf 'ready 1 1\\n'; read -r line; printf 'data 11\\n{\"ok\":true}'; sleep 0.08"
        task.arguments = ["-c", starts == 2 ? "echo unsupported" : (starts == 4 ? drop : script)]
        return nil
    }
}

let session = RelaySession.shared
let ok = Data(#"{"ok":true}"#.utf8)
precondition(session.read("submit",body:nil) == nil)
precondition(session.read("projects",body:Data(#"{"action":"move"}"#.utf8)) == nil)
precondition(Endpoint.starts == 0)
precondition(session.read("jobs",body:nil) == ok)
precondition(session.read("projects",body:Data(#"{"action":"sync"}"#.utf8)) == ok)
precondition(session.live && Endpoint.starts == 1)
session.reset()
precondition(session.read("jobs",body:nil) == nil && !session.live)
precondition(session.read("jobs",body:nil) == nil && Endpoint.starts == 2)
session.reset()
precondition(session.read("jobs",body:nil) == ok && Endpoint.starts == 3)
session.reset()
precondition(session.read("jobs",body:nil) == ok && Endpoint.starts == 4)
let deadline = Date().addingTimeInterval(2)
while session.live && Date() < deadline { Thread.sleep(forTimeInterval:0.01) }
precondition(!session.live, "Idle EOF left the worker marked live")
precondition(session.read("jobs",body:nil) == ok && Endpoint.starts == 5)
session.reset()
print("PASS session reuse, fragmented replies, legacy fallback and reconnect")
