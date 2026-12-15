# Dashboard responses exclude prompts, source, raw logs and credentials.
ENV['PATH']=[File.join(Dir.home,'.local/bin'),'/opt/homebrew/bin','/usr/local/bin','/usr/bin','/bin','/usr/sbin','/sbin'].join(':')
ENV['LANG']=ENV['LC_ALL']='en_US.UTF-8'
Encoding.default_external=Encoding::UTF_8
require_relative 'lidrelay'
require_relative 'menu-review'
mode=ARGV.fetch(0)
# Only published artifacts and source changes in this run's manifest are downloadable.
def published_files(id)
  return [] unless id.is_a?(String) && RUN_PATTERN.match?(id)
  root=result_path(id)
  manifest=File.join(root,'run.json')
  return [] unless File.realpath(root)==root && !File.symlink?(manifest)
  info=JSON.parse(File.read(manifest))
  return [] unless info['run_id']==id
  document=info['mode']=='document'
  entries=info.fetch(document ? 'artifacts' : 'changes',{})
  title=nil
  if document
    draft=File.join(root,'changes','document.json')
    if File.file?(draft) && File.realpath(draft)==draft
      title=JSON.parse(File.read(draft))['title'].to_s.gsub(/[^\p{L}\p{N} ._()-]/,' ').strip[0,54]
    end
  end
  files=[]
  entries.each do |key,sha|
    next unless document ? key.match?(/\Adocument\.(pdf|docx|pptx|xlsx|txt|md)\z/) : (info['mode']=='agent' ? agent_path?(key) : safe_path?(key))
    path=File.join(root,document ? key : "changes/#{key}")
    next unless File.file?(path) && File.realpath(path)==path && sha.to_s.match?(/\A[0-9a-f]{64}\z/)
    name=key
    if document
      stem=title.to_s.empty? || title.start_with?('.') ? "작업 결과 #{id[-6,6]}" : title
      name=stem+File.extname(key)
    end
    files << {key:key,name:name,bytes:File.size(path),sha:sha,baseSHA:info.dig('base_digests',key),path:path}
  end
  files
rescue SystemCallError, JSON::ParserError, TypeError
  []
end

if mode == 'upgrade'
  suffix=ARGV[1]
  abort unless %w[json zip].include?(suffix)
  path=File.join(BASE,'updates','app.'+suffix)
  if File.file?(path)
    abort unless File.realpath(path)==path && File.size(path)<=(suffix=='json' ? 4096 : 64*1024*1024)
    STDOUT.binmode
    STDOUT.write(File.binread(path))
  end
  exit
end

if mode == 'plan'
  require_relative 'plan_preview'
  begin
    input=STDIN.gets(131073)
    raise ArgumentError if input.bytesize>131072
    request=JSON.parse(input)
    Thread.current[:preview_pipe]=STDIN if request['live']==true
    puts JSON.generate(PlanPreview.generate(request))
  rescue StandardError
    puts JSON.generate(error:'계획 요청 크기와 형식을 확인하세요.')
  end
  exit
end

if mode=='recording'
  id=ARGV.fetch(1)
  abort unless RUN_PATTERN.match?(id)
  STDOUT.binmode
  STDOUT.write(PlatformChecks.recording(snapshot(id),File.join(BASE,'runs',id)))
  exit
end

if %w[screen baseline].include?(mode)
  id,index=ARGV[1],ARGV[2]
  abort unless id && RUN_PATTERN.match?(id) && index && index.match?(/\A(?:[0-9]|1[01])\z/)
  state=snapshot(id)
  STDOUT.binmode
  STDOUT.write(PlatformChecks.image(state,File.join(BASE,'runs',id),index.to_i,mode=='baseline'))
  exit
end

if mode == 'capabilities'
  begin
    input=STDIN.read(524289)
    raise ArgumentError if input.bytesize>524288
    puts JSON.generate(Capabilities.api(JSON.parse(input)))
  rescue Capabilities::Error=>e
    puts JSON.generate(error:e.message)
  rescue StandardError
    puts JSON.generate(error:'스킬과 도구 설정을 확인하세요.')
  end
  exit
end

if mode == 'models'
  begin
    request = JSON.parse(STDIN.read(65537))
    if request == {'catalog' => true}
      require_relative 'model_catalog'
      puts JSON.generate(catalog: ModelCatalog.read)
      exit
    end
    path = File.join(BASE, 'models.json')
    File.open(path + '.lock', 'a', 0600) do |lock|
      lock.flock(File::LOCK_EX)
      profiles = ModelSettings.load(path)
      unless request == {}
        unless request.is_a?(Hash) && request['before'] == profiles
          puts JSON.generate(error: '다른 곳에서 설정이 바뀌었습니다. 다시 불러오세요.')
          exit
        end
        temp = path + '.' + SecureRandom.hex(10)
        begin
          File.open(temp, 'wx', 0600) { |file| file.write(JSON.pretty_generate(request.fetch('after'))) }
          profiles = ModelSettings.load(temp)
          raise ModelSettings::Error unless profiles == request['after']
          File.rename(temp, path)
        ensure
          File.unlink(temp) if File.exist?(temp)
        end
      end
      puts JSON.generate(profiles: profiles,adaptiveModels:true)
    end
  rescue JSON::ParserError, KeyError, ModelSettings::Error, SystemCallError
    puts JSON.generate(error: '담당 AI, 모델 ID, 추론 강도와 설정 파일 권한을 확인하세요.')
  end
  exit
end

if mode=='projects'
  begin
    req=JSON.parse(STDIN.read(65536))
    case req['action']
    when 'enqueue','cancel' then puts JSON.generate(manage_queue(req))
    when 'toolchain'
      require_relative 'toolchain'
      puts JSON.generate(Toolchain.api(req))
    when 'extract' then puts JSON.generate(EvidenceReader.api(req))
    when 'search' then puts JSON.generate(hits:Discovery.search(catalog,req['query']))
    when 'suggest' then puts JSON.generate(suggestions:studio_suggestions(req.fetch('folder')))
    when 'sync'  then puts JSON.generate(projects_sync(req))
    when 'list' then puts JSON.generate(project_list)
    when 'timeline' then puts JSON.generate(project_timeline(req['thread']))
    else puts JSON.generate(project_action(req))
    end
  rescue StandardError=>e
    puts JSON.generate(error:e.is_a?(RuntimeError) ? e.message : '프로젝트를 처리할 수 없습니다. 새로고침 후 다시 시도하세요.')
  end
  exit
end
if mode=='download'
  request=JSON.parse(STDIN.read(2048))
  id=request.fetch('id')
  abort unless id.is_a?(String) && RUN_PATTERN.match?(id) && snapshot(id)['finished']
  index=request.fetch('index')
  abort unless index.is_a?(Integer) && index>=0
  item=published_files(id).fetch(index)
  abort unless item[:sha]==request['sha'] && item[:bytes]<=512*1024*1024
  STDOUT.binmode
  File.open(item[:path],File::RDONLY|File::NOFOLLOW) do |file|
    IO.copy_stream(file,STDOUT,item[:bytes])
  end
  exit
end

if mode=='action'
  begin
    req=JSON.parse(STDIN.read(16384))
    if %w[allow deny].include?(req['action'])
      agent_decision(req['id'],req['text'],req['action'],req['permission'])
      puts JSON.generate(ok:true)
    else
      puts JSON.generate(review_action(req))
    end
  rescue StandardError
    puts JSON.generate(error:'처리 상태를 확인할 수 없습니다. 새로고침해 주세요.')
  end
  exit
end
abort unless %w[jobs usage detail].include?(mode)
if mode=='detail'
  id=ARGV.fetch(1)
  abort unless RUN_PATTERN.match?(id)
  s=snapshot(id); i=s.fetch('info'); status=run_display_status(s)
  m=review_record(id)
  phase=if s['kind']=='agent' then agent_phase(s)
        elsif s['finished'] then '종료'
        elsif s['checking'] then '테스트'
        elsif s['audit_pending'] then '독립 재검토'
        else PHASE_NAMES[s['next']] || '결과 저장' end
  review={'No independent provider available to recheck reviewer edits'=>'수정에 참여하지 않은 제공자가 없어 재검토를 마치지 못했습니다.',
    'Reviewer also contributed to current files'=>'검토자가 코드 작성에도 참여했습니다.',
    'Recheck found unresolved issues'=>'재검토에서 미해결 문제가 발견됐습니다.',
    'Reviewer edits pending independent recheck'=>'검토자가 수정한 코드를 다시 확인해야 합니다.'}[i['review_note']]
  reasons=[]
  v=i['verification'].to_s
  case status
  when 'review_incomplete'
    reasons << (s['kind']=='agent' ? review_explanation(s) : review || '독립 검토가 완료되지 않았습니다.')
  when 'needs_fix'
    reasons << '최종 검토에서 수정이 필요한 항목이 남았습니다.'
    reasons << display_value(i['stop_reason']) if i['stop_reason'] && i['stop_reason']!='최종 판단 통과'
  when 'needs_user'
    reasons << '검증 환경을 확인해 주세요.' if v.start_with?('blocked:')
    reasons << '첨부 이미지 확인이 필요합니다.' if run_visual_delivery_unconfirmed?(s,i)
    reasons << '작업을 계속하려면 사용자 결정이 필요합니다.' if i['final_action']=='needs_user'
    reasons << '최종 승인을 받지 못했습니다. 작업 결과를 확인하세요.' if reasons.empty?
  when 'tests_failed' then reasons << '테스트 실패 항목을 확인해 주세요.'
  when 'waiting_reset' then reasons << '사용량 초기화를 기다리고 있습니다.'
  when 'paused_quota' then reasons << '사용량 한도로 멈췄습니다. 한도가 초기화되면 수동 재개하세요.'
  when 'interrupted' then reasons << '작업이 중단됐습니다. 저장된 단계부터 재개할 수 있습니다.'
  when 'failed'
    reasons << case i['error'].to_s
    when /authentication|login/i then '제공자 로그인을 확인하세요.'
    when /timeout|timed out/i then '응답 제한 시간을 초과했습니다.'
    when /network/i then '네트워크 연결을 확인하세요.'
    else '실패한 단계와 실행 Mac의 실행 기록을 확인하세요.' end
  end
  stages=i['stages'].map do |r|
    n=PHASES.index{|p|p[0]==r['stage']}
    st=r['status'];st='interrupted' if st=='running' && status!='running'
    {name:n ? PHASE_NAMES[n] : r['stage']=='independent-recheck' ? '독립 재검토' : r['stage'],
      cycle:r['cycle']||1,provider:r['actual']||r['provider_attempted']||'—',model:display_value(r['model_requested']),skills:r['skills'],helpers:r['helpers'],capabilityWarning:r['capability_warning'],
      status:LABELS.fetch(st,st=='retry_exhausted' ? '재시도 한도' : st),
      duration:st=='interrupted' && !r['finished_utc'] ? '—' : elapsed(r['started_utc'],r['finished_utc']),retries:Array(r['retries']).size}
  end
  path=result_path(id)
  files=s['finished'] ? published_files(id).map{|item|item.reject{|key,_|key==:path}} : []
  if s['kind']=='agent' && status=='review_incomplete'
    reasons.concat(Array(i['review_fixes']).map{|v|'• '+clean_note(v,400)})
  elsif i['agent_summary']
    reasons.unshift(i['agent_summary'])
  end
  approval=RunPermission.pending(s)
  puts JSON.generate(id:id,requestedTools:i['requested_tools'],attachmentNotes:i['attachment_notes'],mission:Mission.report(s),hasRecording:!!s['walkthrough'],platformChecks:i['platform_checks'],baselines:Array(s['baseline_images']).map{|r|!r.nil?},screenNames:Array(s['platform_images']).map{|r|r[1]},approval:approval,agent:s['kind']=='agent',files:files,version:m['version'],finished:s['finished'],archived:m['archived'],approvedAt:m['approved_at'],parent:s['parent_run'],child:m['child'],originalLabel:LABELS.fetch(status,status),name:display_value(s['project']||s['kind'])[0,60],label:(m['approved_at'] ? '사용자 승인 완료' : delivery_label(s,status)),phase:phase,cycle:i['cycle']||1,max:i['max_cycles']||1,
    elapsed:elapsed(i['started_utc'],i['finished_utc']),started:Time.iso8601(i['started_utc']).localtime.strftime('%Y-%m-%d %H:%M'),
    reason:reasons.join("\n"),verification:v.start_with?('not run') ? '미실행' : display_value(v),
    review:{true=>'완료',false=>'미완료',nil=>'판정 전'}[i['independent_review']],stages:stages,result:File.directory?(path) ? path : nil,
    wake:i['wake_at'] && Time.at(i['wake_at']).localtime.strftime('%m/%d %H:%M'))
  exit
end
if mode=='jobs'
  db=catalog
  missing=0
  jobs=Dir.children(File.join(BASE,'runs')).grep(RUN_PATTERN).sort.reverse.map do |id|
    begin
      next if db.dig('threads',db['runs'][id],'trashed_at')
      s=snapshot(id)
      i=s.fetch('info')
      m=review_record(id)
      state=run_display_status(s)
      stage=if s['kind']=='agent' then agent_phase(s)
            elsif s['finished'] then '종료'
            elsif s['checking'] then '테스트'
            elsif s['audit_pending'] then '독립 재검토'
            else PHASE_NAMES[s['next']] || '결과 저장' end
      row=i['stages'].reverse.find {|r| r['status']=='running'} if state=='running'
      {'id'=>id,'archived'=>m['archived'],'parent'=>s['parent_run'],'name'=>db.dig('threads',db['runs'][id],'title') || display_value(s['project']||s['kind'])[0,60],'status'=>state,'label'=>(m['approved_at'] ? '사용자 승인 완료' : delivery_label(s,state)),
       'phase'=>stage,'cycle'=>i['cycle']||1,'max'=>i['max_cycles']||1,'wake'=>i['wake_at'],
       'provider'=>row && row['provider_attempted'],'start'=>Time.iso8601(i.fetch('started_utc')).to_i}
    rescue StandardError
      missing+=1
      nil
    end
  end.compact
  active,past=jobs.partition {|r| %w[running waiting_reset queued].include?(r['status'])}
  puts JSON.generate(jobs:active+past,skipped:missing)
else
  requested=ARGV.length==1 ? TOOLS.keys : ARGV.fetch(1).split(',',-1)
  abort 'Invalid provider selection' unless ARGV.length<=2 && !requested.empty? && (requested-TOOLS.keys).empty?
  t=(TOOLS.keys & requested).map {|k| [k,Thread.new {read_quota(k) rescue []}]}
  result=t.flat_map do |k,thread|
    groups=thread.value.group_by {|v| v['group']}
    groups[k]=[] if groups.empty?
    groups.map do |g,rows|
      title=case k
      when 'CODEX' then g.downcase=='codex' ? 'Codex' : "Codex · #{g}"
      when 'ANTIGRAVITY' then {'Gemini Models'=>'Antigravity · Gemini','Claude and GPT models'=>'Antigravity · Claude / GPT','ANTIGRAVITY'=>'Antigravity'}.fetch(g,"Antigravity · #{g}")
      else g=='CLAUDE' ? 'Claude Code' : g end
      {key:k,title:title,rows:rows.map {|v| {window:v['window'],remaining:v['remaining'],reset:v['reset_text'] && v['reset'] ? v['reset']-60 : v['reset'],text:v['reset_text']}}}
    end
  end
  Routing.quota(result,requested)
  puts JSON.generate(groups:result)
end
