# Only model identifiers and supported effort levels cross the dashboard connection.
module ModelCatalog
  module_function

  def codex(input, output)
    input.sync = true
    input.puts JSON.generate(method: 'initialize', id: 1, params: {clientInfo: {name: 'lidrelay', version: '1'}})
    while (line = output.gets(1024 * 1024))
      message = JSON.parse(line)
      break if message['error']
      case message['id']
      when 1
        input.puts JSON.generate(method: 'initialized', params: {})
        input.puts JSON.generate(method: 'model/list', id: 2, params: {limit: 100})
      when 2
        return Array(message.dig('result', 'data')).first(100).each_with_object({}) do |entry, rows|
          next unless entry.is_a?(Hash) && !entry['hidden']
          id = entry['model'] || entry['id']
          next unless id.is_a?(String) && ModelSettings::MODEL_PATTERN.match?(id)
          levels = Array(entry['supportedReasoningEfforts']).map { |e| e['reasoningEffort'] if e.is_a?(Hash) }
          rows[id] = levels & ModelSettings::EFFORTS
        end
      end
    end
    {}
  end

  def antigravity(text)
    text.each_line.each_with_object({}) do |line, rows|
      id, title = line.strip.split(/\t+/, 2)
      next unless title && ModelSettings::MODEL_PATTERN.match?(id)
      level = id.split('-').last
      rows[id] = ModelSettings::EFFORTS.include?(level) ? [level] : []
      break rows if rows.size >= 100
    end
  end

  # Resolve once for a new request. Resumes use the checkpoint's concrete policy.
  def latest(provider,id,effort,rows)
    if provider=='CLAUDE'
      return id[/\Aclaude-(opus|sonnet|haiku|fable)-\d+(?:-\d+)*\z/,1] || id
    end
    pattern=provider=='CODEX' ? /\Agpt-(\d+(?:\.\d+)*)(-[a-z][a-z0-9]*)\z/ : /\Agemini-(\d+(?:\.\d+)*)(-[a-z][a-z0-9]*-(?:low|medium|high|xhigh|max))\z/
    current=pattern.match(id)
    return id unless current
    version=lambda{|m|m[1].split('.').map(&:to_i)}
    best=version.call(current)
    rows.each do |candidate,levels|
      m=pattern.match(candidate)
      next unless m && m[2]==current[2] && levels.include?(effort)
      next unless (version.call(m)<=>best)==1
      best=version.call(m)
      id=candidate
    end
    id
  end

  def upgrade(profiles,catalog)
    profiles.each_value do |policy|
      ModelSettings::AGENTS.each do |provider|
        policy.fetch(provider).each do |pair|
          pair[0]=latest(provider,pair[0],pair[1],catalog[provider] || {})
        end
      end
    end
    profiles
  end

  # Resolve tiers once, on the execution Mac. Only the runner selects model IDs.
  def adaptive(policy,catalog)
    result={'providers'=>policy.fetch('providers'){Array.new(4,'AUTO')}.dup,'tiers'=>{}}
    ModelSettings::AGENTS.each do |key|
      id,effort=policy.fetch(key).fetch(1)
      # Keep explicit legacy review and sign-off choices until a user opts in.
      result[key]=[[id,effort],[id,effort],policy[key][2].dup,policy[key][3].dup]
      rows=catalog[key] || {}
      result['tiers'][key]=%w[light normal].map do |level|
        target=level=='light' ? 'low' : 'medium'
        cap=ModelSettings::EFFORTS
        target=effort if cap.index(effort)<cap.index(target)
        candidate=id
        case key
        when 'CLAUDE'
          candidate='haiku' if level=='light' && %w[sonnet opus].include?(id)
          candidate='sonnet' if level=='normal' && id=='opus'
          next [id,effort] unless %w[opus sonnet haiku default].include?(id)
        when 'CODEX'
          if id.match?(/\Agpt-[\d.]+-(astra|sol|luna)\z/)
            family=level=='light' || id.end_with?('-luna') ? 'luna' : 'sol'
            candidate=rows.keys.select{|k| k.match?(/\Agpt-[\d.]+-#{family}\z/) && rows[k].include?(target)}
                          .max_by{|k| k.scan(/\d+/).map(&:to_i)} || id
          end
          next [id,effort] unless id=='default' || Array(rows[candidate]).include?(target)
        when 'ANTIGRAVITY'
          match=/\A(gemini-[\d.]+)-(hydrogen|neon|carbon)-\w+\z/.match(id)
          if match
            family=level=='light' || match[2]=='hydrogen' ? 'hydrogen' : 'neon'
            candidate="#{match[1]}-#{family}-#{target}"
          end
          next [id,effort] unless id=='default' || Array(rows[candidate]).include?(target)
        end
        [candidate,target]
      end
    end
    result
  end

  def for_request(profile)
    path=File.join(BASE,'models.json')
    policy=MODEL_PROFILES.fetch(profile)
    return adaptive(policy,{}) unless ModelSettings::AGENTS.any?{|p|policy[p].any?{|id,_|id.start_with?('gpt-','gemini-','claude-')}}
    sources={'CODEX'=>'gpt-', 'ANTIGRAVITY'=>'gemini-'}.select do |provider,prefix|
      policy[provider].any?{|id,_|id.start_with?(prefix)}
    end
    catalog=read(sources.keys)
    File.open(path+'.lock','a',0600) do |lock|
      lock.flock(File::LOCK_EX)
      profiles=ModelSettings.load(path)
      before=JSON.generate(profiles)
      upgrade(profiles,catalog)
      if before!=JSON.generate(profiles)
        temp=path+'.'+SecureRandom.hex(10)
        begin
          File.open(temp,'wx',0600){|f|f.write(JSON.pretty_generate(profiles))}
          raise ModelSettings::Error unless ModelSettings.load(temp)==profiles
          File.rename(temp,path)
        ensure
          File.unlink(temp) if File.exist?(temp)
        end
      end
      adaptive(profiles.fetch(profile),catalog)
    end
  rescue SystemCallError,ModelSettings::Error
    adaptive(policy,{})
  end

  def read(providers=ModelSettings::AGENTS)
    # Both commands are metadata-only. Do not hold models.json.lock while waiting.
    queries = {}
    if providers.include?('CODEX')
      queries['CODEX']=Thread.new { quota_process('CODEX', 'app-server') { |i,o| codex(i,o) } }
    end
    if providers.include?('ANTIGRAVITY')
      queries['ANTIGRAVITY']=Thread.new do
        quota_process('ANTIGRAVITY', 'models') do |i,o|
          i.close
          antigravity(o.read(256 * 1024).to_s)
        end
      end
    end
    queries.transform_values { |thread| thread.value.is_a?(Hash) ? thread.value : {} }
  end
end
