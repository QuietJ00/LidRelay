# Only the user's standalone Codex install is eligible. No package, path,
# version or command arguments come from a task or the dashboard.
require 'fileutils'
require 'timeout'
require 'tmpdir'

module CodexUpdate
  module_function
  def directory
    File.join(Dir.home,'.local','share','.lidrelay-updates')
  end

  def lock(name)
    FileUtils.mkdir_p(directory,mode:0700)
    File.open(File.join(directory,name),File::RDWR|File::CREAT|File::NOFOLLOW,0600)
  end

  def during_run
    guard=lock('active')
    guard.flock(File::LOCK_SH)
    yield
  ensure
    guard.close if guard
  end

  def executable
    File.join(Dir.home,'.local','bin','codex')
  end

  def standalone?
    path=executable
    root=File.join(Dir.home,'.codex','packages','standalone')
    File.executable?(path) && File.realpath(path).start_with?(File.join(root,'releases')+'/') &&
      File.identical?(path,File.join(root,'current','bin','codex'))
  rescue SystemCallError
    false
  end

  def invoke(argument,seconds)
    Dir.mktmpdir('codex-',directory) do |dir|
      output=File.join(dir,'result')
      pid=Process.spawn(executable,argument,chdir:dir,in:File::NULL,out:output,err:File::NULL,pgroup:true)
      begin
        status=Timeout.timeout(seconds){ Process.wait2(pid)[1] }
        return File.binread(output,512).to_s if status.success?
      rescue Timeout::Error
        Process.kill('KILL',-pid) rescue nil
        Process.wait(pid) rescue nil
      end
    end
    nil
  end

  def version
    invoke('--version',8).to_s[/\bcodex-cli (\d+\.\d+\.\d+)\b/,1]
  end

  def report(state)
    path=File.join(directory,'state')
    File.open(path+'.new',File::WRONLY|File::CREAT|File::TRUNC|File::NOFOLLOW,0600){|f| f.write(state)}
    File.rename(path+'.new',path)
  end

  def request
    raise '지원되는 Codex CLI 설치를 찾지 못했습니다.' unless standalone?
    job=lock('job')
    raise '이미 업데이트를 확인 중입니다.' unless job.flock(File::LOCK_EX|File::LOCK_NB)
    report('waiting')
    pid=Process.spawn('/usr/bin/ruby',File.realpath(__FILE__),3=>job,
                      in:File::NULL,out:File::NULL,err:File::NULL,pgroup:true,chdir:Dir.home)
    Process.detach(pid)
  ensure
    job.close if job && !job.closed?
  end

  def status
    job=lock('job')
    idle=job.flock(File::LOCK_SH|File::LOCK_NB)
    state=File.read(File.join(directory,'state'),32) rescue nil
    state='failed' if idle && %w[waiting updating].include?(state)
    state='waiting' unless idle || state=='updating'
    job.close
    {state:state,version:standalone? && state!='updating' ? version : nil}
  ensure
    job.close if job && !job.closed?
  end

  def legacy_locks
    names=['lidrelay','lidrelay-local',File.basename(__dir__)].uniq
    names.flat_map do |name|
      Dir.glob(File.join(File.dirname(directory),name,'runs','dev-*','run.lock'))
    end
  end

  def perform
    guard=lock('active')
    # New runners share the same lock across local and remote installations.
    # Also wait for runs that started before this update feature was installed.
    legacy_locks.each do |path|
      next unless File.file?(path) && !File.symlink?(path)
      File.open(path,File::RDONLY|File::NOFOLLOW){|f| f.flock(File::LOCK_SH)}
    end
    guard.flock(File::LOCK_EX)
    report('updating')
    raise unless standalone? && version && invoke('update',600) && standalone? && version
    report('complete')
  rescue StandardError
    report('failed')
  ensure
    guard.close if guard
  end
end

if __FILE__==$PROGRAM_NAME
  job=File.for_fd(3)
  abort unless File.identical?(job,File.join(CodexUpdate.directory,'job')) && job.flock(File::LOCK_EX|File::LOCK_NB)
  CodexUpdate.perform
end
