# One worker process owns one locked run. Its specialist threads share the token.
module RunControl
  class Stopped < Interrupt; end
  module_function

  def bind(job,state)
    state['attempt_id']=SecureRandom.hex(16)
    @flag=File.join(job,'stop-'+state['attempt_id'])
  end

  def check
    raise Stopped if @flag && File.exist?(@flag)
  end

  def pause(seconds)
    return sleep(seconds) unless @flag
    deadline=Process.clock_gettime(Process::CLOCK_MONOTONIC)+seconds
    loop do
      check
      left=deadline-Process.clock_gettime(Process::CLOCK_MONOTONIC)
      break if left<=0
      sleep [left,0.4].min
    end
  end

  def interrupt(s)
    s['info'].merge!('status'=>'interrupted','finished_utc'=>utc,'agent_summary'=>'작업을 중지했습니다.')
    s['info'].delete('wake_at')
    s['info']['stages'].each{|r|r['status']='interrupted' if r['status']=='running'}
    s.delete('auto_wait')
    team=s['collaboration']
    team['status']='fallback' if team && %w[planning analyzing].include?(team['status'])
    if s['inflight'] || s['authorized']
      s['finished']=true
      s['info']['status']='needs_user'
      s['info']['agent_summary']=s['inflight'] ? '외부 요청 결과를 확인하세요. 자동으로 다시 보내지 않습니다.' : '승인한 요청을 실행하기 전에 중지했습니다.'
    end
  end

  def resumable?(s)
    !s['finished'] && !s['pending'] && !s['inflight'] && !s['active_command'] &&
      !s['authorized'] && %w[interrupted failed paused_quota].include?(s.dig('info','status'))
  end

  def request(req)
    id=req.fetch('thread')
    token=req.fetch('name')
    s=snapshot(id)
    raise '작업 상태가 변경됐습니다.' unless token.match?(/\A[a-f0-9]{32}\z/) && s['attempt_id']==token
    job=File.join(BASE,'runs',id)
    if req['action']=='stopRun'
      raise '실행 중인 작업이 없습니다.' unless %w[running waiting_reset].include?(s.dig('info','status')) && !s['finished']
      File.open(File.join(job,'stop-'+token),File::CREAT|File::WRONLY|File::NOFOLLOW,0600){}
    else
      raise '중단된 작업 상태를 확인하세요.' unless resumable?(s)
      raise '재개 실패' unless Host.launch('lidrelay.rb','resume',id,'--attempt',token)
    end
    {}
  end
end
