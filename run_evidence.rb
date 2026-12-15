# Evidence lives in the private checkpoint. Only short labels go to the GUI.
require 'tmpdir'
require_relative 'execution_policy'

def run_intent(s)
  info=s.fetch('info')
  {'goal'=>clean_note(s['turn_text'] || s['task'],1000),
   'input'=>s['parent_run'],'version'=>s['base_artifact'] || s['refs_digest'] || info['base_commit'],
   'scope'=>s['scopes'],'profile'=>s['profile'],'mode'=>s['kind'],
   'completion'=>s['kind']=='agent' ? 'answer or confirmed tool result' : 'review and artifact checks',
   'check'=>s['document_formats'] || (s['web_root'] ? 'web' : 'supported isolated checks')}
end

def remember_check(s)
  i=s['info']
  state=ExecutionPolicy.verification_state(i['verification'])
  i['check_state']=state
  return if s['best_checked'] && state!='passed'
  return unless state=='passed' && i['cycle'].to_i<i['max_cycles'].to_i
  s['last_pass']=JSON.parse(JSON.generate(s.slice('files','rendered','verification_log','walkthrough','platform_images','baseline_images','visual_samples','screen_hashes').merge(
    'info'=>i.slice('cycle','artifacts','verification','independent_review','review_digest','platform_checks','layout','visual_review'))))
end

def result_snapshot(s)
  if Outcome.prefer_prior?(s)
    best=s['best_checked']
    s['info']['retained_cycle']=best.dig('info','cycle')
    s['info']['comparison']="#{best.dig('info','cycle')}차 검사본 제공 · 최신 수정본보다 검증 근거가 충분합니다."
    return s.merge(best).merge('info'=>s['info'].merge(best['info']),'last_pass'=>nil)
  end
  last=s['last_pass']
  return s unless last && s['finished'] && s.dig('info','check_state')!='passed'
  s['info']['retained_cycle']=last.dig('info','cycle')
  s.merge(last).merge('info'=>s['info'].merge(last['info']),'last_pass'=>nil)
end

# A completed CLI call and an accepted deliverable are separate facts.
def review_explanation(s)
  i=s.fetch('info')
  rows=Array(i['stages']).select{|r|r['stage']=='독립 검토'}
  last=rows.last
  round=rows.map{|r|r['cycle']}.compact.uniq.size
  where=last && last['cycle'] ? "#{round}차 독립 검토 · #{last['cycle']}단계" : '독립 검토'
  count=Array(i['review_fixes']).size
  stop=i['review_stop']
  if !stop && count>0 && last && last['status']=='ok' && last['cycle']==i['cycle'] && Array(s['rejected_versions']).size>=2
    stop='limit'
  end
  why={'limit'=>'자동 수정 2회 한도 도달','unchanged'=>'같은 결과가 다시 제출됨','budget'=>'실행 단계 한도 도달',
       'unavailable'=>'독립 검토 가능한 담당자 없음','no_verdict'=>'유효한 검토 응답 없음'}[stop]
  if !why && last && last['status']!='ok'
    why=case last['error'].to_s
        when /timeout|timed out/i then '응답 시간 초과'
        when /quota|rate limit/i then '사용량 또는 요청 한도 도달'
        else '검토 응답 확인 불가' end
  end
  why||='화면 표본 확인 불가' if i.dig('visual_review','state')=='unavailable'
  why||='검토 결과 기록 없음' if count.zero?
  [where,count>0 ? "수정 의견 #{count}건" : nil,why].compact.join(' · ')
end

def outcome_summary(s)
  return {} unless s['finished']
  i=s['info']
  v=i['verification'].to_s
  text=case ExecutionPolicy.verification_state(v)
       when 'passed' then v.sub(/\Apassed:\s*/,'')
       when 'failed' then '검증 실패'
       when 'blocked' then '검증 환경 확인 필요'
       else
         '자동 테스트 미실행' unless s['kind']=='agent'
       end
  issue=if i['retained_cycle']
          "#{i['retained_cycle']}차 통과본을 보존했습니다. 해당 회차의 파일을 제공합니다."
        elsif i['stop_reason'] && i['stop_reason']!='최종 판단 통과'
          i['stop_reason']
        elsif i['independent_review']==false && s['kind']!='agent'
          '독립 검토 미완료'
        end
  {check:text && clean_note(text,200),issue:issue}.compact
end

# Only fixed unittest discovery in a disposable AgentShell workspace. No package installs.
def verify_python(s)
  files=s['files']
  tests=files.keys.grep(%r{\A(?:tests/)?test_[a-zA-Z0-9_]+\.py\z})
  return false if tests.empty? || s['source_index']
  return false unless tests.all?{|p|safe_path?(p)}
  info=s['info']
  locked=s.fetch('original',{}).select{|p,_|tests.include?(p)}
  if locked.any?{|p,data|data!=files[p]}
    info['verification']='failed: existing test modified'
    s['failure_evidence']=[{'command'=>'unittest','excerpt'=>'Restore baseline tests and fix the implementation.'}]
    return true
  end
  Dir.mktmpdir('check-',File.join(BASE,'runs')) do |dir|
    work=File.join(dir,'work')
    Dir.mkdir(work,0700)
    files.each do |p,data|
      next unless p.end_with?('.py') && safe_path?(p)
      target=File.join(work,p)
      FileUtils.mkdir_p(File.dirname(target))
      File.write(target,data)
    end
    count=0
    %w[. tests].each do |folder|
      next unless tests.any?{|p|File.dirname(p)==folder}
      cmd="python -B -m unittest discover -s #{folder} -p 'test_*.py'"
      result=AgentShell.run(work,cmd)
      code=result['exit']
      output=result['output'].to_s
      total=output[/^Ran (\d+) tests? in /,1].to_i
      skipped=output[/^OK \(.*skipped=(\d+)/,1].to_i
      count+=total-skipped
      if code==125 || (code==0 && (total<=skipped || !output.match?(/^OK(?: |$)/)))
        info['verification']='not run: no confirmed unittest results'
        return true
      end
      next if code==0
      info['verification']="failed: unittest #{folder} exit #{code}"
      path=File.join(dir,'log')
      File.write(path,output)
      s['failure_evidence']=[{'command'=>cmd,'exit'=>code,'excerpt'=>failure_excerpt(path)}]
      return true
    end
    info['verification']="passed: Python unittest #{count}건 통과 · 격리 실행"
  end
  true
end
