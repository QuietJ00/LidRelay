using System.IO;
using System.Windows;
namespace Desktop;
public partial class App : Application
{
    FileStream? owner;
    protected override void OnStartup(StartupEventArgs e){
        try{
            var root=Directory.CreateDirectory(Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData),"LidRelay"));
            owner=new FileStream(Path.Combine(root.FullName,"desktop.lock"),FileMode.OpenOrCreate,FileAccess.ReadWrite,FileShare.None);
        }catch(Exception ex) when(ex is IOException or UnauthorizedAccessException){
            MessageBox.Show("LidRelay가 이미 실행 중이거나 대화 폴더를 열 수 없습니다.","LidRelay");
            Shutdown(1);return;
        }
        base.OnStartup(e);
    }
    protected override void OnExit(ExitEventArgs e){owner?.Dispose();base.OnExit(e);}
}
