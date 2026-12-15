require 'minitest/autorun'
require 'tmpdir'
require 'fileutils'
require 'open3'
HOME_FIXTURE=File.realpath(Dir.mktmpdir)
ENV['HOME']=HOME_FIXTURE
FileUtils.mkdir_p(File.join(Dir.home,'.local/bin'))
%w[claude codex agy].each do |name|
  path=File.join(Dir.home,'.local/bin',name)
  File.write(path,"#!/bin/sh\necho '{\"summary\":\"checked\"}'\n")
  File.chmod(0700,path)
end
require_relative 'lidrelay'
Minitest.after_run {FileUtils.remove_entry_secure(HOME_FIXTURE)}

class CapabilitiesTest < Minitest::Test
  def setup
    FileUtils.rm_rf(BASE)
    FileUtils.mkdir_p(BASE)
    File.write(File.join(BASE,'projects.json'),JSON.generate(folders:{'abc'=>{name:'Project'}},threads:{},runs:{}))
    @state={'profile'=>'balanced','info'=>{'run_id'=>'fixture'},'task'=>'/team /fixture analyse'}
    @guide="---\nname: fixture\ndescription: Fixture guide\n---\nExample."
  end

  def api(action,params)
    Capabilities.api({'revision'=>Capabilities.api({})[:revision],'action'=>action}.merge(params))
  end

  def test_scope_and_integrity
    original=Capabilities.api({})[:revision]
    item=api('import','body'=>@guide)[:skills].first
    refute item.key?('path')
    assert_raises(Capabilities::Error) { Capabilities.api('action'=>'import','revision'=>original,'body'=>@guide) }
    api('save','scope'=>'abc','policy'=>Capabilities.defaults.merge('enabled'=>[item['id']]))
    assert_empty Capabilities.skills(@state,'CLAUDE',{})
    s=@state.merge('folder_id'=>'abc','info'=>{'run_id'=>'new'})
    row={}
    assert_includes Capabilities.skills(s,'CLAUDE',row),'Example.'
    assert_equal ['fixture'],row['skills']
    assert_empty Capabilities.skills(s,'CODEX',{},10)
    assert_includes Capabilities.skills(s.merge('task'=>'fixture'),'CODEX',{}),'Example.'
    api('import','body'=>@guide+' changed')
    assert_empty Capabilities.skills(s,'CLAUDE',{})
    api('save','scope'=>'abc','policy'=>nil)
    assert_empty Capabilities.api({})[:policies]
    assert_raises(Capabilities::Error) {api('import','body'=>"---\nname: ../foo\n---\n")}
  end

  def test_plugin_catalog_and_provider_specific_selection
    plugins=%w[.claude/plugins/synced/account/package/skills .codex/plugins/cache/store/package/1.2/skills .codex/plugins/cache/store/package/1.10/skills]
    paths=plugins.map{|root|File.join(Dir.home,root,'fixture','SKILL.md')}
    paths.each{|path|FileUtils.mkdir_p(File.dirname(path));File.write(path,@guide)}
    items=Capabilities.api({})[:skills]
    assert_equal %w[CLAUDE CODEX],items.map{|item|item['provider']}.sort
    assert_includes Capabilities.inventory.map{|x|x['path']},paths.last
    api('save','scope'=>'','policy'=>Capabilities.defaults.merge('enabled'=>items.map{|x|x['id']}))
    scoped=@state.merge('task'=>'/codex:fixture review','info'=>{'run_id'=>'plugin-fixture'})
    assert_empty Capabilities.skills(scoped,'CLAUDE',{})
    assert_includes Capabilities.skills(scoped,'CODEX',{}),'Example.'
    assert_includes Capabilities.skills(scoped.merge('task'=>'/fixture'),'CLAUDE',{}),'Example.'
  ensure
    paths.to_a.each{|path|FileUtils.rm_f(path)}
  end

  def team_state(task='검토해줘')
    api('save','scope'=>'','policy'=>Capabilities.defaults.merge('team'=>'auto')) if Capabilities.read.empty?
    @state.merge('task'=>task,'profile'=>'deep','kind'=>'agent','next'=>1,'quota'=>{},
      'files'=>{},'model_policy'=>ModelSettings.defaults['deep'])
  end

  def dispatch(s,plan,images=[])
    calls=Queue.new
    mock=lambda do |_,_,provider,phase,prompt,paths=[]|
      calls << [provider,phase,prompt,paths]
      next plan if phase==0
      block_given? ? yield(provider) : {'summary'=>"checked #{provider}",'inspected_images'=>paths.size}
    end
    order=Delegation.stub(:ask,mock){Delegation.prepare(s,BASE,%w[CODEX CLAUDE ANTIGRAVITY],1,images)}
    [order,Array.new(calls.size){calls.pop}]
  end

  def test_parallel_candidate_isolation
    s=team_state('Implement the code in parallel')
    s['files']={'a.rb'=>'old','b.rb'=>'keep','secret.rb'=>'private'}
    plan={'lead'=>'CLAUDE','assignments'=>%w[CODEX ANTIGRAVITY].map{|key|{'provider'=>key,'question'=>key,'paths'=>['a.rb','secret.rb','../x']}}}
    dispatch(s,plan){|key|{'summary'=>'ok','edits'=>[{'path'=>'a.rb','old'=>'old','new'=>key},{'path'=>'b.rb','old'=>'keep','new'=>'oops'}]}}
    assert_equal({'candidates'=>{},'conflicts'=>['a.rb']},s.dig('collaboration','workspace'))
    assert_equal 'old',s['files']['a.rb']
    assert_equal 'keep',s['files']['b.rb']
    assert_includes Delegation.advice(s),'conflicts'
    assert_empty ParallelWorkspace.edits({'workspace'=>{'a'=>'abcabc'}},{'edits'=>[{'path'=>'a','old'=>'abc','new'=>'bad'}]})
    assert_equal({'a'=>'new'},ParallelWorkspace.edits({'workspace'=>{'a'=>'abc'}},{'edits'=>[{'path'=>'a','old'=>'abc','new'=>'new'}]}))
  end

  def test_short_deck_and_restart
    s=team_state
    raw=JSON.generate('items'=>[{'id'=>'R1','name'=>'sample.pptx','text'=>'slide text'}],'images'=>[{},{}])
    FileUtils.mkdir_p(File.join(BASE,'refs'))
    File.write(File.join(BASE,'refs','manifest.json'),raw)
    s['refs_digest']=Digest::SHA256.hexdigest(raw)
    plan={'lead'=>'CLAUDE','assignments'=>[
      {'provider'=>'CLAUDE','question'=>'claims'}, {'provider'=>'ANTIGRAVITY','question'=>'numbers'},
      {'provider'=>'CODEX','question'=>'duplicate'}, {'provider'=>'OTHER','question'=>'unavailable'}]}
    order,calls=dispatch(s,plan,['slide.jpg'])
    assert_equal 'CLAUDE',order.first
    assert_equal ['CODEX'],calls.select{|c|c.last.any?}.map(&:first)
    assert s.dig('collaboration','visual_evidence')
    assert calls.all?{|_,_,prompt|prompt.include?('slide text')}
    restored=JSON.parse(File.read(File.join(BASE,'checkpoint.json')))
    assert_empty dispatch(restored,plan,['slide.jpg']).last
    assert_includes Delegation.advice(restored),'checked CODEX'
    assert_includes Delegation.advice(restored),'checked ANTIGRAVITY'
    assert_empty Delegation.advice(restored.merge('kind'=>'run','next'=>2))
    restored['info']['run_id']='next'
    assert_empty Delegation.advice(restored)
    assert_equal 1,dispatch(restored,{'lead'=>'CODEX'}).last.size
  end

  def test_quota_and_missing_visuals
    s=team_state
    order,calls=dispatch(s,{'lead'=>'CLAUDE'},['x.jpg']){|_|QuotaReached.new('limit')}
    assert_equal %w[CLAUDE ANTIGRAVITY],order
    assert_equal 2,calls.size
    refute s.dig('collaboration','visual_evidence')
    assert_equal 'limit',s['quota']['CODEX']
    s=team_state
    order,calls=dispatch(s,QuotaReached.new('limit'))
    refute_includes order,calls.first.first
    assert_equal 'fallback',s.dig('collaboration','status')
  end

  def test_independent_team_inheritance
    team_state
    orig=Capabilities.api({})[:revision]
    api('teams','changes'=>{'abc'=>'off'})
    assert_raises(Capabilities::Error){api('save','scope'=>'abc','policy'=>Capabilities.defaults)}
    assert_raises(Capabilities::Error){api('teams','revision'=>orig,'changes'=>{''=>'off'})}
    assert_raises(Capabilities::Error){api('teams','changes'=>{'bad'=>'auto'})}
    api('save','skillsOnly'=>true,'scope'=>'abc','policy'=>Capabilities.defaults.merge('automatic'=>false))
    assert_equal 'off',Capabilities.policy(@state.merge('folder_id'=>'abc'))['team']
    api('teams','changes'=>{'abc'=>'inherit'})
    val=Capabilities.policy(@state.merge('folder_id'=>'abc'))
    assert_equal 'auto',val['team']
    refute val['automatic']
  end

  def test_unsaved_settings_do_not_dispatch
    s=@state.merge('task'=>'검토해줘','model_policy'=>ModelSettings.defaults['balanced'])
    assert_equal 'manual',Capabilities.policy(s)['team']
    assert_empty dispatch(s,{}).last
  end

  def test_policy_and_fallback
    s=team_state('a'*500)
    order,calls=dispatch(s,{'lead'=>'CLAUDE','assignments'=>[]})
    assert_equal 'CLAUDE',order.first
    assert_equal 1,calls.size
    assert_empty Delegation.advice(s)
    assert_empty dispatch(team_state.merge('profile'=>'economy'),{}).last
    assert_empty dispatch(team_state.merge('mission'=>{}),{}).last
    assert_empty dispatch(team_state.merge('quota'=>{'CLAUDE'=>'quota','CODEX'=>'quota'}),{}).last
    broken=team_state
    assert_equal 'CODEX',dispatch(broken,nil).first.first
    assert_equal 'fallback',broken['collaboration']['status']
    api('save','scope'=>'','policy'=>Capabilities.defaults.merge('team'=>'manual'))
    assert_empty dispatch(team_state,{}).last
    assert_equal 2,dispatch(team_state('/team test'),{'lead'=>'CODEX'}).last.size
    api('save','scope'=>'','policy'=>Capabilities.defaults.merge('team'=>'off'))
    assert_empty dispatch(team_state('/team test'),{}).last
  end

  def test_pin_retry_and_bounded_parallelism
    s=team_state
    s['model_policy']['providers'][1]='CLAUDE'
    plan={'lead'=>'ANTIGRAVITY','assignments'=>[{'provider'=>'CODEX','question'=>'compare'}]}
    order,calls=dispatch(s,plan){|key| {'summary'=>'recovered'} unless key=='CODEX'}
    assert_equal 'CLAUDE',order.first
    assert_equal 3,calls.size
    assert_includes Delegation.advice(s),'recovered'
    s=team_state.merge('profile'=>'balanced')
    order,calls=dispatch(s,plan){nil}
    assert_equal 2,calls.size
    assert_equal 'partial',s['collaboration']['status']
    assert_empty Delegation.advice(s)
  end

  def test_browser_binding
    bin=File.join(BASE,'browser-runtime/bin')
    FileUtils.mkdir_p(bin)
    File.symlink('/usr/bin/true',File.join(bin,'python'))
    api('save','scope'=>'','policy'=>Capabilities.defaults.merge('browser'=>true))
    File.write(File.join(BASE,'test.html'),'ok')
    request={'tool'=>'browser','file'=>'test.html','steps'=>[{'click'=>'button'}]}
    action=AgentExtensions.pending(@state,request,BASE)['action']
    assert_equal action,AgentExtensions.canonical(@state,action,BASE)
    File.write(File.join(BASE,'test.html'),'changed')
    refute_equal action,AgentExtensions.canonical(@state,action,BASE)
    assert_raises(ArgumentError) {AgentExtensions.canonical(@state,request.merge('file'=>'../test.html'),BASE)}
    assert_raises(ArgumentError) {AgentExtensions.canonical(@state,request.merge('steps'=>[{'eval'=>'bad'}]),BASE)}
  end

  def test_extension_failures_are_isolated
    File.write(File.join(BASE,'capabilities.json'),'{')
    assert_equal 'off',Capabilities.policy(@state)['team']
    assert @state['capability_warning']
    assert_empty AgentExtensions.instructions(@state)
    req={'tool'=>'mcp','server'=>'missing','name'=>'tools/list','arguments'=>{}}
    assert_raises(ArgumentError) {AgentExtensions.pending(@state,req,BASE)}
    assert AgentExtensions.call(@state,req,BASE,BASE)['not_started']
  end

  def test_connector
    script=File.join(BASE,'fixture.py')
    File.write(script,<<~PY)
      import sys,json
      for line in sys.stdin:
          req=json.loads(line)
          if "id" not in req: continue
          r={"protocolVersion":"2025-03-26"} if req["id"]==1 else {"content":[{"type":"text","text":"ok"}],"tools":[{"name":"read"},{"name":"extra"}]}
          print(json.dumps({"id":req["id"],"result":r,"jsonrpc":"2.0"}),flush=True)
    PY
    path=File.join(BASE,'mcp-servers.json')
    config={'command'=>'/usr/bin/python3','args'=>[script],'tools'=>['read']}
    File.write(path,JSON.generate(mcpServers:{fixture:config}))
    File.chmod(0600,path)
    id=Capabilities.api({})[:servers].first['id']
    api('save','scope'=>'','policy'=>Capabilities.defaults.merge('servers'=>[id]))
    FileUtils.cp('extension_tools.py',BASE)
    req={'tool'=>'mcp','server'=>'fixture','name'=>'read','arguments'=>{}}
    assert_raises(ArgumentError){AgentExtensions.pending(@state,req.merge('name'=>'extra'),BASE)}
    %w[read tools/list].each do |name|
      action=AgentExtensions.pending(@state,req.merge('name'=>name),BASE)['action']
      refute RunPermission.automatic?(@state,action)
      file=File.join(BASE,'request.json')
      File.write(file,JSON.generate(action))
      out,err,status=Open3.capture3('/usr/bin/python3','-I','-B',File.join(BASE,'extension_tools.py'),file)
      assert status.success?,err
      assert_includes out,name=='read' ? 'ok' : 'read'
      refute_includes out,'extra'
    end
    File.write(script,"raise SystemExit(1)\n")
    _,msg,status=Open3.capture3('/usr/bin/python3','-I','-B',File.join(BASE,'extension_tools.py'),File.join(BASE,'request.json'))
    assert_equal 78,status.exitstatus,msg
    File.chmod(0644,path)
    assert_empty AgentExtensions.available(@state)
  end
end

class CapabilitiesTest
  def adaptive_policy(profile)
    policy=ModelSettings.defaults.fetch(profile)
    policy['CLAUDE'][1]=%w[opus high]
    policy['CLAUDE'][2]=%w[opus high]
    policy['CODEX'][1]=%w[gpt-6-astra high]
    policy['ANTIGRAVITY'][1]=%w[gemini-4-carbon-medium medium]
    ModelCatalog.adaptive(policy,{'CODEX'=>{'gpt-6-luna'=>['low'],'gpt-6-sol'=>['medium']},
      'ANTIGRAVITY'=>{'gemini-4-hydrogen-low'=>['low'],'gemini-4-neon-medium'=>['medium']}})
  end

  def test_adaptive_levels_and_review_floor
    ModelSettings::PROFILES.each do |profile|
      policy=adaptive_policy(profile)
      s=team_state('맞춤법 고쳐줘').merge('profile'=>profile,'model_policy'=>policy)
      assert_empty dispatch(s,{}).last
      assert_equal 'light',Delegation.workload(s,1)
      assert_equal %w[haiku low],Delegation.spec(s,'CLAUDE',1,'light')
      assert_equal %w[gpt-6-luna low],Delegation.spec(s,'CODEX',1,'light')
      assert_equal %w[gemini-4-neon-medium medium],Delegation.spec(s,'ANTIGRAVITY',1,'normal')
      assert_equal %w[opus high],Delegation.spec(s,'CLAUDE',2,'light')
      assert_equal 'full',Delegation.workload(s,3)
      s['steps']=[{'next_load'=>'normal'}]
      assert_equal 'normal',Delegation.workload(s,1)
      s['repair']=['failed']
      assert_equal 'full',Delegation.workload(s,1)
    end
    p=ModelSettings.defaults['economy']
    p['CODEX'][1]=%w[custom low]
    assert_equal [%w[custom low]]*2,ModelCatalog.adaptive(p,{})['tiers']['CODEX']
  end

  def test_distinct_planner_assignments
    s=team_state.merge('model_policy'=>adaptive_policy('deep'))
    dispatch(s,{'lead'=>'CLAUDE','load'=>'normal','assignments'=>[
      {'provider'=>'CODEX','load'=>'light','question'=>'list'},
      {'provider'=>'ANTIGRAVITY','load'=>'arbitrary','question'=>'verify'}]})
    assert_equal 'normal',Delegation.workload(s,1)
    assert_equal %w[gpt-6-luna low],s.dig('collaboration','specs','CODEX')
    assert_equal %w[gemini-4-carbon-medium medium],s.dig('collaboration','specs','ANTIGRAVITY')
  end

  def test_legacy_review_is_preserved_without_pins
    p=ModelSettings.defaults['deep']
    p.delete('providers')
    p['CLAUDE']=[%w[sonnet low],%w[sonnet medium],%w[opus high],%w[opus max]]
    resolved=ModelCatalog.adaptive(p,{})
    assert_equal Array.new(4,'AUTO'),resolved['providers']
    assert_equal [%w[opus high],%w[opus max]],resolved['CLAUDE'].last(2)
  end

  def test_promote_before_tool_execution
    ModelSettings::PROFILES.each do |profile|
      s=team_state.merge('model_policy'=>adaptive_policy(profile),'profile'=>profile)
      setup_agent(s,'번역 요청')
      calls=[]
      mock=lambda do |key,prompt,job,tag,spec,images|
        calls<<spec
        if calls.length==1
          next {'tool'=>'github','method'=>'POST'} if profile=='economy'
          next {'tool'=>'shell','command'=>'echo unchecked'} if profile=='balanced'
          next {'escalate'=>true}
        end
        {'tool'=>'shell','command'=>'echo test','summary'=>'ok'}
      end
      row={}
      result=stub(:provider_answer,mock) do
        guarded_answer(s,row,'CLAUDE','test',BASE,'sample',%w[haiku low],[])
      end
      assert_equal 'echo test',result['command']
      assert_equal [%w[haiku low],%w[opus high]],calls
      assert_equal 'opus',row['model_requested']
      assert_equal 'full',Delegation.workload(s,1)
    end
  end

  def test_adaptive_specialist_windows
    slow=Delegation::Budget.for('deep',1,'full',%w[gemini-4-carbon-medium medium],35000,0)
    quick=Delegation::Budget.for('balanced',1,'light',%w[haiku low],100,0)
    assert_equal 330,slow.initial
    assert_equal 480,slow.maximum
    assert_operator quick.initial,:<,slow.initial
    assert_operator Delegation::Budget.for('balanced',1,'light',%w[haiku low],100,5).initial,:>,quick.initial
    assert_operator Delegation::Budget.for('deep',0,'full',%w[opus high],35000,0).maximum,:<,slow.maximum
  end

  def test_only_fresh_output_extends_deadline_and_never_past_cap
    path=File.join(BASE,'progress')
    budget=Delegation::Budget.new(10,30)
    [false,true].each do |progress|
      File.write(path,'init')
      now=0
      budget.stub(:sleep,lambda{|_| now+=1; File.open(path,'a'){|f|f.write('x')} if progress}) do
        Process.stub(:clock_gettime,lambda{|_| now}) do
          Process.stub(:wait2,nil) do
            begin
              budget.wait(0,path,600)
              flunk 'deadline was not enforced'
            rescue Timeout::Error
              # Assert after restoring the monotonic clock.
            end
          end
        end
      end
      assert_equal(progress ? 30 : 10,now)
    end
  end

  def test_expired_deadline_precedes_late_process_exit
    budget=Delegation::Budget.new(1,1)
    now=0
    polls=0
    # The leader exits between deadline and next scheduled poll.
    budget.stub(:sleep,lambda{|_| now=1.1}) do
      Process.stub(:clock_gettime,lambda{|_| now}) do
        Process.stub(:wait2,lambda{|*_| polls+=1; now>1 ? [123,:late] : nil}) do
          assert_raises(Timeout::Error){budget.wait(123,File.join(BASE,'late'),1)}
        end
      end
    end
    assert_equal 1,polls
  end

  def test_stalled_process_is_reaped
    budget=Delegation::Budget.new(0.2,1)
    script=%q{echo $$ > parent; (trap '' TERM; exec sleep 30) & echo $! > child; wait}
    e=assert_raises(RuntimeError){capture(['/bin/sh','-c',script],BASE,10,'team-test',BASE,{},budget)}
    assert_match(/timed out/,e.message)
    parent=Integer(File.read(File.join(BASE,'parent')))
    child=Integer(File.read(File.join(BASE,'child')))
    assert_raises(Errno::ECHILD){Process.waitpid(parent,Process::WNOHANG)}
    Timeout.timeout(3) do
      loop do
        Process.kill(0,child)
        sleep 0.05
      rescue Errno::ESRCH
        break
      end
    end
  end

  def test_resume_excludes_exhausted_lead
    s=team_state
    dispatch(s,{'lead'=>'CLAUDE'})
    s['quota']['CLAUDE']='limit'
    order,calls=dispatch(s,{})
    refute_includes order,'CLAUDE'
    assert_empty calls
  end

  def test_summary_cannot_substitute_for_unseen_images
    s=team_state
    dispatch(s,{'lead'=>'CLAUDE'},['a.jpg','b.jpg']){|_|{'summary'=>'unavailable','inspected_images'=>0}}
    refute s.dig('collaboration','visual_evidence')
    assert_empty Delegation.advice(s)
  end

  def test_no_escalation_of_light_timeout
    s=team_state.merge('model_policy'=>adaptive_policy('deep'))
    plan={'lead'=>'CLAUDE','assignments'=>[{'provider'=>'ANTIGRAVITY','question'=>'compare','load'=>'light'}]}
    _,calls=dispatch(s,plan,['slide.jpg']){:timeout}
    assert_equal 3,calls.size
    assert_equal 'partial',s.dig('collaboration','status')
  end

  def test_two_failed_specialists_retry_configured_tier_only_once
    s=team_state.merge('model_policy'=>adaptive_policy('deep'))
    plan={'lead'=>'CLAUDE','assignments'=>[{'provider'=>'ANTIGRAVITY','question'=>'compare'}]}
    _,calls=dispatch(s,plan,['slide.jpg']){:timeout}
    attempts=s.dig('collaboration','attempts')
    assert_equal 4,calls.size
    assert_equal 1,calls.count{|c|c.last.any?}
    refute s.dig('collaboration','visual_evidence')
    assert_equal %w[timeout timeout timeout],attempts.map{|a|a['status']}
    assert_equal 'gemini-4-neon-medium',attempts.last['model']
    events=studio_events(s)
    assert_equal 3,events.count{|e|e[:detail].include?('시간 초과')}
    assert events.any?{|e|e[:detail].include?('모델 변경')}
    assert_equal 'partial',s.dig('collaboration','status')
    assert_empty dispatch(s,plan).last
  end

  def test_timeout_reassigned_to_successful_peer
    s=team_state
    plan={'lead'=>'CLAUDE','assignments'=>[{'provider'=>'ANTIGRAVITY','question'=>'compare'}]}
    _,calls=dispatch(s,plan,['slide.jpg']){|key| key=='CODEX' ? {'summary'=>'ok','inspected_images'=>1} : :timeout}
    assert_equal 4,calls.size
    assert_equal 'CODEX',calls.last.first
    assert_empty calls.last.last
    assert_includes calls.last[2],'compare'
    assert_equal 'ANTIGRAVITY',s.dig('collaboration','attempts').last['retry_for']
    events=studio_events(s)
    assert events.any?{|e|e[:detail].include?('Antigravity → Codex') && e[:state]=='ok'}
    assert events.any?{|e|e[:title]=='Antigravity' && e[:detail].include?('시간 초과')}
    assert_equal 'done',s.dig('collaboration','status')
    assert s.dig('collaboration','visual_evidence')
  end
end
