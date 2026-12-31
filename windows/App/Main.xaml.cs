using Relay;
using Microsoft.Win32;
using System.IO;
using System.Text;
using System.Text.Json;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;

namespace Desktop;

public partial class Main : Window
{
    readonly string root = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "LidRelay", "Chats");
    Chat current = new();
    CancellationTokenSource? running;
    string? attachment;
    public Main()
    {
        InitializeComponent();
        try
        {
            Directory.CreateDirectory(root);
            foreach (var f in new DirectoryInfo(root).GetFiles("*.json").OrderByDescending(x => x.LastWriteTimeUtc))
            {
                try
                {
                    var c = JsonSerializer.Deserialize<Chat>(File.ReadAllText(f.FullName));
                    if (c?.Turns is { Count: > 0 } && c.Id + ".json" == f.Name && c.Turns.All(t => t?.Question != null && t.Answer != null)) History.Items.Add(c);
                }
                catch (JsonException) { }
            }
        }
        catch (Exception e) { Warn(e.Message); }
        Closing += (_, _) => running?.Cancel();
        Scan(this, new()); Render();
    }
    void Warn(string text) => MessageBox.Show(this, text, "LidRelay Local", MessageBoxButton.OK, MessageBoxImage.Information);
    void ModeChanged(object sender, SelectionChangedEventArgs e)
    {
        if (Editor == null) return;
        Editor.Visibility = Arrow.Visibility = Mode.SelectedIndex == 1 ? Visibility.Visible : Visibility.Collapsed;
        if (Editor.IsVisible && Editor.SelectedIndex == Author.SelectedIndex) Editor.SelectedIndex = Author.SelectedIndex == 0 ? 1 : 0;
    }
    void Scan(object sender, RoutedEventArgs e)
    {
        var available = Provider.Find();
        Author.ItemsSource = available; Editor.ItemsSource = available.ToList();
        Author.SelectedIndex = 0; Editor.SelectedIndex = 1; Mode.SelectedIndex = 0; Mode.IsEnabled = available.Count > 1;
        Info.Text = available.Count == 0 ? "Windows에 Codex, Claude Code 또는 agy CLI를 설치하고 로그인한 뒤 앱을 다시 실행하세요." : "이 PC에서 실행 · 선택한 AI에 메시지와 최근 대화, 첨부 내용이 전달됩니다.";
        Send.IsEnabled = available.Count > 0;
    }
    void ClearAttachment() { attachment = null; Attach.Content = "텍스트 첨부"; FileLabel.Text = "Ctrl + Enter로 전송"; }
    void Pick(object sender, RoutedEventArgs e)
    {
        if (attachment != null) { ClearAttachment(); return; }
        var d = new OpenFileDialog { Filter = "UTF-8 문서 및 코드|*.txt;*.md;*.csv;*.json;*.py;*.cs;*.kt;*.rs;*.js;*.ts;*.swift;*.html;*.css;*.xml;*.java;*.go;*.cpp;*.sql" };
        if (d.ShowDialog(this) == true) { attachment = d.FileName; Attach.Content = "첨부 해제"; FileLabel.Text = d.SafeFileName; }
    }
    void New(object sender, RoutedEventArgs e) { History.SelectedItem = null; current = new(); ClearAttachment(); Input.Clear(); Render(); Input.Focus(); }
    void SelectChat(object sender, SelectionChangedEventArgs e)
    {
        if (History.SelectedItem is Chat c) { current = c; ClearAttachment(); Input.Clear(); Render(); }
    }
    void Remove(object sender, RoutedEventArgs e)
    {
        if (MessageBox.Show(this, "이 PC에서 대화를 영구 삭제할까요?", "LidRelay", MessageBoxButton.YesNo, MessageBoxImage.Warning, MessageBoxResult.No) != MessageBoxResult.Yes) return;
        try { File.Delete(Path.Combine(root, current.Id + ".json")); History.Items.Remove(current); New(this, new()); } catch (Exception ex) { Warn(ex.Message); }
    }
    void Render()
    {
        Messages.Children.Clear(); Delete.IsEnabled = current.Turns.Count > 0;
        if (current.Turns.Count == 0) Messages.Children.Add(new TextBlock { Text = "무엇을 도와드릴까요?", FontSize = 26, FontWeight = FontWeights.SemiBold, HorizontalAlignment = HorizontalAlignment.Center, Margin = new(0, 96, 0, 0) });
        foreach (var t in current.Turns)
        {
            Messages.Children.Add(new TextBlock { Text = t.Question, TextWrapping = TextWrapping.Wrap, FontSize = 16, FontWeight = FontWeights.SemiBold, Margin = new(4, 12, 4, 16) });
            Messages.Children.Add(new TextBlock { Text = t.Source, Opacity = .72, Margin = new(4, 0, 0, 6) });
            Messages.Children.Add(new TextBox { Text = t.Answer, TextWrapping = TextWrapping.Wrap, IsReadOnly = true, Background = System.Windows.Media.Brushes.Transparent, BorderThickness = new(0), Padding = new(4), FontSize = 15 });
            var row = new StackPanel { Orientation = Orientation.Horizontal, Margin = new(0, 10, 0, 26) };
            var copy = new Button { Content = "답변 복사" }; copy.Click += (_, _) => { try { Clipboard.SetText(t.Answer); copy.Content = "복사됨"; } catch (Exception ex) { Warn(ex.Message); } };
            var save = new Button { Content = "저장", Margin = new(8, 0, 0, 0) }; save.Click += (_, _) =>
            {
                var d = new SaveFileDialog { Filter = "Markdown|*.md|텍스트|*.txt", FileName = "LidRelay" };
                if (d.ShowDialog(this) == true) try { File.WriteAllText(d.FileName, t.Answer); } catch (Exception ex) { Warn(ex.Message); }
            };
            row.Children.Add(copy); row.Children.Add(save); Messages.Children.Add(row);
        }
        Scroll.ScrollToEnd();
    }
    void KeyPressed(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter && Keyboard.Modifiers == ModifierKeys.Control) { e.Handled = true; if (running == null && Send.IsEnabled) Submit(this, new()); }
    }
    async void Submit(object sender, RoutedEventArgs e)
    {
        if (running != null) { running.Cancel(); return; }
        var q = Input.Text.Trim();
        if (q.Length == 0 || Author.SelectedItem is not Provider a) return;
        var b = Mode.SelectedIndex == 1 ? Editor.SelectedItem as Provider : null;
        if (Mode.SelectedIndex == 1 && (b == null || a == b)) { Warn("검토할 AI를 다르게 선택하세요."); return; }
        if (q.Length > 32000) { Warn("메시지는 32,000자까지 가능합니다."); return; }
        using var cancel = new CancellationTokenSource(); running = cancel;
        var controls = new Control[] { History, Input, NewChat, Refresh, Author, Mode, Editor, Delete, Attach };
        var enabled = controls.Select(c => c.IsEnabled).ToArray();
        foreach (var c in controls) c.IsEnabled = false;
        Send.Content = "중지"; Busy.IsIndeterminate = true; Busy.Visibility = Visibility.Visible;
        var info = Info.Text;
        try
        {
            string data = "";
            if (attachment != null)
            {
                using var f = File.OpenRead(attachment);
                if (f.Length > 65536) throw new IOException("첨부는 64 KiB 이하 UTF-8 텍스트만 가능합니다.");
                byte[] bytes = new byte[f.Length]; f.ReadExactly(bytes);
                data = new UTF8Encoding(false, true).GetString(bytes);
                if (data.Contains('\0')) throw new IOException("텍스트 파일을 선택하세요.");
            }
            var t = await Session.Run(current, q, data, a, b, x => Info.Text = x, cancel.Token);
            cancel.Token.ThrowIfCancellationRequested();
            if (attachment != null) t = t with { Question = q + "\n📎 " + Path.GetFileName(attachment) };
            current.Turns.Add(t); Input.Clear(); ClearAttachment();
            History.Items.Remove(current); History.Items.Insert(0, current); History.SelectedIndex = 0;
            Render();
            try { current.Save(root); } catch (Exception ex) { Warn("대화 저장 실패 · " + ex.Message); }
        }
        catch (OperationCanceledException) { info = cancel.IsCancellationRequested ? "중지했습니다." : "응답 시간이 초과됐습니다."; }
        catch (Exception ex) { info = cancel.IsCancellationRequested ? "중지했습니다." : ex.Message; }
        finally
        {
            running = null; Info.Text = info; Send.Content = "보내기"; Busy.Visibility = Visibility.Hidden; Busy.IsIndeterminate = false;
            for (int i = 0; i < controls.Length; i++) controls[i].IsEnabled = enabled[i];
            Delete.IsEnabled = current.Turns.Count > 0; Input.Focus();
        }
    }
}
