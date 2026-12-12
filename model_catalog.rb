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

  def for_request(profile)
    path=File.join(BASE,'models.json')
    policy=MODEL_PROFILES.fetch(profile)
    return policy unless ModelSettings::AGENTS.any?{|p|policy[p].any?{|id,_|id.start_with?('gpt-','gemini-','claude-')}}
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
      profiles.fetch(profile)
    end
  rescue SystemCallError,ModelSettings::Error
    policy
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
