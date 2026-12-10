# Grants are bound to a single run. Never infer a mode from model output or reference files.
module RunPermission
  MODES=%w[manual auto turbo].freeze
  module_function
  def set(s,mode,approved=nil)
    raise '잘못된 권한 모드입니다.' unless MODES.include?(mode)
    grant={'id'=>SecureRandom.hex(12),'run'=>s.fetch('info').fetch('run_id'),'mode'=>mode}
    if mode=='auto'
      text=s['turn_text'] || (s['parent_run'] ? '' : s['task'].to_s)
      urls=text.scan(%r{https://[^\s<>"'`]+}).map{|u|u.sub(/[),.\]]+\z/,'')}.first(64)
      repos=urls.map{|u|u[%r{\Ahttps://github\.com/([\w.-]+/[\w.-]+)(?:[/?#]|\z)}i,1]}.compact
      if approved && approved.fetch('method','GET')=='GET'
        repos<<approved['path'].split('/')[1,2].join('/') if approved['tool']=='github' && approved['path'].start_with?('repos/')
        urls<<approved['url'] if approved['tool']=='web'
      end
      grant['repos']=repos.map{|r|r.downcase.sub(/\.git\z/,'')}.uniq
      grant['urls']=urls.uniq
    end
    s['permission']=grant
  end
  def mode(s)
    g=s['permission']
    return 'manual' unless g && g['run']==s.dig('info','run_id') && MODES.include?(g['mode'])
    return 'manual' unless RUN_PATTERN.match?(g['run']) && g['id'].to_s.match?(/\A[0-9a-f]{24}\z/)
    File.exist?(File.join(BASE,'runs',g['run'],'revoked-'+g['id'])) ? 'manual' : g['mode']
  end
  def revoke(id)
    raise '작업 ID 오류' unless id.is_a?(String) && RUN_PATTERN.match?(id)
    state=snapshot(id)
    raise '권한 상태가 변경되었습니다.' if state['finished'] || mode(state)=='manual'
    file=File.join(BASE,'runs',id,'revoked-'+state['permission']['id'])
    File.open(file,'wx',0600){|f|f.write(utc)}
    {ok:true}
  end
  # Called only on canonicalized requests after agent_external validates the tool and target.
  def automatic?(s,a)
    return false if a['tool']=='mcp'
    return true if a['tool']=='browser' && a.key?('file') && mode(s)!='manual'
    case mode(s)
    when 'turbo' then true
    when 'auto'
      return false unless a.fetch('method','GET')=='GET'
      g=s['permission']
      return g.fetch('urls',[]).include?(a['url']) if a['tool']=='web'
      repo=a['path'].to_s.match(%r{\Arepos/([\w.-]+/[\w.-]+)(?:/(?:contents(?:/[\w.-]+)*|git/(?:trees|blobs|commits)/[\w.-]+|readme|branches(?:/[\w.-]+)?|commits(?:/[\w.-]+)?|languages|tags))?\z})
      !!(repo && g.fetch('repos',[]).include?(repo[1].downcase))
    else false
    end
  end
  def pending(s)
    p=s['pending']
    p && p.slice('description','nonce','impact').merge('mode'=>mode(s))
  end
end
