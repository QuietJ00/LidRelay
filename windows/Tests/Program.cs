using Relay;
using System.Text.Json;
using System.Text;

if (args.Length > 0 && (args[0] == "fixture" || Path.GetFileNameWithoutExtension(Environment.ProcessPath)=="codex"))
{
    Console.InputEncoding = Console.OutputEncoding = new UTF8Encoding(false);
    var text = await Console.In.ReadToEndAsync();
    if (text.Contains("WAIT")) await Task.Delay(30000);
    if (args.Contains("exec"))
    {
        Console.WriteLine(JsonSerializer.Serialize(new { type = "item.completed", item = new { type = "agent_message", text = text.Contains("한글") ? "초안" : "missing" } }));
    }
    else Console.WriteLine(text.Contains("초안") ? "검토됨" : "missing");
    return;
}
if (args.Contains("live"))
{
    foreach (var (name, file) in new[] { ("GPT", "codex"), ("Claude", "claude"), ("Gemini", "agy") })
    {
        if (args.Length > 1 && args[1] != name) continue;
        var p = new Provider(name, Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), ".local", "bin", file));
        using var timeout = new CancellationTokenSource(TimeSpan.FromSeconds(75));
        try
        {
            var r = await p.Ask("Reply only with OK. No tools.", timeout.Token);
            Console.WriteLine(name + " " + (r.Trim() == "OK" ? "OK" : "unexpected reply"));
        }
        catch (Exception ex) { Console.WriteLine(name + " " + ex.Message); }
    }
    return;
}
void Check(bool ok, string label)
{
    if (!ok) throw new Exception(label); Console.WriteLine("PASS " + label);
}
var a = new Provider("GPT", Environment.ProcessPath!, "fixture");
var b = new Provider("Claude", Environment.ProcessPath!, "fixture");
var chat = new Chat();
foreach (var setup in CliInstall.Catalog)
{
    Check(setup.Source.Scheme == "https" && setup.Digest.Length == 64 &&
        (setup.Source.Host is "releases.openai.com" or "downloads.claude.ai" or "antigravity.google") &&
        setup.PowerShell.Contains("-MaximumRedirection 0") && !setup.PowerShell.Contains("ExecutionPolicy"),
        setup.Command + " official install source");
}
if (OperatingSystem.IsWindows())
{
    var setup = CliInstall.Catalog[0];
    string hash = Convert.ToHexString(System.Security.Cryptography.SHA256.HashData(Encoding.UTF8.GetBytes("Write-Host fixture")));
    foreach (var ok in new[]{true,false})
    {
        var start = setup.StartInfo();
        var cmd = start.ArgumentList.Last();
        var request = cmd.Split('\n').Single(line => line.Contains("Invoke-WebRequest"));
        cmd = cmd.Replace(request, "$response = @{ RawContentStream = [IO.MemoryStream]::new([Text.Encoding]::UTF8.GetBytes('Write-Host fixture')) }")
            .Replace("Read-Host 'Press Enter to close'", "Write-Host 'closed'");
        if(ok) cmd = cmd.Replace(setup.Digest,hash);
        if(cmd.Contains("Invoke-WebRequest") || cmd.Contains("https://")) throw new Exception("Network not allowed in installer tests");
        start.ArgumentList[start.ArgumentList.Count - 1] = cmd;
        using var process = System.Diagnostics.Process.Start(start)!;
        if (!process.WaitForExit(20000)) { process.Kill(); throw new TimeoutException(); }
        Check(process.ExitCode == (ok ? 0 : 1), "PowerShell validation " + ok);
    }
}
var probe = Directory.CreateTempSubdirectory("relay-probe-");
try
{
    File.WriteAllText(Path.Combine(probe.FullName,"codex.cmd"),"");
    Check(Provider.Discover([probe.FullName]).Count == 0, "Ignore unknown command wrappers");
    var module = probe.CreateSubdirectory("node_modules/@anthropic-ai/claude-code");
    File.WriteAllText(Path.Combine(module.FullName,"claude.exe"),"");
    Check(Provider.Discover([probe.FullName,probe.FullName]).Single().Name=="Claude","Claude native npm package");
    File.WriteAllText(Path.Combine(probe.FullName,"agy.exe"),"");
    File.WriteAllText(Path.Combine(probe.FullName,"node.exe"),"");
    File.WriteAllText(Path.Combine(probe.CreateSubdirectory("node_modules/@openai/codex/bin").FullName,"codex.js"),"");
    Check(Provider.Discover([probe.FullName]).Count == 3,"Mixed native and npm providers");
}
finally { probe.Delete(true); }
Check(new Provider("Gemini", "").Decode("""{"event":"result","result":{"status":"SUCCESS","response":"verified"}}""") == "verified", "Gemini final event");
Check(a.Decode("""{"type":"item.completed","item":{"type":"agent_message","phase":"commentary","text":"partial"}}""") == "", "No partial success");
Check(a.Decode("""{"type":"item.completed","item":{"type":"command_execution","text":"secret"}}""") == "", "No command output");
var t = await Session.Run(chat, "한국어", "attachment-data 한글", a, null, _ => { }, default);
Check(t.Answer == "초안", "Solo with UTF8 attachment");
chat.Turns.Add(t);
var stages = new List<string>();
var result = await Session.Run(chat, "한글", "", a, b, stages.Add, default);
Check(result.Answer == "검토됨" && stages.Count == 2, "Collaboration");
var failed = await Session.Run(chat, "한글", "", a, b with { Exe = "missing-" + Guid.NewGuid() }, _ => { }, default);
Check(failed.Answer == "초안" && failed.Source.Contains("실패"), "Failed reviewer keeps original");
var dir = Directory.CreateTempSubdirectory();
try
{
    chat.Save(dir.FullName); chat.Turns.Add(result); chat.Save(dir.FullName);
    var read = JsonSerializer.Deserialize<Chat>(File.ReadAllText(dir.GetFiles().Single().FullName))!;
    Check(read.Turns.Count == 2 && read.Turns[1] == result, "Saved and reopened conversation");
    Check(!read.Prompt("next", "").Contains("attachment-data"), "No extra attachments");
}
finally { dir.Delete(true); }
using var stop = new CancellationTokenSource(500);
try { await Session.Run(chat, "WAIT", "", a, b, _ => { }, stop.Token); throw new Exception("Did not cancel"); }
catch (OperationCanceledException) { Console.WriteLine("PASS cancel"); }
var folder = Directory.CreateTempSubdirectory();
try
{
    var file = Path.Combine(folder.FullName, "sample.pptx");
    using (var zip = System.IO.Compression.ZipFile.Open(file, System.IO.Compression.ZipArchiveMode.Create))
    {
        foreach (var part in new[] { "slides/slide1", "notesSlides/notesSlide1" })
        {
            using var w = new StreamWriter(zip.CreateEntry("ppt/" + part + ".xml").Open());
            w.Write("<root><p><t>" + part + "</t></p></root>");
        }
    }
    var data = Inputs.Bundle([file]);
    Check(data.Contains("slides/slide1") && data.Contains("notesSlides/notesSlide1"), "Presentation and speaker notes");
    File.WriteAllText(file + ".txt", "bad\0data");
    try { Inputs.Bundle([file, file + ".txt"]); throw new Exception("Partial upload"); } catch (IOException) { Check(true, "Attachment fails as a unit"); }
    chat.Project = "project";
    Check(chat.Matches("초안", 0, "project") && !chat.Matches("초안", 1, "project"), "Search and project");
    var branch = chat.Fork(1); Check(branch.Id != chat.Id && branch.Turns.Count == 1 && branch.Project == "project", "Independent branch");
    branch.Trashed = true; Check(!branch.Matches("", 0, null) && branch.Matches("", 2, null), "Trash");
    var phases = new List<string>();
    var routed = await Pipeline.Run(chat, "한글", "", [a, b], phases.Add, default);
    Check(phases.Count == 4 && routed.Answer == "초안", "Orchestrated review and decision");
}
finally { folder.Delete(true); }
var outputs = Directory.CreateTempSubdirectory();
try
{
    foreach (var ext in new[] { "docx", "xlsx", "pptx" })
    {
        var path = Path.Combine(outputs.FullName, "data." + ext);
        Export.Write(path, "# 제목\n한글 결과\n# 다음\n두 번째");
        Check(Inputs.Read(path).Contains("한글 결과"), "Export + reopen " + ext);
    }
}
finally { outputs.Delete(true); }
var changes = Directory.CreateTempSubdirectory();
try
{
    var path = Path.Combine(changes.FullName, "hello.cs");
    File.WriteAllText(path, "before");
    var patch = new Change(path, "```cs\nafter\n```");
    var backup = patch.Apply();
    Check(File.ReadAllText(backup) == "before" && File.ReadAllText(path) == "after\n", "Replace with backup");
    try { patch.Apply(); throw new Exception("Stale write"); } catch (IOException) { Check(true, "Reject stale approval"); }
}
finally { changes.Delete(true); }

if (args.Contains("sample")) Export.Write("sample.pptx", "# Windows Local\nLidRelay\n# 검증\n한글 문장 테스트");
var preferences = new Options();
preferences.Choices["Claude"] = new(true, "sonnet", "high");
Check(preferences.Configure(b).Model == "sonnet" && preferences.Configure(b).Effort == "high", "Saved provider selection");
preferences.Choices["Claude"] = new(true, "--unsafe", "unknown");
Check(preferences.Configure(b) == b, "Reject invalid model and effort");

var disabled=Options.Disabled();
var updated=disabled.WithTheme(2);
updated.Choices["GPT"]=new(true);
Check(!Options.Parse(JsonSerializer.Serialize(updated)).Get("Gemini").Enabled && !disabled.Get("GPT").Enabled,"Preserve disabled provider across rediscovery");
var longChat=new Chat{Turns=[new("previous",new string('x',28000)+"tail-marker","GPT")]};
Check(longChat.Prompt("next","").Contains("tail-marker"),"Long turn retains bounded context");
