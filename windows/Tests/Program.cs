using Relay;
using System.Text.Json;
using System.Text;

if (args.Length > 0 && (args[0] == "fixture" || Path.GetFileNameWithoutExtension(Environment.ProcessPath) is "codex" or "claude"))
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
        void Add(string path,string xml)
        {
            using var w=new StreamWriter(zip.CreateEntry("ppt/"+path).Open());
            w.Write(xml);
        }
        Add("presentation.xml","<root xmlns:r='urn:test'><sldIdLst><sldId id='3' r:id='s2'/><sldId id='4' r:id='s1'/></sldIdLst></root>");
        Add("_rels/presentation.xml.rels","<root><rel Id='s1' Type='urn:test/slide' Target='slides/slide1.xml'/><rel Id='s2' Type='urn:test/slide' Target='/ppt/slides/slide2.xml'/></root>");
        Add("slides/_rels/slide2.xml.rels","<root><rel Type='urn:test/notesSlide' Target='../notesSlides/notesSlide7.xml'/></root>");
        foreach (var part in new[] { "slides/slide1", "slides/slide2", "notesSlides/notesSlide7", "notesSlides/notesSlide1" })
            Add(part+".xml","<root><p><t>" + part + "</t></p></root>");
    }
    var data = Inputs.Bundle([file]);
    Check(data.IndexOf("slides/slide2")>=0 && data.IndexOf("notesSlides/notesSlide7")>data.IndexOf("slides/slide2")
        && data.IndexOf("slides/slide1")>data.IndexOf("notesSlides/notesSlide7") && !data.Contains("notesSlides/notesSlide1"),"Presentation order, speaker notes and orphan exclusion");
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

var bench = Directory.CreateTempSubdirectory();
try
{
    var history = new Chat { Turns = Enumerable.Range(0,500).Select(i=>new Turn($"질문 {i}",new string('답',1000),"GPT")).ToList() };
    void Measure(string label, Action action)
    {
        action();
        var samples = new List<double>();
        long start = GC.GetAllocatedBytesForCurrentThread();
        for(int i=0;i<9;i++) {
            var timer = System.Diagnostics.Stopwatch.StartNew();
            action();
            samples.Add(timer.Elapsed.TotalMilliseconds);
        }
        Console.WriteLine($"BENCH {label} median_ms={samples.Order().ElementAt(4):F2} bytes={(GC.GetAllocatedBytesForCurrentThread()-start)/9}");
    }
    Measure("save500",()=>history.Save(bench.FullName));
    Measure("prompt500",()=>history.Prompt("요청",""));
    var chats = Enumerable.Range(0,5000).Select(i=>new Chat {Turns=[new($"질문 {i}\n내용","답변","GPT")]}).ToList();
    Measure("search5000",()=>chats.Count(c=>c.Matches("없는 문장",0,null)));
    var excel = Path.Combine(bench.FullName,"report.xlsx");
    Export.Write(excel,"|a|b|\n|---|---|\n|1|2|");
    var sheet = Inputs.Read(excel);
    Check(!sheet.Contains("---") && sheet.Contains("1") && sheet.Contains("2"),"Excel table has no separator row");
    var saved = JsonSerializer.Deserialize<Chat>(File.ReadAllBytes(bench.GetFiles("*.json").Single().FullName))!;
    Check(saved.Turns.SequenceEqual(history.Turns), "All 500 turns reopened");
    Check(new Chat{Turns=[new("one\r\ntwo","text","GPT")]}.ToString()=="one","Windows first line title");
    var blank = Path.Combine(bench.FullName,"empty.docx");
    using(var zip=System.IO.Compression.ZipFile.Open(blank,System.IO.Compression.ZipArchiveMode.Create))
    using(var w=new StreamWriter(zip.CreateEntry("word/document.xml").Open())) w.Write("<root><p/></root>");
    try { Inputs.Read(blank); throw new Exception("Empty slide accepted"); } catch(IOException){ Check(true,"Office filenames alone do not count as content"); }
    var phases = new List<string>();
    var solo = await Pipeline.Run(chat,"한글","",[a],phases.Add,default);
    Check(solo.Answer=="초안" && phases.Count==1,"Single enabled provider uses a single call");
    var recovered = await Pipeline.Run(chat,"한글","",[b with {Exe=Path.Combine(bench.FullName,"missing")},a],phases.Add,default);
    Check(recovered.Answer=="초안" && phases.Count==3,"Planner startup failure recovered without another planning loop");
    try { a.Decode("{\"type\":\"item.completed\",\"item\":{\"type\":\"agent_message\",\"text\":\"partial\"}}\n{\"type\":\"turn.failed\"}"); throw new Exception("Failed GPT accepted"); }
    catch(IOException){Check(true,"Failure overrides earlier partial output");}
    var broken = Path.Combine(bench.FullName,"broken.xlsx");
    using(var zip=System.IO.Compression.ZipFile.Open(broken,System.IO.Compression.ZipArchiveMode.Create))
    using(var w=new StreamWriter(zip.CreateEntry("xl/worksheets/sheet1.xml").Open())) w.Write("<root><c t='s'><v>45</v></c></root>");
    try { Inputs.Read(broken); throw new Exception("Invalid cell accepted"); } catch(IOException){ Check(true,"Invalid shared cell blocked"); }
}
finally {bench.Delete(true);}

var library = Directory.CreateTempSubdirectory();
try
{
    var request = new Turn("요청",string.Concat(Enumerable.Repeat("답 ",2000)),"GPT");
    for(int i=0;i<1000;i++)
        new Chat { Title=$"t{i}", Turns=Enumerable.Repeat(request,i==0 ? 1001 : 1).ToList() }.Save(library.FullName);
    File.WriteAllText(Path.Combine(library.FullName,Guid.NewGuid()+".json"),"{");
    var watch = System.Diagnostics.Stopwatch.StartNew();
    var rows = Chat.Load(library.FullName).ToList();
    var load = watch.Elapsed.TotalMilliseconds;
    watch.Restart();
    var hits = rows.Count(row=>row.Matches("요청",0,null));
    Console.WriteLine($"BENCH library2000 load_ms={load:F2} search_ms={watch.Elapsed.TotalMilliseconds:F2}");
    Check(rows.Count==1000 && rows.Sum(c=>c.Turns.Count)==2000 && hits==1000,"One damaged record does not hide healthy chats");
}
finally {library.Delete(true);}
