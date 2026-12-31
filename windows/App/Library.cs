using Relay;
using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using Microsoft.VisualBasic;
namespace Desktop;

public partial class Main
{
    readonly HashSet<Guid> unsaved=[];
    readonly List<Chat> records = [];
    readonly Dictionary<Guid, (string Text, string[] Files)> drafts = [];
    readonly List<string> files = [];
    bool filtering;
    string? ProjectFilter => Projects.SelectedIndex > 0 ? Projects.SelectedItem as string : null;
    void Filter(object? sender = null, RoutedEventArgs? args = null)
    {
        if (filtering || History == null) return;
        filtering = true;
        try
        {
            var selected = ProjectFilter;
            Projects.ItemsSource = new[] { "모든 프로젝트" }.Concat(records.Select(c => c.Project).Where(p => p != "").Distinct().Order()).ToList();
            Projects.SelectedItem = selected;
            if (Projects.SelectedIndex < 0) Projects.SelectedIndex = 0;
            History.ItemsSource = records.Where(c => c.Matches(Search.Text.Trim(), Folder.SelectedIndex, ProjectFilter)).OrderByDescending(c => c.Pinned).ToArray();
            History.SelectedItem = History.Items.Contains(current) ? current : null;
            var deletion = current.Trashed ? "영구 삭제" : "휴지통으로";
            Delete.ToolTip = deletion;
            System.Windows.Automation.AutomationProperties.SetName(Delete, deletion);
            TaskTitle.Text = current.Turns.Count > 0 ? current.ToString() : "";
            Actions.IsEnabled = current.Turns.Count > 0;
        }
        finally { filtering = false; }
    }
    void Switch(Chat chat)
    {
        if (current == chat) return;
        if (current.Turns.Count == 0 && (Input.Text.Length > 0 || files.Count > 0)
           && MessageBox.Show(this, "작성 중인 메시지와 첨부를 버릴까요?", "LidRelay", MessageBoxButton.YesNo, MessageBoxImage.Question, MessageBoxResult.No) != MessageBoxResult.Yes)
        {
            Filter(); return;
        }
        if (!current.Trashed && current.Turns.Count > 0) drafts[current.Id] = (Input.Text, files.ToArray());
        current = chat;
        Input.Clear(); files.Clear();
        if (drafts.Remove(current.Id, out var saved)) { Input.Text = saved.Text; files.AddRange(saved.Files); }
        UpdateFiles(); Render(); Filter(); Input.Focus();
    }
    void Persist(Chat chat)
    {
        try{chat.Save(root);unsaved.Remove(chat.Id);}
        catch{
            unsaved.Add(chat.Id);
            if(!records.Contains(chat))records.Insert(0,chat);
            Filter();throw;
        }
        records.Remove(chat); records.Insert(0, chat);
        Filter();
    }
    void Fork(int count)
    {
        if (running != null) return;
        try
        {
            var c = current.Fork(count); Persist(c); Folder.SelectedIndex = 0; Search.Clear(); Switch(c);
        }
        catch (Exception ex) { Warn(ex.Message); }
    }
    void Menu(object sender, RoutedEventArgs args)
    {
        var menu = new ContextMenu { PlacementTarget = Actions, Placement = System.Windows.Controls.Primitives.PlacementMode.Bottom };
        void Item(string title, Action doIt)
        {
            var i = new MenuItem { Header = title };
            i.Click += (_, _) => { try { doIt(); } catch (Exception ex) { Warn(ex.Message); } }; menu.Items.Add(i);
        }
        if(unsaved.Contains(current.Id))Item("저장 다시 시도",()=>Persist(current));
        if (current.Trashed) Item("복원", () => { current.Trashed = false; Persist(current); Folder.SelectedIndex = current.Archived ? 1 : 0; Render(); });
        else
        {
            Item("이름 변경", () => { var v = Interaction.InputBox("대화 이름", "LidRelay", current.ToString()).Trim(); if (v != "") { current.Title = v; Persist(current); } });
            Item("프로젝트로 이동", () => { var v = Interaction.InputBox("프로젝트 이름", "LidRelay", current.Project).Trim(); if (v != "" && v != "모든 프로젝트") { current.Project = v; Persist(current); Projects.SelectedItem = v; } });
            if (current.Project != "") Item("프로젝트에서 제외", () => { current.Project = ""; Persist(current); Projects.SelectedIndex = 0; });
            Item(current.Pinned ? "고정 해제" : "고정", () => { current.Pinned = !current.Pinned; Persist(current); });
            Item("복제", () => Fork(current.Turns.Count));
            Item(current.Archived ? "보관 해제" : "보관", () => { current.Archived = !current.Archived; Persist(current); New(this, new()); });
        }
        menu.IsOpen = true;
    }
    void UpdateFiles()
    {
        FileLabel.Text = files.Count == 0 ? "Ctrl + Enter로 전송" : $"{files.Count}개 · " + string.Join(", ", files.Select(Path.GetFileName));
        Attachments.Visibility = files.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
        FileLabel.ToolTip = files.Count == 0 ? null : string.Join("\n", files.Select(Path.GetFileName));
        ClearFiles.Visibility = files.Count > 0 ? Visibility.Visible : Visibility.Collapsed;
    }
    void AddFiles(string[] paths)
    {
        if (running != null || current.Trashed) return;
        var items = files.Concat(paths).Distinct(StringComparer.OrdinalIgnoreCase).ToList();
        if (items.Count > 32 || items.Any(x => !File.Exists(x))) { Warn("파일만 최대 32개까지 첨부할 수 있습니다."); return; }
        files.Clear(); files.AddRange(items); UpdateFiles();
    }
    void Clear(object s, RoutedEventArgs e) { files.Clear(); UpdateFiles(); }
    void DropFiles(object sender, DragEventArgs e)
    {
        if (Composer.Visibility != Visibility.Visible) { e.Handled = true; return; }
        if (e.Data.GetData(DataFormats.FileDrop) is string[] paths) { AddFiles(paths); e.Handled = true; }
    }
    void Keys(object sender, KeyEventArgs e)
    {
        if (Keyboard.Modifiers != ModifierKeys.Control || running != null) return;
        if (e.Key == Key.F) { Search.Focus(); Search.SelectAll(); e.Handled = true; }
        if (e.Key == Key.N) { New(this, new()); e.Handled = true; }
        if (e.Key == Key.V && Composer.Visibility == Visibility.Visible && Clipboard.ContainsFileDropList()) { AddFiles(Clipboard.GetFileDropList().Cast<string>().ToArray()); e.Handled = true; }
    }
}
