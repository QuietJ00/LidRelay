using Relay;
using Microsoft.Win32;
using System.IO;
using System.Text;
using System.Text.Json;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;

namespace Desktop;

public partial class Main : Window
{
    readonly string root = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), "LidRelay", "Chats");
    Chat current = new();
    CancellationTokenSource? running;

    public Main()
    {
        InitializeComponent();
        try
        {
            records.AddRange(Chat.Load(root));
        }
        catch (Exception e) { Warn(e.Message); }
        Closing += (_,e)=>{
            if(unsaved.Count>0||running!=null||Input.Text.Length>0||files.Count>0||drafts.Any(d=>d.Key!=current.Id&&(d.Value.Text.Length>0||d.Value.Files.Length>0))){
                if(MessageBox.Show(this,"종료하면 저장되지 않은 답변, 실행 중인 작업과 미전송 메시지가 사라집니다. 종료할까요?","LidRelay",MessageBoxButton.YesNo,MessageBoxImage.Question,MessageBoxResult.No)!=MessageBoxResult.Yes){
                    e.Cancel=true;return;
                }
                running?.Cancel();
            }
        };
        LoadOptions(); Scan(this, new()); ModeChanged(this, null!); Filter(); Render();
    }
    void Warn(string text) => MessageBox.Show(this, text, "LidRelay Local", MessageBoxButton.OK, MessageBoxImage.Information);
    void ModeChanged(object sender, SelectionChangedEventArgs e)
    {
        if (Editor == null || Author == null || Info == null || Arrow == null) return;
        if (Author.Items.Count == 0) Info.Text = "";
        else if (Mode.SelectedIndex == 2) Info.Text = "작업에 따라 감지된 모든 AI에 대화와 첨부 내용이 전달될 수 있습니다.";
        else if (Author.Items.Count > 0) Info.Text = "선택한 AI에 메시지와 최근 대화, 첨부 내용이 전달됩니다.";
        Editor.Visibility = Arrow.Visibility = Mode.SelectedIndex == 1 ? Visibility.Visible : Visibility.Collapsed;
        if (Mode.SelectedIndex == 1 && Editor.SelectedIndex == Author.SelectedIndex) Editor.SelectedIndex = Author.SelectedIndex == 0 ? 1 : 0;
    }
    void Pick(object sender, RoutedEventArgs e)
    {
        var d = new OpenFileDialog { Multiselect = true, Filter = "문서 및 코드|*.pdf;*.docx;*.xlsx;*.pptx;*.txt;*.md;*.csv;*.json;*.py;*.cs;*.kt;*.rs;*.js;*.ts;*.swift;*.html;*.css;*.xml;*.java;*.go;*.cpp;*.sql|모든 파일|*.*" };
        if (d.ShowDialog(this) == true) AddFiles(d.FileNames);
    }
    void New(object sender, RoutedEventArgs e)
    {
        var project = ProjectFilter ?? "";
        Folder.SelectedIndex = 0; Search.Clear();
        Switch(new Chat { Project = project });
    }
    void SelectChat(object sender, SelectionChangedEventArgs e)
    {
        if (!filtering && History.SelectedItem is Chat c) Switch(c);
    }
    void Remove(object sender, RoutedEventArgs e)
    {
        try
        {
            if (!current.Trashed)
            {
                if ((Input.Text.Length>0||files.Count>0) && MessageBox.Show(this,"보내지 않은 메시지와 첨부를 버리고 휴지통으로 이동할까요?","LidRelay",MessageBoxButton.YesNo,MessageBoxImage.Question,MessageBoxResult.No)!=MessageBoxResult.Yes)return;
                current.Trashed = true;
                try{Persist(current);}catch{current.Trashed=false;Filter();throw;}
            }
            else
            {
                if (MessageBox.Show(this, "영구 삭제할까요?", "LidRelay", MessageBoxButton.YesNo, MessageBoxImage.Warning, MessageBoxResult.No) != MessageBoxResult.Yes) return;
                File.Delete(Path.Combine(root, current.Id + ".json")); records.Remove(current);unsaved.Remove(current.Id);
            }
            drafts.Remove(current.Id); New(this, new());
        }
        catch (Exception ex) { Warn(ex.Message); }
    }
    void Render(int visibleTurns = 24)
    {
        Input.IsEnabled = Attach.IsEnabled = !current.Trashed; Send.IsEnabled = !installing && !current.Trashed && Author.SelectedItem != null; Messages.Children.Clear(); Delete.IsEnabled = current.Turns.Count > 0;
        UpdateSurface();
        var first = Math.Max(0, current.Turns.Count-visibleTurns);
        if (first > 0)
        {
            var earlier = new Button { Content = $"이전 대화 더 보기 · {first}", Style=(Style)FindResource("Plain") };
            earlier.Click += (_,_) => {
                var offset = Scroll.VerticalOffset; var height = Scroll.ExtentHeight;
                Render(visibleTurns+24);
                Scroll.UpdateLayout();
                Scroll.ScrollToVerticalOffset(offset + Scroll.ExtentHeight-height);
            };
            Messages.Children.Add(earlier);
        }
        for (int index = first; index < current.Turns.Count; index++)
        {
            var t = current.Turns[index];
            Messages.Children.Add(new Border {
                Background = new SolidColorBrush(Color.FromArgb(30,128,128,128)),
                CornerRadius = new(14), Padding = new(16,11,16,11), Margin = new(52,8,0,20),
                HorizontalAlignment = HorizontalAlignment.Right,
                Child = new TextBlock { Text = t.Question, FontSize = 15, TextWrapping = TextWrapping.Wrap }
            });
            var heading = new DockPanel { Margin = new(4,0,0,8) };
            heading.Children.Add(new System.Windows.Shapes.Path { Style = (Style)FindResource("Mark") });
            heading.Children.Add(new TextBlock { Text = "LidRelay", FontWeight = FontWeights.SemiBold, Margin = new(8,0,0,0) });
            heading.Children.Add(new TextBlock { Text = t.Source, Opacity=.65, TextTrimming=TextTrimming.CharacterEllipsis, ToolTip=t.Source, Margin = new(9,0,0,0) });
            Messages.Children.Add(heading);
            Messages.Children.Add(Answer(t.Answer));
            var row = new WrapPanel { Orientation = Orientation.Horizontal, Margin = new(0, 10, 0, 26) };
            var copy = new Button { Content = "답변 복사" }; copy.Click += (_, _) => { try { Clipboard.SetText(t.Answer); copy.Content = "복사됨"; } catch (Exception ex) { Warn(ex.Message); } };
            var save = new Button { Content = "저장", Margin = new(8, 0, 0, 0) }; save.Click += (_, _) =>
            {
                var d = new SaveFileDialog { Filter = "Markdown|*.md|텍스트|*.txt|Word|*.docx|Excel|*.xlsx|PowerPoint|*.pptx", FileName = "LidRelay" };
                if (d.ShowDialog(this) == true) try { Export.Write(d.FileName, t.Answer); } catch (Exception ex) { Warn(ex.Message); }
            };
            row.Children.Add(copy); row.Children.Add(save);
            var print = new Button { Content = "인쇄 / PDF", Margin = new(8, 0, 0, 0) };
            print.Click += (_, _) =>
            {
                try
                {
                    var d = new PrintDialog();
                    if (d.ShowDialog() != true) return;
                    var doc = new System.Windows.Documents.FlowDocument(new System.Windows.Documents.Paragraph(new System.Windows.Documents.Run(t.Answer)))
                    {
                        PageWidth = d.PrintableAreaWidth,
                        PageHeight = d.PrintableAreaHeight,
                        PagePadding = new(50),
                        ColumnWidth = double.PositiveInfinity,
                        FontSize = 14
                    };
                    d.PrintDocument(((System.Windows.Documents.IDocumentPaginatorSource)doc).DocumentPaginator, "LidRelay");
                }
                catch (Exception ex) { Warn(ex.Message); }
            };
            row.Children.Add(print);
            if (t.Answer.Split("```").Length == 3 && !current.Trashed)
            {
                var compare = new Button { Content = "코드 비교", Margin = new(8, 0, 0, 0) };
                compare.Click += (_, _) => Compare(t.Answer); row.Children.Add(compare);
            }
            int count = index + 1;
            if (count < current.Turns.Count && !current.Trashed)
            {
                var fork = new Button { Content = "여기서 분기", Margin = new(8, 0, 0, 0) };
                fork.Click += (_, _) => Fork(count); row.Children.Add(fork);
            }
            foreach (Button action in row.Children) action.Style = (Style)FindResource("Plain");
            Messages.Children.Add(row);
        }
        if (visibleTurns == 24) Scroll.ScrollToEnd();
    }
    void KeyPressed(object sender, KeyEventArgs e)
    {
        if (e.Key == Key.Enter && Keyboard.Modifiers == ModifierKeys.Control) { e.Handled = true; if (running == null && Send.IsEnabled) Submit(this, new()); }
    }
    async void Submit(object sender, RoutedEventArgs e)
    {
        if (installing) return;
        if (running != null) { running.Cancel(); return; }
        var q = Input.Text.Trim();
        if (q.Length == 0 || Author.SelectedItem is not Provider a) return;
        var b = Mode.SelectedIndex == 1 ? Editor.SelectedItem as Provider : null;
        if (Mode.SelectedIndex == 1 && (b == null || a == b)) { Warn("검토할 AI를 다르게 선택하세요."); return; }
        if (q.Length > 32000) { Warn("메시지는 32,000자까지 가능합니다."); return; }
        using var cancel = new CancellationTokenSource(); running = cancel;
        var controls = new Control[] { Prefs, Search, Projects, Folder, Actions, ClearFiles, History, Input, NewChat, Refresh, Author, Mode, Editor, Delete, Attach };
        var enabled = controls.Select(c => c.IsEnabled).ToArray();
        foreach (var c in controls) c.IsEnabled = false;
        UpdateSurface(); Send.Content = "중지"; Send.ToolTip = "작업 중지"; TaskbarItemInfo = new() { ProgressState = System.Windows.Shell.TaskbarItemProgressState.Indeterminate }; Busy.IsIndeterminate = true; Busy.Visibility = Visibility.Visible;
        var info = Info.Text;
        try
        {
            var paths = files.ToArray();
            var data = await Task.Run(() => Inputs.Bundle(paths), cancel.Token);
            Action<string> progress = x => Info.Text = x;
            var t = Mode.SelectedIndex == 2 ? await Pipeline.Run(current, q, data, new[] { a }.Concat(Author.Items.Cast<Provider>().Where(x => x != a)).ToList(), progress, cancel.Token) :
                await Session.Run(current, q, data, a, b, progress, cancel.Token);
            cancel.Token.ThrowIfCancellationRequested();
            if (paths.Length > 0) t = t with { Question = q + "\n📎 " + string.Join(", ", paths.Select(Path.GetFileName)) };
            drafts.Remove(current.Id); current.Turns.Add(t); Input.Clear(); Clear(this, new());
            try { Persist(current); } catch (Exception ex) { Warn("대화 저장 실패 · " + ex.Message); }
            Render();
        }
        catch (OperationCanceledException) { info = cancel.IsCancellationRequested ? "중지했습니다." : "응답 시간이 초과됐습니다."; }
        catch (Exception ex) { info = cancel.IsCancellationRequested ? "중지했습니다." : ex.Message; }
        finally
        {
            TaskbarItemInfo = null; running = null; Info.Text = info; Send.Content = "보내기"; Send.ToolTip = "보내기 (Ctrl+Enter)"; Busy.Visibility = Visibility.Hidden; Busy.IsIndeterminate = false;
            for (int i = 0; i < controls.Length; i++) controls[i].IsEnabled = enabled[i];
            Delete.IsEnabled = Actions.IsEnabled = current.Turns.Count > 0; UpdateSurface(); Input.Focus();
        }
    }
}
