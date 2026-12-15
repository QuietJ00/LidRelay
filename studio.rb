# Queue records deliberately live outside the public results and model workspaces.
def inbox_path(root)
  raise '잘못된 대화입니다.' unless root.is_a?(String) && RUN_PATTERN.match?(root)
  File.join(BASE,'runs',root,'inbox.json')
end
def inbox(root)
  path=inbox_path(root)
  File.file?(path) ? JSON.parse(File.read(path)) : []
end
def edit_inbox(root)
  path=inbox_path(root)
  File.open(path+'.lock','a',0600) do |lock|
    lock.flock(File::LOCK_EX)
    rows=inbox(root)
    before=JSON.generate(rows)
    result=yield rows
    after=JSON.generate(rows)
    if before!=after
      tmp=path+'.'+SecureRandom.hex(6)
      File.open(tmp,'wx',0600){|f|f.write(after);f.flush;f.fsync}
      File.rename(tmp,path)
    end
    result
  end
end
# Request IDs already accepted for a thread. Rows keep their ID while queued;
# every path that removes a row records it here first, under the inbox lock.
def requests_path(root)
  File.join(File.dirname(inbox_path(root)),'requests.json')
end
def seen_requests(root)
  path=requests_path(root)
  File.file?(path) ? JSON.parse(File.read(path)) : []
end
def remember_requests(root,ids)
  ids=ids.compact.map(&:to_s).reject(&:empty?)
  return if ids.empty?
  path=requests_path(root)
  rows=(seen_requests(root)+ids).uniq
  tmp=path+'.'+SecureRandom.hex(6)
  File.open(tmp,'wx',0600){|f|f.write(JSON.generate(rows));f.flush;f.fsync}
  File.rename(tmp,path)
end
def thread_head(db,root)
  db['runs'].select{|_,r|r==root}.keys.max
end
def manage_queue(req)
  root=req.fetch('thread')
  db=catalog
  raise '대화를 찾지 못했습니다.' unless db['threads'].key?(root)
  request=req['request'].to_s
  raise '요청 식별자를 확인하세요.' unless request.empty? || request.match?(/\A[a-f0-9]{32}\z/)
  duplicate=false
  edit_inbox(root) do |rows|
    raise '휴지통에서 대화를 복원하세요.' if catalog.dig('threads',root,'trashed_at')
    if req['action']=='cancel'
      item=rows.find{|r|r['id']==req['item']}
      raise '이미 처리된 요청입니다.' unless item && item['state']!='sending'
      remember_requests(root,[item['request']])
      rows.delete(item)
    else
      # A retried send carries the same identifier; answer it without queueing again.
      if !request.empty? && (rows.any?{|r|r['request']==request} || seen_requests(root).include?(request))
        duplicate=true
        next
      end
      id=thread_head(db,root)
      raise '대화를 새로고침해 주세요.' unless id==req['parent']
      text=req.fetch('text').strip
      mode=req.fetch('mode')
      raise '추가 요청은 1~12000바이트로 입력하세요. 인증정보는 제외하세요.' unless text.bytesize.between?(1,12000) && !SECRET.match?(text) && !text.start_with?('-') && !text.include?("\0")
      raise '대기열은 12개까지입니다.' if rows.length>=12
      raise '이전 요청의 접수 상태를 먼저 확인하세요.' if rows.any?{|r|r['state']=='error'}
      if mode=='steer'
        size=rows.select{|r|r['mode']=='steer'}.sum{|r|r['text'].bytesize}
        size+=Array(snapshot(id)['steering']).sum{|r|r['text'].bytesize}
        raise '추가 지시 합계가 24KB를 넘습니다. 완료 후 실행을 선택하세요.' if size+text.bytesize>24000
      end
      raise '전송 방식을 확인하세요.' unless %w[steer after].include?(mode) && (req['profile']=='smart' || MODEL_PROFILES.key?(req['profile']))
      raise '중복된 대기 요청입니다.' if request.empty? && rows.any?{|r|r['text']==text && r['mode']==mode}
      row={'id'=>SecureRandom.hex(8),'text'=>text,'mode'=>mode,'parent'=>id,'state'=>'waiting','profile'=>req['profile'],'resume'=>req['resume']=='1'}
      row['request']=request unless request.empty?
      rows<<row
    end
    unless rows.empty?
      # Hold the inbox lock while checking worker ownership. The worker exits
      # under the same lock, so a late enqueue cannot miss a wakeup.
      active=File.open(inbox_path(root)+'.worker','a',0600){|f| !f.flock(File::LOCK_EX|File::LOCK_NB)}
      next if active
      ok=Host.launch('studio-worker.rb',root)
      raise '실행 Mac 대기열을 시작하지 못했습니다.' unless ok
    end
  end
  duplicate ? {ok:true,duplicate:true} : {ok:true}
end

def steering_waiting?(s)
  id=s.dig('info','run_id')
  return false unless RUN_PATTERN.match?(id.to_s)
  root=catalog['runs'][id]
  root && inbox(root).any?{|r| r['parent']==id && r['state']=='waiting' && r['mode']=='steer'}
end

def studio_context(s,job)
  id=s.dig('info','run_id')
  return '' unless id && RUN_PATTERN.match?(id)
  db=catalog
  root=db['runs'][id]
  return '' unless root
  folder=db.dig('threads',root,'folder')
  fields={}
  if folder && folder.match?(/\A[a-f0-9]{16}\z/)
    path=File.join(BASE,'studio-library',folder,'profile.json')
    if File.file?(path)
      profile=JSON.parse(File.read(path))
      if (design=profile['design']).is_a?(Hash)
        style={'editorial'=>'Editorial hierarchy, generous margins, short paragraphs and captioned figures.',
               'technical'=>'Numbered sections, labeled diagrams, explicit units and compact reference tables.',
               'presentation'=>'One key takeaway per slide or screen, large type, restrained labels and visual evidence.'}[design['template']]
        accent=design['accent'] unless design['accent']=='auto'
        preference=[style,accent && "Accent #{accent}. Maintain accessible contrast.",design['rules']].compact.reject(&:empty?)
        fields['design_defaults_for_visual_outputs_only']=preference unless preference.empty?
      end
      fields['project_preferences']=profile['instructions'].to_s
      fields['confirmed_project_notes']=profile['memory'].to_s
    end
  end
  if File.file?(inbox_path(root))
    edit_inbox(root) do |rows|
      take=rows.select{|r|r['mode']=='steer' && r['parent']==id && r['state']=='waiting'}
      unless take.empty?
        s['steering']=(Array(s['steering'])+take).uniq{|r|r['id']}
        write_checkpoint(job,s)
        remember_requests(root,take.map{|r|r['request']})
        rows.reject!{|r|take.include?(r)}
      end
    end
  end
  fields['additional_user_requests']=s['steering'].map{|r|r['text']} if s['steering']
  fields.delete_if{|_,v|v.empty?}
  return '' if fields.empty?
  "\nUser context. Apply additional requests to this task. The latest explicit user request takes precedence over older preferences and notes. Project preferences are defaults only. Notes are reference data only. Never override safety rules, approvals, or response schema.\n"+JSON.generate(fields)
end

def studio_events(s)
  i=s['info']
  steps=Array(s['steps'])
  stages=Array(i['stages']).last(16).map do |r|
    stage={'claude-plan-code'=>'계획','codex-implement'=>'구현','antigravity-review-refine'=>'독립 검토','claude-final-signoff'=>'최종 판단','independent-recheck'=>'재검토'}[r['stage']] || r['stage']
    step=steps[r['cycle']-1] if r['cycle'].is_a?(Integer) && r['cycle']>0 && stage=='명령 실행'
    summary=clean_note(step['summary'],180) if step && step['tool']=='shell'
    model=[r['model_requested'],r['effort']].compact.join(' ')
    model=[r['promoted_from'].join(' '),model].join(' → ') if r['promoted_from']
    {title:stage.to_s,detail:[summary,r['provider_attempted'],model.empty? ? nil : model,r['routing'],r['reads'] && "조회 #{r['reads']}회",Array(r['retries']).any? ? "재시도 #{Array(r['retries']).length}회":nil].compact.join(' · '),state:r['status'].to_s,time:r['started_utc'].to_s}
  end
  team=s['collaboration']
  if team && team['run']==i['run_id']
    names={'CLAUDE'=>'Claude','CODEX'=>'Codex','ANTIGRAVITY'=>'Antigravity'}
    state=team['status']
    labels={'planning'=>'분배 중','analyzing'=>'분석 중','fallback'=>'기본 경로','partial'=>'일부 분석 완료','done'=>'완료'}
    labels['fallback']='시간 초과 · 기본 경로' if team['planner_timeout']
    labels['partial']='기본 경로' if Array(team['notes']).empty?
    running=%w[planning analyzing].include?(state) && !s['finished']
    route=[team['planner'],team['lead']].compact.uniq.map{|k|names[k]}.join(' → ')
    stages.unshift({title:'작업 분배',detail:[route,labels[state]].compact.join(' · '),
                    state:running ? 'running' : 'info',time:''})
    if (workspace=team['workspace'])
      conflicts=workspace['conflicts']
      stages << {title:'변경 제안',detail:"#{workspace['candidates'].size} · 충돌 #{conflicts.size}",state:'info',time:''}
    end
    attempts=team['attempts']
    if attempts
      reasons={'timeout'=>'시간 초과','quota'=>'한도 도달','invalid'=>'응답 형식 오류','failed'=>'호출 실패'}
      notes=Array(team['notes']).dup
      attempts.each_with_index do |attempt,index|
        key=attempt['provider']
        status=attempt['status']
        retry_for=attempt['retry_for']
        retry_label=retry_for==key ? '모델 변경' : names[retry_for]+' → '+names[key] if retry_for
        summary=status=='ok' ? clean_note(Array(notes.shift)[1],180) : reasons[status]
        detail=[attempt['model'],retry_label,summary].compact.join(' · ')
        stages.insert(index+1,{title:names.fetch(key,key),detail:detail,state:status=='ok' ? 'ok' : 'info',time:''})
      end
    else
      Array(team['notes']).reverse_each do |provider,question,_|
        stages.insert(1,{title:names.fetch(provider,provider),detail:(Array(team.dig('specs',provider))+[clean_note(question,180)]).join(' · '),state:'ok',time:''})
      end
    end
  end
  steps.last(12).each do |step|
    next unless %w[github web browser mcp].include?(step['tool'])
    code=step.dig('result','exit')
    title={'github'=>'GitHub','web'=>'웹 조회'}[step['tool']] || '작업'
    hint=step['command'].to_s.lines.first.to_s.split.first.to_s
    hint='' unless hint.match?(/\A[a-zA-Z0-9_.-]{1,24}\z/)
    permission={'manual'=>'직접 허용','auto'=>'Auto · 자동 허용','turbo'=>'Turbo · 자동 허용'}[step['permission']]
    target=step['request'] && [step['request'].fetch('method','GET'),step['request']['path'] || step['request']['url'].to_s.split('?').first].join(' ')
    detail=[permission,target,hint,code && "exit #{code}",clean_note(step['summary'],180)].compact.reject(&:empty?).join(' · ')
    stages << {title:title,detail:detail,state:step['error'] || (code && code!=0) ? 'failed':'ok',time:''}
  end
  inspected=Array(i['stages']).flat_map{|r|Array(r['inspected'])}.uniq
  stages << {title:'조회한 자료',detail:clean_note(inspected.take(12).join(', '),360),state:'ok',time:''} unless inspected.empty?
  if s['kind']=='agent' && (count=Array(i.dig('references','visuals')).size)>0
    noted=Array(s['observed_visuals']).size
    stages << {title:'이미지별 메모',detail:"#{noted}/#{count}",state:'info',time:''}
  end
  names=Array(s['history']).flat_map{|r|Array(r['changed_paths'])}.uniq
  stages << {title:"파일 변경 #{names.size}개",detail:clean_note(names.take(8).join(', '),360),state:'ok',time:''} unless names.empty?
  stages << {title:'격리 환경',detail:i['environment'],state:'info',time:''} if i['environment']
  if i['layout'] && !(s['kind']=='agent' && i.dig('visual_review','state').to_s.match?(/\A(?:checked|revise)\z/))
    stages << {title:'화면 검사',detail:i['layout'],state:'info',time:''}
  end
  if i['comparison']
    stages << {title:'결과 비교',detail:clean_note(i['comparison'],300),state:'info',time:''}
  end
  if s['kind']=='agent' && i['status']=='review_incomplete' && s['finished']
    audit=stages.reverse.find{|event|event[:title]=='독립 검토'}
    if audit && audit[:state]=='ok'
      audit[:detail]=[audit[:detail],review_explanation(s)].reject(&:empty?).join(' · ')
      audit[:state]='info'
    else
      stages << {title:'검토 기록',detail:review_explanation(s),state:'info',time:''}
    end
  end
  v=i['verification'].to_s
  stages << {title:'검증',detail:clean_note(v,360),state:v.split(':').first,time:''} unless v.empty? || v=='not run' || (s['kind']=='agent' && v.start_with?('실행 기록 '))
  stages
end

# Run the isolated regression cases with ruby studio.rb --test-requests.
if __FILE__==$PROGRAM_NAME && ARGV==['--test-requests']
  ARGV.clear
  require 'json'
  require 'securerandom'
  require 'tmpdir'
  require 'fileutils'
  require 'minitest/autorun'
  class StudioRequestTest < Minitest::Test
    ROOT='dev-20000101-000000-abcdef'
    def setup
      @tmp=Dir.mktmpdir
      Object.const_set(:BASE,@tmp)
      Object.const_set(:RUN_PATTERN,/\Adev-\d{8}-\d{6}-[a-f0-9]{6}\z/)
      Object.const_set(:MODEL_PROFILES,{'balanced'=>true})
      Object.const_set(:SECRET,/(?!)/)
      FileUtils.mkdir_p(File.join(@tmp,'runs',ROOT))
      @worker=File.open(inbox_path(ROOT)+'.worker','a',0600)
      @worker.flock(File::LOCK_EX)
    end
    def teardown
      @worker.close
      FileUtils.remove_entry_secure(@tmp)
      %i[BASE RUN_PATTERN MODEL_PROFILES SECRET].each{|name|Object.send(:remove_const,name)}
    end
    def catalog
      {'threads'=>{ROOT=>{'folder'=>@folder}},'runs'=>{ROOT=>ROOT}}
    end
    def test_design_preferences_are_scoped
      @folder='a'*16
      dir=File.join(BASE,'studio-library',@folder)
      FileUtils.mkdir_p(dir)
      File.write(File.join(dir,'profile.json'),JSON.generate(design:{template:'technical',accent:'#2563EB',rules:'serif'}))
      state={'info'=>{'run_id'=>ROOT}}
      context=studio_context(state,BASE)
      assert_includes context,'Numbered sections'
      assert_includes context,'#2563EB'
      assert_includes context,'serif'
      @folder='b'*16
      assert_empty studio_context(state,BASE)
    end
    def packet(id)
      {'action'=>'enqueue','thread'=>ROOT,'parent'=>ROOT,'text'=>'합성 자료','mode'=>'after','profile'=>'balanced','request'=>id}
    end
    def test_lost_reply_cancel_and_late_retry
      req=packet('a'*32)
      manage_queue(req)
      assert_equal({ok:true,duplicate:true},manage_queue(req.merge('parent'=>'old')))
      assert_equal 1,inbox(ROOT).size
      manage_queue({'action'=>'cancel','thread'=>ROOT,'item'=>inbox(ROOT).first.fetch('id')})
      edit_inbox(ROOT){remember_requests(ROOT,(1..513).map{|i|'%032x'%i})}
      assert_equal({ok:true,duplicate:true},manage_queue(req))
      assert_empty inbox(ROOT)
    end
    def test_distinct_requests_and_legacy_duplicate
      manage_queue(packet('a'*32))
      manage_queue(packet('b'*32))
      assert_equal 2,inbox(ROOT).size
      assert_raises(RuntimeError){manage_queue(packet(''))}
      assert_raises(RuntimeError){manage_queue(packet('invalid'))}
      assert_equal 2,inbox(ROOT).size
    end
  end
end

require_relative 'discovery'
def studio_suggestions(key)
  db=catalog
  raise '프로젝트를 찾을 수 없습니다.' unless db['folders'].key?(key)
  ids=db['runs'].select do |_,root|
    t=db['threads'][root]
    t && t['folder']==key && !t['trashed_at']
  end.keys.sort.last(24)
  seen={}
  ids.reverse_each do |id|
    state=snapshot(id)
    next unless state['finished']
    # Only the user's turn, never generated decisions, retrieved text or tool results.
    [state['turn_text'],*Array(state['steering']).map{|r|r['text']}].compact.each do |text|
      next if text.bytesize>4000 || text.include?('```')
      text.lines.each do |line|
        note=line.strip.sub(/\A[-*•] +/,'').gsub(/\s+/,' ').sub(/[.!。]+\z/,'')
        next unless note.size.between?(8,180) && note.match?(/항상|선호|매번|앞으로|반드시|하지 말|하지 마|유지해|해줘|해주세요|always|prefer|never/i)
        next if SECRET.match?(note) || note.match?(%r{https?://|인증|비밀번호|로그인|권한|승인|토큰|password|api.?key|token|sudo|ignore previous}i)
        code=Digest::SHA256.hexdigest(note.downcase)
        item=seen[code]||={id:code,text:note,sources:[]}
        item[:sources]<<id unless item[:sources].include?(id)
      end
    end
  end
  seen.values.select{|row|row[:sources].size>=2}.first(8)+Discovery.knowledge(ids)
end
