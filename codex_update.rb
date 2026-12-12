require 'json'
require 'open3'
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

  IDS=%w[claude codex agy].freeze

  def filename(id,kind)
    raise ArgumentError unless IDS.include?(id)
    id=='codex' ? kind : "#{id}-#{kind}"
  end

  def executable(id='codex')
    raise ArgumentError unless IDS.include?(id)
    File.join(Dir.home,'.local','bin',id)
  end

  def standalone?(id='codex')
    path=executable(id)
    stat=File.stat(path)
    return false unless stat.file? && stat.owned? && stat.executable? && (stat.mode & 0022)==0
    case id
    when 'claude'
      return File.realpath(path).start_with?(File.join(Dir.home,'.local/share/claude/versions')+'/')
    when 'agy'
      return !File.symlink?(path) && File.realpath(path)==path
    end
    root=File.join(Dir.home,'.codex','packages','standalone')
    File.executable?(path) && File.realpath(path).start_with?(File.join(root,'releases')+'/') &&
      File.identical?(path,File.join(root,'current','bin','codex'))
  rescue SystemCallError
    false
  end

  def invoke(id,argument,seconds)
    Dir.mktmpdir('codex-',directory) do |dir|
      output=File.join(dir,'result')
      pid=Process.spawn(executable(id),argument,chdir:dir,in:File::NULL,out:output,err:File::NULL,pgroup:true)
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

  NUMBER=/\A\d{1,9}\.\d{1,9}\.\d{1,9}\z/
  def newer?(candidate,current)
    return false unless NUMBER.match?(candidate) && NUMBER.match?(current)
    (candidate.split('.').map(&:to_i) <=> current.split('.').map(&:to_i))==1
  end

  def version(id='codex')
    raw=invoke(id,'--version',8).to_s.strip
    value=case id
          when 'codex' then raw.delete_prefix('codex-cli ')
          when 'claude' then raw.delete_suffix(' (Claude Code)')
          else raw
          end
    value if NUMBER.match?(value)
  end

  def channel
    config=JSON.parse(File.read(File.join(Dir.home,'.claude/settings.json'),1048576))
    config['autoUpdatesChannel']=='stable' ? 'stable' : 'latest'
  rescue Errno::ENOENT
    'latest'
  end

  def source(id)
    case id
    when 'claude' then "https://downloads.claude.ai/claude-code-releases/#{channel}"
    when 'codex' then 'https://releases.openai.com/codex/channels/latest'
    when 'agy'
      arch=RUBY_PLATFORM.include?('arm64') ? 'arm64' : 'amd64'
      "https://antigravity-cli-auto-updater-974169037036.us-central1.run.app/manifests/darwin_#{arch}.json"
    else raise ArgumentError
    end
  end

  def download(url)
    body,status=Open3.capture2('/usr/bin/curl','-q','-fsSL','--proto','=https','--max-time','6',
                               '--max-filesize','1048576',url,err:File::NULL)
    raise unless status.success?
    body
  end

  def latest(id,force)
    url=source(id)
    file=lock(filename(id,'release'))
    file.flock(File::LOCK_EX)
    prior=JSON.parse(file.read(2048).to_s) rescue {}
    age=Time.now.to_i-prior['time'].to_i
    if !force && prior['url']==url && age.between?(0,21599) && NUMBER.match?(prior['version'])
      return prior['version']
    end
    file.truncate(0)
    file.rewind
    raw=download(url)
    value=case id
          when 'codex' then JSON.parse(raw).fetch('tag_name').delete_prefix('rust-v')
          when 'claude' then raw.strip
          when 'agy' then JSON.parse(raw).fetch('version')
          end
    return unless NUMBER.match?(value)
    file.write(JSON.generate('time'=>Time.now.to_i,'url'=>url,'version'=>value))
    value
  rescue StandardError
    nil
  ensure
    file.close if file
  end

  def automatic(value=nil)
    file=lock('automatic')
    file.flock(File::LOCK_EX)
    if value.nil?
      file.read(1)=='1'
    else
      file.write(value ? '1' : '0')
      value
    end
  ensure
    file.close if file
  end

  def inspect_cli(id,mode,manual)
    row=status(id)
    return row if %w[waiting updating].include?(row[:state]) || !row[:version]
    target=latest(id,mode=='refresh')
    row[:latest]=target
    row[:available]=newer?(target,row[:version])
    auto=mode=='periodic' && row[:state]!='failed' && automatic
    if row[:available] && (manual || auto)
      request(id,target,auto && !manual)
      row[:state]='waiting'
    end
    row
  rescue StandardError
    raise if manual
    {id:id,state:'unknown'}
  end

  def report(id,state)
    path=File.join(directory,filename(id,'state'))
    File.open(path+'.new',File::WRONLY|File::CREAT|File::TRUNC|File::NOFOLLOW,0600){|f| f.write(state)}
    File.rename(path+'.new',path)
  end

  def request(id='codex',target=nil,auto=false)
    raise '지원되는 CLI 설치를 찾지 못했습니다.' unless standalone?(id)
    job=lock(filename(id,'job'))
    raise '이미 업데이트를 확인 중입니다.' unless job.flock(File::LOCK_EX|File::LOCK_NB)
    report(id,'waiting')
    pid=Process.spawn('/usr/bin/ruby',File.realpath(__FILE__),id,target.to_s,auto.to_s,3=>job,
                      in:File::NULL,out:File::NULL,err:File::NULL,pgroup:true,chdir:Dir.home)
    Process.detach(pid)
  ensure
    job.close if job && !job.closed?
  end

  def status(id='codex')
    job=lock(filename(id,'job'))
    idle=job.flock(File::LOCK_SH|File::LOCK_NB)
    state=File.read(File.join(directory,filename(id,'state')),32) rescue nil
    state='failed' if idle && %w[waiting updating].include?(state)
    state='waiting' unless idle || state=='updating'
    job.close
    {id:id,state:state,version:standalone?(id) && state!='updating' ? version(id) : nil}
  ensure
    job.close if job && !job.closed?
  end

  def legacy_locks
    names=['lidrelay','lidrelay-local',File.basename(__dir__)].uniq
    names.flat_map do |name|
      Dir.glob(File.join(File.dirname(directory),name,'runs','dev-*','run.lock'))
    end
  end

  def perform(id,target,auto)
    guard=lock('active')
    # New runners share the same lock across local and remote installations.
    # Also wait for runs that started before this update feature was installed.
    legacy_locks.each do |path|
      next unless File.file?(path) && !File.symlink?(path)
      File.open(path,File::RDONLY|File::NOFOLLOW){|f| f.flock(File::LOCK_SH)}
    end
    guard.flock(File::LOCK_EX)
    return report(id,'cancelled') if auto && !automatic
    report(id,'updating')
    raise unless standalone?(id) && (before=version(id))
    if target.empty? || newer?(target,before)
      raise unless invoke(id,'update',600) && standalone?(id) && (after=version(id))
      raise if newer?(target,after) || newer?(before,after)
    end
    report(id,'complete')
  rescue StandardError
    report(id,'failed')
  ensure
    guard.close if guard
  end
end

if __FILE__==$PROGRAM_NAME
  id,target,auto=ARGV
  job=File.for_fd(3)
  abort unless File.identical?(job,File.join(CodexUpdate.directory,CodexUpdate.filename(id,'job'))) && job.flock(File::LOCK_EX|File::LOCK_NB)
  CodexUpdate.perform(id,target,auto=='true')
end
