// Runs the shipped Markdown step of answers without a web page.
import Foundation
import JavaScriptCore

let js = JSContext()!
js.exceptionHandler = { _, error in fatalError(error?.toString() ?? "script error") }
func load(_ name: String) { js.evaluateScript(try! String(contentsOfFile: "Resources/Answer/" + name, encoding: .utf8)) }
js.evaluateScript("""
var window=globalThis,self=globalThis,document={getElementById:()=>({hasChildNodes:()=>false})};
var ResizeObserver=class{observe(){}},DOMPurify={sanitize:x=>x};
""")
load("marked.umd.js")
load("answer.js")
func html(_ source: String) -> String {
    js.setObject(source, forKeyedSubscript: "source" as NSString)
    return js.evaluateScript("markdown(source,[])")!.toString().trimmingCharacters(in: .whitespacesAndNewlines)
}
let slot = "<span class=\"math-slot\" data-formula=\"0\"></span>"
for (source, want) in [
    // Seen in a real answer: a formula and a bracket inside, a Korean particle right after.
    ("배는 1개에 **\\(\\frac{16{,}250}{11}\\)원 (약 1,477.27원)**입니다.", "<p>배는 1개에 <strong>\(slot)원 (약 1,477.27원)</strong>입니다.</p>"),
    ("값은**(3)**이다", "<p>값은<strong>(3)</strong>이다</p>"),
    ("**`a**b`(x)**는", "<p><strong><code>a**b</code>(x)</strong>는</p>"),
    ("**굵게**, *기울임* 그리고 2 ** 3 (4)** 5", "<p><strong>굵게</strong>, <em>기울임</em> 그리고 2 ** 3 (4)** 5</p>"),
    ("`**(x)**는`", "<p><code>**(x)**는</code></p>"),
    ("\\*\\*(x)\\*\\*는", "<p>**(x)**는</p>"),
] {
    let got = html(source)
    precondition(got == want, "\(source)\n got \(got)\nwant \(want)")
}
print("PASS answer Markdown")
