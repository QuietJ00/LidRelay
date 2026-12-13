require 'minitest/autorun'
require 'tmpdir'
require 'fileutils'
HOME_FIXTURE=File.realpath(Dir.mktmpdir)
ENV['HOME']=HOME_FIXTURE
FileUtils.mkdir_p(File.join(Dir.home,'.local/bin'))
%w[claude codex agy].each do |tool|
  file=File.join(Dir.home,'.local/bin',tool)
  File.write(file,"#!/bin/sh\nexit 1\n")
  File.chmod(0700,file)
end
require_relative 'lidrelay'
require_relative 'toolchain'
Minitest.after_run {FileUtils.remove_entry_secure(HOME_FIXTURE)}

def provider_answer(_,_,_,tag,*)
  {'summary'=>"Different proposal #{tag}"}
end

class MissionTest < Minitest::Test
  ID='dev-20260101-000000-abcdef'
  def setup
    @job=File.join(BASE,'runs',ID)
    FileUtils.mkdir_p(@job)
    @info={'run_id'=>ID,'verification'=>'passed: tests','independent_review'=>true,'stages'=>[]}
    @state={'kind'=>'run','next'=>0,'turn_text'=>'Make a counter','profile'=>'deep',
      'model_policy'=>MODEL_PROFILES['deep'],'info'=>@info,'files'=>{'a.swift'=>'func count() {}'}}
    Mission.configure(@state,{'goals'=>['Count'],'calls'=>8})
  end
  def test_evidence
    good={'goalEvidence'=>['func count()'],'action'=>'accept'}
    assert_equal 'accept',Mission.verdict(@state,good)['action']
    assert_equal 'revise',Mission.verdict(@state,good.merge('goalEvidence'=>['invention']))['action']
    @info['platform_checks']=[{'status'=>'skipped'}]
    assert_equal 'needs_user',Mission.verdict(@state,good)['action']
    @info['platform_checks']=[]
    @info['independent_review']=false
    assert_equal 'revise',Mission.verdict(@state,good)['action']
    assert_nil Mission.report(@state)['items'][0]['evidence']
    assert_raises(ArgumentError){Mission.configure(@state,{'goals'=>['']})}
  end
  def test_command_discovery_never_executes_or_installs_discovered_names
    Dir.mktmpdir do |dir|
      marker=File.join(dir,'ran')
      %w[fresh-command node claude .hidden].each do |name|
        path=File.join(dir,name)
        File.write(path,"#!/bin/sh\ntouch '#{marker}'\n")
        File.chmod(0700,path)
      end
      File.write(File.join(dir,'plain'),'text')
      Dir.mkdir(File.join(dir,'folder'))
      File.symlink('missing',File.join(dir,'broken'))
      assert_equal [['fresh-command'],[]],Toolchain.discover([dir,dir])
      refute File.exist?(marker)
      assert_raises(ArgumentError){ Toolchain.api('install'=>'fresh-command','confirm'=>'fresh-command') }
      File.unlink(File.join(dir,'fresh-command'))
      assert_equal [[],[]],Toolchain.discover([dir])
    end
  end

  def test_unverified_tool_output
    @state['kind']='agent'
    @state['steps']=[{'result'=>{'exit'=>0,'output'=>'func count()'}}]
    assert_equal ['Count'],Mission.evaluate(@state,{'goalEvidence'=>['func count()']})
  end
  def test_debate_and_limits
    @state['mission']['debate']=true
    2.times { assert_includes Mission.context(@state,@job),'critique-' }
    assert_equal 6,Mission.report(@state)['used']
    @state['next']=2
    refute_includes Mission.context(@state,@job),'critique-'
    2.times{Mission.charge(@state,@job)}
    assert_raises(Mission::Limit){Mission.charge(@state,@job)}
    @state['mission']['used']=0
    @state['mission']['deadline']=Time.now.to_i-1
    assert_raises(Mission::Limit){Mission.check(@state)}
  end
  def test_search_and_branch_isolation
    db={'runs'=>{ID=>ID},'threads'=>{ID=>{'folder'=>'','title'=>'Test'}},'folders'=>{}}
    write_checkpoint(@job,@state)
    assert_equal 'a.swift',Discovery.search(db,'COUNT()').first[:kind]
    db['threads'][ID]['trashed_at']='now'
    assert_empty Discovery.search(db,'counter')
    other='dev-20260101-000001-abcdef'
    @state['info']['run_id']=other
    @state['forked_from']=ID
    assert_equal other,register_thread(db,@state)
    assert_equal ID,db['runs'][ID]
    assert_raises(ArgumentError){Toolchain.api('install'=>'../unknown','confirm'=>'../unknown')}
  end
end

class ToolchainTest < Minitest::Test
  def setup
    FileUtils.mkdir_p(BASE)
  end

  def test_model_can_only_propose_tokens
    info={}
    response={'tool_requests'=>['openjdk@21','gradle','../foo',';sh','--help',{},'gradle']}
    ToolRequests.record(info,response)
    assert_equal %w[openjdk@21 gradle],info['requested_tools']
    assert_empty response
    assert_empty ToolRequests.clean('curl')
    assert_equal 8,ToolRequests.clean(('a'..'z').to_a).length
  end

  def test_project_detection
    files={'android/AndroidManifest.xml'=>'','build.gradle'=>'','package.json'=>'','pnpm-lock.yaml'=>''}
    tools=Toolchain.recommendations('files'=>files)
    %w[node pnpm openjdk gradle adb android-commandlinetools].each{|name|assert_includes tools,name}
    refute_includes Toolchain.recommendations('files'=>files.merge('gradlew'=>'')),'gradle'
    refute_includes tools,'maven'
  end

  def test_only_specific_confirmed_packages
    req={'action'=>'toolchain','install'=>'formula:tree','operation'=>'install','confirm'=>'install:formula:tree'}
    assert_raises(ArgumentError){PackageCatalog.apply('brew',req.merge('confirm'=>'tree'))}
    assert_raises(ArgumentError){PackageCatalog.apply('brew',req.merge('other'=>'yes'))}
    %w[../tap -h foo/bar x;sh].each do |name|
      assert_raises(ArgumentError){PackageCatalog.apply('brew',req.merge('install'=>"formula:#{name}",'confirm'=>"install:formula:#{name}"))}
    end
    PackageCatalog.stub(:names,[]) do
      assert_raises(RuntimeError){PackageCatalog.apply('brew',req)}
    end
  end

  def test_reject_foreign_origin
    PackageCatalog.stub(:command,'{"formulae":[{"tap":"third/party","full_name":"tree"}]}') do
      assert_raises(RuntimeError){PackageCatalog.verify_origin('brew','formula','tree')}
    end
  end

  def test_inventory_and_verified_upgrade
    version='1.0'
    dependents='consumer'
    mock=lambda do |brew,op,*args|
      case op
      when 'uses' then dependents
      when 'formulae' then "tree\n"
      when 'casks' then "sample-app\n"
      when 'info' then '{"formulae":[{"tap":"homebrew/core","full_name":"tree"}]}'
      when 'list'
        next "third/party/other\n" if args.first=='--full-name'
        args.last=='--formula' ? "tree #{version}\n" : ''
      when 'outdated' then '{"formulae":[{"name":"tree","current_version":"2.0"},{"name":"other","current_version":"1.0"}],"casks":[]}'
      when 'upgrade'
        assert_equal %w[--force-bottle --formula homebrew/core/tree],args
        version='2.0'
      else flunk op
      end
    end
    BottleTrust.stub(:check!,{'tree'=>'2.0'}) do
      PackageCatalog.stub(:command,mock) do
        list=PackageCatalog.list('brew')
        assert_equal '1.0',list[:versions]['formula:tree']
        assert_equal '2.0',list[:upgrades]['formula:tree']
        refute list[:upgrades].key?('formula:other')
        assert_equal ['sample-app'],list[:casks]
        req={'action'=>'toolchain','install'=>'formula:tree','operation'=>'upgrade','confirm'=>'upgrade:formula:tree'}
        install=req.merge('operation'=>'install','confirm'=>'install:formula:tree')
        assert_raises(RuntimeError){PackageCatalog.apply('brew',req)}
        assert_equal '1.0',version
        assert_raises(RuntimeError){PackageCatalog.apply('brew',install,{'tree'=>'2.0'})}
        assert_equal '1.0',version
        dependents=''
        needed=assert_raises(PackageCatalog::UpgradeNeeded){PackageCatalog.apply('brew',install)}
        assert_equal '1.0',version
        assert_equal({'tree'=>'2.0'},needed.versions)
        assert_equal({verified:{'tree'=>'2.0'}},PackageCatalog.apply('brew',install,needed.versions))
        assert_equal '2.0',version
        assert_raises(RuntimeError){PackageCatalog.apply('brew',req)}
      end
    end
  end
end

class InstallResumeTest < Minitest::Test
  def setup
    @id='dev-20260101-000000-123456'
    @job=File.join(BASE,'runs',@id)
    FileUtils.mkdir_p(@job)
    @s={'version'=>1,'kind'=>'agent','steps'=>[{'command'=>'saved'}],'info'=>{'run_id'=>@id}}
    RunPermission.set(@s,'turbo')
    ToolInstall.request(@s,['formula:hello'])
    @nonce=@s['pending']['nonce']
    write_checkpoint(@job,@s)
  end

  def approve
    Host.stub(:launch,true){agent_decision(@id,@nonce,'allow')}
    snapshot(@id)
  end

  def test_forged_turbo_grant_cannot_install
    pending=@s.delete('pending')
    @s['authorized']=pending['action']
    @s['authorized_digest']=pending['digest']
    refute ToolInstall.resume(@s,@job)
    assert_equal 'needs_user',snapshot(@id)['info']['status']
  end

  def test_approval_is_once_and_scoped
    assert_raises(RuntimeError){agent_decision(@id,@nonce,'allow','turbo')}
    assert_raises(RuntimeError){agent_decision(@id,'invalid','allow')}
    state=approve
    assert_raises(RuntimeError){approve}
    state['authorized']['packages']=['formula:other']
    refute ToolInstall.resume(state,@job)
    assert_equal 'needs_user',snapshot(@id)['info']['status']
    assert_nil snapshot(@id)['authorized']
  end

  def test_untrusted_download_does_not_install
    PackageCatalog.stub(:names,['hello']) do
      PackageCatalog.stub(:external,[]) do
        PackageCatalog.stub(:verify_origin,true) do
          PackageCatalog.stub(:installed,{}) do
            BottleTrust.stub(:check!,lambda{|*|raise 'verification failed'}) do
              PackageCatalog.stub(:command,lambda{|*|flunk 'install called'}) do
                state=approve
                Toolchain.stub(:brew_path,'brew'){refute ToolInstall.resume(state,@job)}
                assert_equal 'awaiting_action',state['info']['status']
                refute_equal @nonce,state['pending']['nonce']
                assert_nil state['authorized']
              end
            end
          end
        end
      end
    end
  end

  def test_reject_and_launch_failure
    Host.stub(:launch,false){assert_raises(RuntimeError){agent_decision(@id,@nonce,'allow')}}
    pending=snapshot(@id)['pending']
    refute_equal @nonce,pending['nonce']
    agent_decision(@id,pending['nonce'],'deny')
    assert_equal 'agent_denied',snapshot(@id)['info']['status']
  end

  def test_development_checkpoint
    @s.merge!('kind'=>'run','next'=>1)
    write_checkpoint(@job,@s)
    state=approve
    PackageCatalog.stub(:apply,{verified:{'hello'=>'1.0'}}) do
      PackageCatalog.stub(:installed,{'formula:hello'=>'1.0'}) do
        ToolInstall.stub(:roots,{'hello'=>'/opt/homebrew/Cellar/hello/1.0'}){assert ToolInstall.resume(state,@job)}
      end
    end
    assert_equal 1,snapshot(@id)['next']
    assert_equal @s['steps'],snapshot(@id)['steps']
    assert_nil state['authorized']
  end
end

class InstallResumeTest
  def agent_next(s,*)
    s['required_packages']=['hello']
    {'tool'=>'blocked','summary'=>'Need hello'}
  end

  def test_pause_does_not_finish
    @s.delete('pending')
    @s['info'].merge!('stages'=>[],'max_cycles'=>8)
    Toolchain.stub(:brew_path,'brew') do
      PackageCatalog.stub(:names,['hello']){run_agent(@s,@job,nil)}
    end
    state=snapshot(@id)
    assert_equal 'awaiting_action',state['info']['status']
    refute state['finished']
    assert_nil state['info']['finished_utc']
    assert_equal 1,state['steps'].size
  end

  def test_missing_brew
    @s.delete('pending')
    @s['required_packages']=['hello']
    Toolchain.stub(:brew_path,nil){assert ToolInstall.prepare(@s)}
    assert_equal 'needs_user',@s['info']['status']
    assert_nil @s['pending']
  end
end

class InstallResumeTest
  def test_interrupted_install_consumes_grant_before_side_effects
    state=approve
    saved=nil
    PackageCatalog.stub(:apply,lambda{|*|saved=snapshot(@id);raise 'interrupted'}) do
      refute ToolInstall.resume(state,@job)
    end
    assert_nil saved['authorized']
    assert_nil saved['install_grant']
    assert_equal ['formula:hello'],saved['installing_items']
    refute ToolInstall.resume(saved,@job)
    assert_equal 'awaiting_action',saved['info']['status']
    refute_equal @nonce,saved['pending']['nonce']
  end

  def test_unknown_suggestion_does_not_end_coding_run
    state={'kind'=>'run','info'=>{},'required_packages'=>['unknown-tool']}
    Toolchain.stub(:brew_path,'brew') do
      PackageCatalog.stub(:names,[]) do
        PackageCatalog.stub(:command,'{"formulae":[]}'){refute ToolInstall.prepare(state)}
      end
    end
    refute state['finished']
  end
end
