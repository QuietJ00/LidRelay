using System.Text.Json;
using System.Text.RegularExpressions;
namespace Relay;

public record Choice(bool Enabled = true, string Model = "", string Effort = "");
public class Options
{
    public int Theme { get; set; }
    public Dictionary<string, Choice> Choices { get; set; } = new();
    public Choice Get(string name) => Choices?.GetValueOrDefault(name) ?? new();
    public Options WithTheme(int theme) => new(){Theme=theme,Choices=new(Choices)};
    public static Options Disabled() => new(){Choices=new(){{"GPT",new(false)},{"Claude",new(false)},{"Gemini",new(false)}}};
    public static Options Parse(string json){
        var options=JsonSerializer.Deserialize<Options>(json);
        if(options?.Choices==null || options.Choices.Values.Any(c=>c==null) || options.Theme is <0 or >2)
            throw new JsonException("Invalid preferences");
        return options;
    }
    public static string[] Models(string name)
    {
        var result = new List<string> { "" };
        if (name == "Claude") result.AddRange(["haiku", "sonnet", "opus"]);
        if (name == "GPT")
        {
            string path = Path.Combine(Environment.GetEnvironmentVariable("CODEX_HOME") ?? Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.UserProfile), ".codex"), "models_cache.json");
            try
            {
                if (new FileInfo(path).Length < 4000000)
                {
                    using var doc = JsonDocument.Parse(File.ReadAllText(path));
                    foreach (var item in doc.RootElement.GetProperty("models").EnumerateArray())
                        if (item.TryGetProperty("slug", out var slug) && slug.GetString() is string id && Regex.IsMatch(id, @"^[A-Za-z0-9][A-Za-z0-9._-]{0,90}$")) result.Add(id);
                }
            }
            catch (Exception ex) when (ex is IOException or UnauthorizedAccessException or JsonException or InvalidOperationException or KeyNotFoundException) { }
        }
        return result.Distinct().ToArray();
    }
    public Provider Configure(Provider p)
    {
        var c = Get(p.Name);
        return p with { Model = Models(p.Name).Contains(c.Model) ? c.Model : "", Effort = c.Effort is "low" or "medium" or "high" && p.Name != "Gemini" ? c.Effort : "" };
    }
}
