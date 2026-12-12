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
  s['last_pass']=JSON.parse(JSON.generate(s.slice('files','rendered','verification_log','platform_images','baseline_images','visual_samples','screen_hashes').merge(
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

def outcome_summary(s)
  return {} unless s['finished']
  i=s['info']
  v=i['verification'].to_s
  text=case ExecutionPolicy.verification_state(v)
       when 'passed' then v.sub(/\Apassed:\s*/,'')
       when 'failed' then '검증 실패'
       when 'blocked' then '검증 환경 확인 필요'
       else
         return {} if s['kind']=='agent' && s['steps'].to_a.empty?
         s['kind']=='agent' ? '도구 실행 기록만 확인 · 별도 테스트 미실행' : '자동 테스트 미실행'
       end
  issue=if i['retained_cycle']
          "#{i['retained_cycle']}차 통과본을 보존했습니다. 해당 회차의 파일을 제공합니다."
        elsif i['stop_reason'] && i['stop_reason']!='최종 판단 통과'
          i['stop_reason']
        elsif i['independent_review']==false
          '독립 검토 미완료'
        end
  {check:clean_note(text,200),issue:issue}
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
