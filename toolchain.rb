# The menu is the only entry point. Never accept package names or commands from agents.
require_relative "codex_update"
module Toolchain
  module_function
  TOOLS={
    'node'=>['Node.js','node',%w[web node desktop]],'pnpm'=>['pnpm','pnpm',%w[web node]],
    'python'=>['Python','python3',%w[python]],'uv'=>['uv','uv',%w[python]],
    'go'=>['Go','go',%w[go]],'rust'=>['Rust','cargo',%w[rust desktop]],
    'cmake'=>['CMake','cmake',%w[cpp]],'gradle'=>['Gradle','gradle',%w[jvm android]],
    'maven'=>['Maven','mvn',%w[jvm]],'ruby'=>['Ruby','ruby',%w[ruby]],
    'dotnet'=>['.NET','dotnet',%w[dotnet]],'flutter'=>['Flutter','flutter',%w[flutter]],
    'adb'=>['Android SDK · adb','adb',%w[android]],'swift'=>['Swift','swift',%w[swift ios macos]],
    'simctl'=>['Xcode · Simulator','simctl',%w[ios macos]],'docker'=>['Docker CLI','docker',[]]
  }.freeze
  INSTALL=%w[node pnpm uv go rust cmake gradle maven].freeze
  SYSTEM_DIRS=%w[/usr/bin /bin /usr/sbin /sbin].freeze
  USER_DIRS=%w[.local/bin .cargo/bin .bun/bin go/bin .dotnet/tools .npm-global/bin .volta/bin .pyenv/shims .asdf/shims .local/share/mise/shims Library/pnpm].freeze

  def paths
    (USER_DIRS.map{|dir|File.join(Dir.home,dir)} + %w[/opt/homebrew/bin /usr/local/bin] +
      ENV.fetch('PATH','').split(':').select{|path| path.start_with?('/') && path!='/' } +
      SYSTEM_DIRS).map{|dir| File.expand_path(dir)}.uniq
  end

  def runnable?(path)
    File.file?(path) && File.executable?(path)
  end

  def location(exe)
    return system('/usr/bin/xcrun','--find',exe,out:File::NULL,err:File::NULL) if %w[swift simctl].include?(exe)
    paths.any?{|dir|runnable?(File.join(dir,exe))}
  end

  # Discovery is read-only. Never execute a discovered binary or use its name as a formula.
  def discover(dirs=paths)
    known = TOOLS.values.map{|_,exe,_| exe} + %w[claude codex agy lidrelay lidrelay-local codex-code-mode-host]
    commands = {}
    dirs.each do |dir|
      next unless File.directory?(dir)
      system_dir = SYSTEM_DIRS.include?(File.realpath(dir))
      Dir.each_child(dir) do |name|
        next unless name.valid_encoding? && name.match?(/\A[[:alnum:]_][[:alnum:]_.+@-]{0,95}\z/)
        next if commands.key?(name) || known.include?(name)
        next unless runnable?(File.join(dir,name))
        commands[name] = system_dir
        break if commands.size >= 8192
      end
      break if commands.size >= 8192
    rescue SystemCallError
      next
    end
    commands.keys.sort_by(&:downcase).partition{|key| !commands[key]}
  end

  def api(req)
    if req['update']
      id=req['update']
      raise ArgumentError unless CodexUpdate::IDS.include?(id) && req == {'action'=>'toolchain','update'=>id,'confirm'=>id}
    elsif req['automatic']
      value=req['automatic']
      raise ArgumentError unless %w[true false].include?(value) && req == {'action'=>'toolchain','automatic'=>value,'confirm'=>value}
      CodexUpdate.automatic(value=='true')
    elsif req['check']
      raise ArgumentError unless %w[periodic refresh].include?(req['check']) && req.keys.sort==%w[action check]
    end
    brew=%w[/opt/homebrew/bin/brew /usr/local/bin/brew].find{|path|File.executable?(path)}
    if req['install']
      key=req['install']
      raise ArgumentError unless brew && INSTALL.include?(key) && req['confirm']==key
      File.open(File.join(BASE,'toolchain.lock'),File::RDWR|File::CREAT,0600) do |lock|
        raise '다른 설치가 진행 중입니다.' unless lock.flock(File::LOCK_EX|File::LOCK_NB)
        unless location(TOOLS.fetch(key)[1])
          Dir.mktmpdir('tools-',BASE) do |tmp|
            env=ENV.keys.reject{|k| %w[HOME USER LOGNAME PATH LANG TMPDIR LC_ALL].include?(k)}.to_h{|k|[k,nil]}.merge('HOMEBREW_NO_AUTO_UPDATE'=>'1','HOMEBREW_NO_INSTALL_CLEANUP'=>'1','HOMEBREW_NO_INSTALL_UPGRADE'=>'1')
            rc,_,_=capture([brew,'install','--formula',key],tmp,900,'install',tmp,env)
            raise 'Homebrew 설치 실패 · 실행 Mac의 권한과 네트워크를 확인하세요.' unless rc==0
          end
        end
      end
    end
    targets=[]
    if req['run']
      id=req.fetch('run')
      db=catalog
      raise ArgumentError unless RUN_PATTERN.match?(id) && db['runs'][id] && !db.dig('threads',db['runs'][id],'trashed_at')
      s=snapshot(id)
      targets=PlatformChecks.detect((s['original']||{}).merge(s['files']||{})) if s['kind']=='run'
    end
    rows=TOOLS.map do |k,(name,exe,kinds)|
      {id:k,name:name,found:location(exe)==true,installable:!!brew && INSTALL.include?(k),relevant:!(kinds & targets).empty?}
    end
    extra,system_commands = req['check']=='periodic' ? [[],[]] : discover
    extra.each do |exe|
      rows << {id:"path:#{exe}",name:exe,found:true,installable:false,relevant:false}
    end
    updates=CodexUpdate::IDS.map do |key|
      Thread.new { CodexUpdate.inspect_cli(key,req['check'],req['update']==key) }
    end.map(&:value)
    {tools:rows,systemCommands:system_commands,cliUpdates:updates,automaticCLI:CodexUpdate.automatic,codexCLI:updates[1],worker:!!PlatformChecks.bridge,brew:!!brew}
  end
end
