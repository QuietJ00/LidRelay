"""Build only the fixed SwiftUI fixture on a disposable Mac. No project code or account access."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

from platform_worker import simulator, Unavailable, test_failure

FILES = {
    "Package.swift": """// swift-tools-version: 5.9
import PackageDescription
let package = Package(name: "LayoutFixture", platforms: [.macOS(.v13), .iOS(.v16)],
  products: [.library(name: "LayoutFixture", targets: ["LayoutFixture"])],
  targets: [.target(name: "LayoutFixture"), .testTarget(name: "LayoutFixtureTests", dependencies: ["LayoutFixture"])])
""",
    "Sources/LayoutFixture/Panel.swift": """
import SwiftUI
public struct Panel: View {
    public init() {}
    public var body: some View {
        HStack { Text("Project").lineLimit(1); Spacer(); Button("Save") {} }.padding()
    }
}
""",
    "Tests/LayoutFixtureTests/LayoutTests.swift": """
import XCTest
import SwiftUI
import LayoutFixture
final class LayoutTests: XCTestCase {
    @MainActor func testLayout() async throws {
        for width in [320, 390, 768] {
            for scheme in [ColorScheme.light, .dark] {
                let content = Panel().frame(width:CGFloat(width), height:90).environment(\\.colorScheme,scheme)
                let bitmap = try XCTUnwrap(ImageRenderer(content:content).cgImage)
                XCTAssertEqual(bitmap.width, width)
                XCTAssertEqual(bitmap.height, 90)
            }
        }
    }
}
"""}


def main():
    assert test_failure("FAIL: test_login (LoginTests)")
    assert not test_failure("sh: jest: command not found")
    assert not test_failure("** BUILD FAILED **")
    assert test_failure("3 tests completed, 1 failed\nFAILURE: Build failed with an exception.\nBUILD FAILED in 2s")
    assert not test_failure("> Could not resolve all files\nBUILD FAILED in 2s")
    assert not test_failure("ModuleNotFoundError: example")
    target = sys.argv[1]
    assert target in ("macos", "ios")
    if target=="macos":
        with tempfile.TemporaryDirectory() as folder:
            source = Path(folder)/"main.swift"
            source.write_text(FILES["Sources/LayoutFixture/Panel.swift"] + """
import AppKit
@main struct Smoke { @MainActor static func main() {
// Hosted Intel VMs can abort in Metal when creating a bitmap. Exercise
// AppKit layout there and additionally render bitmaps on a graphics-capable Mac.
let headless = ProcessInfo.processInfo.environment["GITHUB_ACTIONS"] == "true"
if !headless { NSApplication.shared.setActivationPolicy(.accessory) }
for width in [320,390,768] {
    for scheme in [ColorScheme.light, .dark] {
        let view = Panel().frame(width:CGFloat(width),height:90).environment(\\.colorScheme,scheme)
        let host = NSHostingView(rootView:view)
        let size = host.fittingSize
        guard size == NSSize(width:CGFloat(width),height:90) else { exit(1) }
        host.setFrameSize(size)
        host.layoutSubtreeIfNeeded()
        if !headless {
            guard let image=ImageRenderer(content:view).cgImage, image.width == width, image.height == 90 else { exit(1) }
        }
        print("PASS",width,scheme)
    }
}
} }
""")
            subprocess.run(["/usr/bin/swiftc", "-parse-as-library", "main.swift", "-o", "fixture"],cwd=folder,timeout=150,check=True)
            subprocess.run(["./fixture"],cwd=folder,timeout=25,check=True)
        return
    if target=="ios":
        try:
            simulator()
        except (OSError, Unavailable, subprocess.SubprocessError):
            print("::warning::iOS simulator unavailable. No iOS execution verified.")
            return
    worker=Path(__file__).resolve().with_name("platform_worker.py")
    with tempfile.TemporaryDirectory() as temp:
        packet=Path(temp)/"snapshot.json"
        packet.write_text(json.dumps({"platform":target,"files":FILES}))
        cmd=[sys.executable,"-I","-B",str(worker),"--isolated",str(packet)]
        data=json.loads(subprocess.check_output(cmd,cwd=temp,timeout=550,env={
            **os.environ,"LIDRELAY_TEST_SCHEME":"LayoutFixture","LIDRELAY_FIXTURE_LOG":"1"}))
        print(target, data)
        if data["status"]!="passed":
            raise SystemExit(1)


if __name__=="__main__":
    main()
