using System.Text;
namespace Relay;

public sealed class Change
{
    public string PathName { get; }
    public string Before { get; }
    public string After { get; }
    readonly byte[] original;
    public Change(string path, string answer)
    {
        PathName = Path.GetFullPath(path);
        if ((File.GetAttributes(PathName) & FileAttributes.ReparsePoint) != 0 || new FileInfo(PathName).Length > 800000) throw new IOException("일반 텍스트 파일만 지원합니다.");
        original = File.ReadAllBytes(PathName);
        Before = new UTF8Encoding(false, true).GetString(original).TrimStart('\uFEFF');
        if (Before.Contains('\0')) throw new IOException("UTF-8 텍스트 파일만 지원합니다.");
        var blocks = answer.Replace("\r\n", "\n").Split("```", StringSplitOptions.None);
        if (blocks.Length != 3 || !blocks[1].Contains('\n')) throw new IOException("전체 파일을 코드 블록 하나로 요청하세요.");
        After = blocks[1][(blocks[1].IndexOf('\n') + 1)..];
        if (Before.Contains("\r\n")) After = After.Replace("\n", "\r\n");
        if (string.IsNullOrWhiteSpace(After) || After == Before) throw new IOException("적용할 변경 내용이 없습니다.");
    }
    public string Apply()
    {
        var backup = PathName + "." + Guid.NewGuid() + ".bak";
        var tmp = backup + ".tmp";
        try
        {
            using (var stream = new FileStream(tmp, FileMode.CreateNew, FileAccess.Write, FileShare.None))
            using (var writer = new StreamWriter(stream, new UTF8Encoding(original.AsSpan().StartsWith(Encoding.UTF8.Preamble)))) writer.Write(After);
            if (!File.ReadAllBytes(PathName).SequenceEqual(original)) throw new IOException("원본이 변경되었습니다. 다시 비교하세요.");
            File.Replace(tmp, PathName, backup);
            return backup;
        }
        finally { File.Delete(tmp); }
    }
}
