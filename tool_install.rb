require_relative 'toolchain'

# A package grant belongs to a single checkpoint. Never honor Auto/Turbo here.
module ToolInstall
  module_function
  def request(s,items,problem=nil,updates={})
    action={'tool'=>'homebrew','packages'=>items,'run'=>s['info'].fetch('run_id')}
    action['upgrades']=updates unless updates.empty?
    s['pending']={'action'=>action,'digest'=>action_fingerprint(action),'nonce'=>SecureRandom.hex(16),
      'description'=>JSON.pretty_generate(action),'impact'=>problem || '설치 후 같은 작업을 계속합니다.'}
    s['info'].merge!('status'=>'awaiting_action','phase'=>'설치 승인 대기','agent_summary'=>s['pending']['impact'])
  end

  def prepare(s)
    names=ToolRequests.clean(s.delete('required_packages'))-s.fetch('tool_versions',{}).keys
    return false if names.empty?
    brew=Toolchain.brew_path
    raise '실행 Mac에서 Homebrew를 찾지 못했습니다.' unless brew
    formulas=PackageCatalog.names(brew,'formula')
    items=names.map do |name|
      next "formula:#{name}" if formulas.include?(name)
      # Only resolve aliases against the official namespace. Unknown names remain suggestions.
      begin
        data=JSON.parse(PackageCatalog.command(brew,'info','--json=v2','--formula',"homebrew/core/#{name}"))
        row=Array(data['formulae']).first
        canonical=row && row['full_name']
        "formula:#{canonical}" if row && row['tap']=='homebrew/core' && formulas.include?(canonical)
      rescue RuntimeError,JSON::ParserError
        nil
      end
    end.compact.uniq
    return false if items.empty?
    request(s,items)
    true
  rescue StandardError=>e
    return false if s['kind']=='run'
    s['finished']=true
    reason=e.is_a?(RuntimeError) ? clean_note(e.message,180) : '설치 가능한 개발 도구를 확인하세요.'
    s['info'].merge!('status'=>'needs_user','finished_utc'=>utc,'agent_summary'=>reason)
    true
  end

  def roots(brew,name,verified,seen={})
    return seen if seen.key?(name)
    raise '검증되지 않은 의존성입니다.' unless verified.include?(name) && PackageCatalog::NAME.match?(name)
    cellar=File.join(File.dirname(File.dirname(brew)),'Cellar')
    prefix=File.realpath(File.join(File.dirname(cellar),'opt',name))
    raise '설치 경로를 확인하세요.' unless File.dirname(prefix)==File.join(cellar,name)
    raise '설치된 버전이 검증한 패키지와 다릅니다.' unless File.basename(prefix)==verified.fetch(name)
    receipt=JSON.parse(File.read(File.join(prefix,'INSTALL_RECEIPT.json')))
    raise '공식 바이너리 설치 기록이 필요합니다.' unless receipt['poured_from_bottle'] && receipt.dig('source','tap')=='homebrew/core'
    seen[name]=prefix
    Array(receipt['runtime_dependencies']).each do |dep|
      roots(brew,dep.fetch('full_name'),verified,seen)
    end
    seen
  end

  def restore(job,id)
    File.open(File.join(job,'run.lock'),File::RDWR) do |lock|
      return unless lock.flock(File::LOCK_EX|File::LOCK_NB)
      s=snapshot(id)
      return unless s.dig('authorized','tool')=='homebrew' && s.dig('info','status')=='queued'
      s.delete('authorized_digest')
      s.delete('install_grant')
      request(s,s.delete('authorized').fetch('packages'),'설치 확인 실패 · 실행기를 시작할 수 없습니다.')
      write_checkpoint(job,s)
    end
  end

  def resume(s,job)
    if s.fetch('tool_roots',{}).values.any?{|path|!File.directory?(path)}
      s.delete('tool_roots')
      s.delete('tool_versions')
    end
    if (interrupted=s.delete('installing_items'))
      s.delete('worker_pid')
      request(s,interrupted,'설치 확인 실패 · 이전 설치가 중단되었습니다. 다시 확인하세요.')
      write_checkpoint(job,s)
      return false
    end
    action=s['authorized']
    return true unless action && action['tool']=='homebrew'
    info=s.fetch('info')
    items=action['packages']
    grant=s['install_grant']
    unless grant && grant['nonce'].to_s.match?(/\A[0-9a-f]{32}\z/) && grant['digest']==s['authorized_digest'] &&
           action['run']==info['run_id'] && s['authorized_digest']==action_fingerprint(action) &&
           items.is_a?(Array) && items.size.between?(1,8)
      s.delete('authorized')
      s.delete('authorized_digest')
      s.delete('install_grant')
      s['finished']=true
      info.merge!('status'=>'needs_user','finished_utc'=>utc,'agent_summary'=>'설치 승인 정보가 변경되어 중단했습니다.')
      write_checkpoint(job,s)
      return false
    end
    info.merge!('status'=>'running','phase'=>'개발 도구 설치','agent_summary'=>'승인한 개발 도구를 설치하고 있습니다.')
    s.delete('authorized')
    s.delete('authorized_digest')
    s.delete('install_grant')
    s['installing_items']=items
    s['worker_pid']=Process.pid
    write_checkpoint(job,s)
    begin
      brew=Toolchain.brew_path
      items.each do |key|
        type,name=key.split(':',2)
        verified=PackageCatalog.apply(brew,{'action'=>'toolchain','operation'=>'install','install'=>key,'confirm'=>"install:#{key}"},action.fetch('upgrades',{}))
        version=PackageCatalog.installed(brew,type).fetch(key)
        (s['tool_roots']||={}).merge!(roots(brew,name,verified.fetch(:verified)))
        (s['tool_versions']||={})[name]=version
      end
      info['requested_tools']=Array(info['requested_tools'])-s['tool_versions'].keys
      info.merge!('status'=>'queued','phase'=>'작업 재개','agent_summary'=>'개발 도구 설치 확인 완료 · 작업을 계속합니다.')
      s['repair']=['Use the installed tools to continue the interrupted task.'] if s['kind']=='agent'
      true
    rescue PackageCatalog::UpgradeNeeded=>e
      request(s,items,'설치 확인 실패 · 기존 패키지 업데이트 승인이 필요합니다.',action.fetch('upgrades',{}).merge(e.versions))
      false
    rescue StandardError=>e
      reason=e.is_a?(RuntimeError) ? clean_note(e.message,180) : '실행 Mac의 설치 상태를 확인하세요.'
      request(s,items,"설치 확인 실패 · #{reason}")
      false
    ensure
      s.delete('worker_pid')
      s.delete('installing_items')
      write_checkpoint(job,s)
    end
  end
end
