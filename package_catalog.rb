require_relative 'bottle_trust'
module PackageCatalog
  module_function
  TYPES={'formula'=>'core','cask'=>'cask'}.freeze
  NAME=/\A[a-z0-9][a-z0-9+_.@-]{0,119}\z/
  def command(brew,*args)
    Dir.mktmpdir('brew-',BASE) do |tmp|
      env=ENV.keys.reject{|k|%w[HOME USER LOGNAME LANG TMPDIR LC_ALL].include?(k)}.to_h{|k|[k,nil]}
      env.merge!('PATH'=>'/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin',
        'HOMEBREW_NO_INSTALLED_DEPENDENTS_CHECK'=>'1','HOMEBREW_NO_AUTO_UPDATE'=>'1','HOMEBREW_NO_INSTALL_CLEANUP'=>'1','HOMEBREW_NO_INSTALL_UPGRADE'=>'1')
      write=%w[install upgrade].include?(args.first)
      rc,out,_=capture([brew,*args],tmp,write ? 840 : (args.first=='fetch' ? 300 : 15),'brew',tmp,env)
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

  # A short name may refer to a third-party tap. Keep those rows read-only.
  def external(brew,type)
    command(brew,'list','--full-name',"--#{type}").split.map do |entry|
      next unless entry.include?('/') && !entry.start_with?("homebrew/#{TYPES.fetch(type)}/")
      "#{type}:#{entry.split('/').last}"
    end.compact
  end

  def verify_origin(brew,type,name)
    info=JSON.parse(command(brew,'info','--json=v2',"--#{type}",name))
    rows=info.fetch(type=='formula' ? 'formulae' : 'casks')
    key=type=='formula' ? 'full_name' : 'token'
    unless rows.size==1 && rows.first['tap']=="homebrew/#{TYPES.fetch(type)}" && rows.first[key]==name
      raise 'Homebrew 공식 패키지의 출처를 확인할 수 없습니다.'
    end
    rows.first
  end

  def list(brew)
    reads=[['formula','names'],['cask','names'],['formula','installed'],['cask','installed']].map do |type,method|
      Thread.new { method=='names' ? names(brew,type) : installed(brew,type) }
    end
    updates=Thread.new do
      excluded=TYPES.keys.flat_map{|type|external(brew,type)}
      data=JSON.parse(command(brew,'outdated','--json=v2'))
      (%w[formulae casks]).each_with_object({}) do |key,result|
        data.fetch(key).each do |row|
          id="#{key=='formulae' ? 'formula' : 'cask'}:#{row['name']}"
          result[id]=row['current_version'].to_s unless excluded.include?(id)
        end
      end
    rescue RuntimeError,JSON::ParserError,KeyError
      nil
    end
    formulae,casks,versions,apps=reads.map(&:value)
    {formulae:formulae,casks:casks,versions:versions.merge(apps),upgrades:updates.value}
  end

  class UpgradeNeeded < RuntimeError
    attr_reader :versions
    def initialize(versions)
      @versions=versions
      super("먼저 업데이트하세요 · "+versions.map{|k,v|"#{k} #{v}"}.join(', '))
    end
  end

  def apply(brew,req,approved={})
    key=req.fetch('install')
    operation=req['operation']
    raise ArgumentError unless brew && key.is_a?(String) && %w[install upgrade].include?(operation) &&
      req=={'action'=>'toolchain','install'=>key,'operation'=>operation,'confirm'=>"#{operation}:#{key}"}
    type,name=key.split(':',2)
    raise ArgumentError unless TYPES.key?(type) && NAME.match?(name)
    raise 'Cask는 자동 설치할 수 없습니다.' unless type=='formula'
    File.open(File.join(BASE,'toolchain.lock'),File::RDWR|File::CREAT,0600) do |lock|
      raise '다른 설치가 진행 중입니다.' unless lock.flock(File::LOCK_EX|File::LOCK_NB)
      raise 'Homebrew 목록을 다시 확인하세요.' unless names(brew,type).include?(name)
      raise '외부 저장소 패키지는 직접 관리하세요.' if external(brew,type).include?(key)
      verify_origin(brew,type,name)
      inventory=installed(brew,type)
      before=inventory[key]
      checked=BottleTrust.check!(brew,name)
      changes=checked.select do |token,expected|
        current=inventory["formula:#{token}"]
        current && !current.split(', ').include?(expected)
      end
      upgrades=changes.keys
      upgrades |= [name] if operation=='upgrade'
      # Refuse shared upgrades instead of letting brew mutate unrelated dependents.
      upgrades.each do |token|
        users=command(brew,'uses','--installed','--recursive','--formula',"homebrew/core/#{token}")
        raise "다른 설치 패키지가 사용 중입니다 · #{token}" unless users.strip.empty?
      end
      changes.delete(name) if operation=='upgrade'
      unless changes.empty?
        raise UpgradeNeeded.new(changes) unless changes.all?{|token,v|approved[token]==v}
        command(brew,'upgrade','--force-bottle','--formula',*changes.keys.map{|token|"homebrew/core/#{token}"})
      end
      unless operation=='install' && before
        raise '설치 버전을 확인하세요.' if operation=='upgrade' && !before
        command(brew,operation,'--force-bottle',"--#{type}","homebrew/#{TYPES.fetch(type)}/#{name}")
      end
      inventory=installed(brew,type)
      checked.each do |token,expected|
        raise "설치 버전 확인 실패 · #{token}" unless inventory.fetch("formula:#{token}",'').split(', ').include?(expected)
      end
      return {verified:checked} if operation=='install' && before
      after=inventory[key]
      raise '설치 버전을 확인하세요.' unless after && after!=before
      {verified:checked}
    end
  end
end
