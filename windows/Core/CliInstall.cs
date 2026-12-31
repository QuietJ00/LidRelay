using System.Diagnostics;

namespace Relay;

// External data may select an existing provider, never an installer URL or command.
public sealed class CliInstall
{
    public string Name { get; }
    public string Tool { get; }
    public string Command { get; }
    public Uri Source { get; }
    public string Digest { get; }
    private CliInstall(string name, string tool, string command, string url, string digest)
        => (Name, Tool, Command, Source, Digest) = (name, tool, command, new Uri(url), digest);

    public static IReadOnlyList<CliInstall> Catalog { get; } = Array.AsReadOnly<CliInstall>([
        new("GPT", "Codex CLI", "codex", "https://releases.openai.com/codex/install.ps1",
            "1a0fedbf69ff4dc63d8e34d688afc8b7de67c3003ed9ea9783495fc8c08835bd"),
        new("Claude", "Claude Code", "claude", "https://downloads.claude.ai/claude-code-releases/bootstrap.ps1",
            "cd17c6b555f761d60373659824bf805e1510538226e4c7028e19d7494937a333"),
        new("Gemini", "Antigravity CLI", "agy", "https://antigravity.google/cli/install.ps1",
            "51c2cb4fada22ce0228da71b9506370383d6544bfebcec85fe7616a52b805344")
    ]);

    public string PowerShell => $$"""
        $ErrorActionPreference = 'Stop'
        $ProgressPreference = 'SilentlyContinue'
        try {
            Write-Host 'LidRelay | {{Tool}} | {{Source.Host}}'
            [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
            $response = Invoke-WebRequest -UseBasicParsing -MaximumRedirection 0 -TimeoutSec 90 -Uri '{{Source.AbsoluteUri}}'
            $bytes = $response.RawContentStream.ToArray()
            $digest = [BitConverter]::ToString([Security.Cryptography.SHA256]::Create().ComputeHash($bytes)).Replace('-','')
            if ($digest -ne '{{Digest}}') { throw 'Installer changed. Update LidRelay before retrying.' }
            $installer = [ScriptBlock]::Create([Text.Encoding]::UTF8.GetString($bytes))
            & $installer
            if (-not $?) { throw 'Installer failed.' }
            Write-Host 'Setup finished. Start {{Command}} in a new terminal to sign in.'
            exit 0
        } catch {
            Write-Host $_.Exception.Message -ForegroundColor Red
            Read-Host 'Press Enter to close'
            exit 1
        }
        """;

    public ProcessStartInfo StartInfo()
    {
        var system = Environment.GetFolderPath(Environment.SpecialFolder.System);
        if (!OperatingSystem.IsWindows() || !Path.IsPathFullyQualified(system)) throw new PlatformNotSupportedException();
        var start = new ProcessStartInfo(Path.Combine(system,"WindowsPowerShell","v1.0","powershell.exe")) {
            UseShellExecute = true, WorkingDirectory = Environment.GetFolderPath(Environment.SpecialFolder.UserProfile)
        };
        foreach (var arg in new[] { "-NoLogo", "-NoProfile", "-Command", PowerShell }) start.ArgumentList.Add(arg);
        return start;
    }
}
