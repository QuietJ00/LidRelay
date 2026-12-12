require_relative 'deliverables'
# Separate human decisions from immutable run evidence.
def review_dir(id)
  raise 'invalid id' unless id.is_a?(String) && RUN_PATTERN.match?(id)
  File.join(BASE,'runs',id)
end

def review_record(id)
  path=File.join(review_dir(id),'human-review.json')
  File.file?(path) ? JSON.parse(File.read(path)) : {'version'=>0,'archived'=>false,'events'=>[]}
end

def review_write(dir,m)
  tmp=File.join(dir,".decision-#{SecureRandom.hex(8)}")
  File.open(tmp,'wx',0600){|f|f.write(JSON.generate(m));f.flush;f.fsync}
  File.rename(tmp,File.join(dir,'human-review.json'))
end

def revision_checkpoint(s,parent,id,text)
  s=result_snapshot(s)
  task=s.fetch('task')+"\n\nUser revision request (apply to the supplied previous result):\n"+text
  raise 'limit' if task.bytesize>30000
  n=s.select{|k,_| %w[version profile model_policy original files kind document_formats slide_source slide_runs tool_evidence automatic deck_digest deck_runs web_root scopes project source_index indexed_refs refs_digest auto_wait history].include?(k)}
  n['turn_text']=text
  feedback=Array(s['feedback']).dup
  feedback << clean_note(s['turn_text'],600) if s['turn_text'].to_s.match?(/앞으로|다음부터|항상|선호|always|prefer/i)
  n['feedback']=feedback.uniq.last(5)
  n.merge!('parent_run'=>parent,'task'=>task,'next'=>0,'quota'=>{},'verified_once'=>false,'finished'=>false)
  n['info']=s['info'].select{|k,_| %w[mode document_formats model_profile base_commit references].include?(k)}.merge(
    'run_id'=>id,'started_utc'=>utc,'stages'=>[],'status'=>'queued','verification'=>'not run','parent_run'=>parent)
  requested=Deliverables.requirements(text)
  if s['kind']=='document' && requested.any?
    n.delete('slide_source') unless requested['formats']==['pptx']
    n.delete('slide_runs') unless n['slide_source']
    if Deliverables.separate?(requested)
      n['previous_document']=s.dig('files','document.json')
      setup_agent(n,task)
      n['automatic']=true
    else
      n['document_formats']=n['info']['document_formats']=requested.fetch('formats')
    end
  elsif s['kind']=='agent'
    setup_agent(n,task)
  end
  init_cycles(n)
  n
end

def launch_revision(id)
  Host.launch('lidrelay.rb','resume',id)
end

def review_action(req)
  id=req.fetch('id'); dir=review_dir(id)
  action=req['action']
  File.open(File.join(dir,'run.lock'),File::RDWR|File::CREAT,0600) do |lock|
    return {error:'작업이 실행 중입니다.'} unless lock.flock(File::LOCK_EX|File::LOCK_NB)
    s=snapshot(id)
    return {error:'종료된 작업만 처리할 수 있습니다.'} unless s['finished']
    m=review_record(id)
    return {error:'상태가 변경됐습니다. 새로고침 후 다시 확인하세요.'} unless req['version']==m['version']
    event={'action'=>action,'at'=>utc}
    case action
    when 'approve'
      return {error:'이미 승인한 작업입니다.'} if m['approved_at']
      m['approved_at']=event['at'];m['archived']=true
    when 'archive','restore'
      m['archived']=action=='archive'
    when 'revise'
      text=req['text'].to_s.strip
      return {error:'민감정보를 제외한 수정사항을 1~1000자로 입력하세요.'} unless text.length.between?(1,1000) && !text.include?("\0") && !SECRET.match?(text)
      return {error:'누적 요청 길이 한도를 초과했습니다.'} if s['task'].bytesize+text.bytesize+90>30000
      if m['child'] && !snapshot(m['child'])['finished']
        return {error:'이미 재작업이 진행 중이거나 중단되어 있습니다. 목록에서 확인하세요.'}
      end
      child='dev-'+Time.now.utc.strftime('%Y%m%d-%H%M%S')+'-'+SecureRandom.hex(3)
      n=revision_checkpoint(s,id,child,text)
      path=review_dir(child)
      Dir.mkdir(path,0700)
      begin
        if n['refs_digest']
          refs=File.join(dir,'refs')
          raise 'refs' unless File.directory?(refs) && !File.symlink?(refs) && Dir.glob(refs+'/**/*',File::FNM_DOTMATCH).none?{|f| File.symlink?(f)}
          FileUtils.cp_r(refs,File.join(path,'refs'))
        end
        write_checkpoint(path,n)
        ensure_registered(n)
      rescue StandardError
        FileUtils.remove_entry_secure(path)
        raise
      end
      event['child']=m['child']=child
    else return {error:'지원하지 않는 작업입니다.'}
    end
    m['version']+=1;m['events']<<event
    review_write(dir,m)
    if child && !launch_revision(child)
      n['info']['status']='failed';n['info']['error']="Unable to start worker; use #{INSTANCE} resume"
      write_checkpoint(path,n)
      return {error:"실행 실패 · 실행 Mac에서 #{INSTANCE} resume #{child}"}
    end
    {ok:true,child:child}
  end
end
