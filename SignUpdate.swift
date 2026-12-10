// Offline release tool. The private key must stay outside the checkout.
import Foundation
import CryptoKit
let args = CommandLine.arguments
guard args.count == 5, let build=Int(args[3]), build > 0 else { fatalError("key archive build bundleID") }
let key = try Curve25519.Signing.PrivateKey(rawRepresentation: Data(contentsOf:URL(fileURLWithPath:args[1])))
let zip = try Data(contentsOf:URL(fileURLWithPath:args[2]))
let digest = SHA256.hash(data:zip).map { String(format:"%02x",$0) }.joined()
let signature = try key.signature(for:Data("\(args[4])\n\(build)\n\(digest)".utf8))
let record:[String:Any] = ["app":args[4],"build":build,"sha256":digest,"signature":signature.base64EncodedString()]
FileHandle.standardOutput.write(try JSONSerialization.data(withJSONObject:record, options:.sortedKeys))
