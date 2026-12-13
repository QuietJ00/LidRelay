# Only the settings panel can request a mutation. Never evaluate model output.
module PackageCatalog
  module_function
  TYPES={'formula'=>'core','cask'=>'cask'}.freeze
  NAME=/\A[a-z0-9][a-z0-9+_.@-]{0,119}\z/
  def command(brew,*args)
    Dir.mktmpdir('brew-',BASE) do |tmp|
      env=ENV.keys.reject{|k|%w[HOME USER LOGNAME LANG TMPDIR LC_ALL].include?(k)}.to_h{|k|[k,nil]}
      env.merge!('PATH'=>'/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin',
        'HOMEBREW_NO_AUTO_UPDATE'=>'1','HOMEBREW_NO_INSTALL_CLEANUP'=>'1','HOMEBREW_NO_INSTALL_UPGRADE'=>'1')
      write=%w[install upgrade].include?(args.first)
      rc,out,_=capture([brew,*args],tmp,write ? 840 : 15,'brew',tmp,env)
      raise 'Homebrew 요청 실패 · 실행 Mac의 권한과 네트워크를 확인하세요.' unless rc==0
      raise 'Homebrew 목록이 너무 큽니다.' if !write && out.bytesize>=700_000
      out.force_encoding('UTF-8').scrub
    end
  end

  def installed(brew,type)
    command(brew,'list','--versions',"--#{type}").lines.each_with_object({}) do |line,items|
      name,*versions=line.split
      items["#{type}:#{name}"]=versions.join(', ') if NAME.match?(name) && !versions.empty?
    end
  end

  def names(brew,type)
    command(brew,type=='formula' ? 'formulae' : 'casks').split.select{|n|NAME.match?(n)}.uniq
  end

  def list(brew)
    reads=[['formula','names'],['cask','names'],['formula','installed'],['cask','installed']].map do |type,method|
      Thread.new { method=='names' ? names(brew,type) : installed(brew,type) }
    end
    updates=Thread.new do
      data=JSON.parse(command(brew,'outdated','--json=v2'))
      (%w[formulae casks]).each_with_object({}) do |key,result|
        data.fetch(key).each do |row|
          result["#{key=='formulae' ? 'formula' : 'cask'}:#{row['name']}"]=row['current_version'].to_s
        end
      end
    rescue RuntimeError,JSON::ParserError,KeyError
      nil
    end
    formulae,casks,versions,apps=reads.map(&:value)
    {formulae:formulae,casks:casks,versions:versions.merge(apps),upgrades:updates.value}
  end

  def apply(brew,req)
    key=req.fetch('install')
    operation=req['operation']
    raise ArgumentError unless brew && key.is_a?(String) && %w[install upgrade].include?(operation) &&
      req=={'action'=>'toolchain','install'=>key,'operation'=>operation,'confirm'=>"#{operation}:#{key}"}
    type,name=key.split(':',2)
    raise ArgumentError unless TYPES.key?(type) && NAME.match?(name)
    File.open(File.join(BASE,'toolchain.lock'),File::RDWR|File::CREAT,0600) do |lock|
      raise '다른 설치가 진행 중입니다.' unless lock.flock(File::LOCK_EX|File::LOCK_NB)
      raise 'Homebrew 목록을 다시 확인하세요.' unless names(brew,type).include?(name)
      before=installed(brew,type)[key]
      return {} if operation=='install' && before
      raise '설치 버전을 확인하세요.' if operation=='upgrade' && !before
      command(brew,operation,"--#{type}","homebrew/#{TYPES.fetch(type)}/#{name}")
      after=installed(brew,type)[key]
      raise '설치 버전을 확인하세요.' unless after && after!=before
      {}
    end
  end
end
