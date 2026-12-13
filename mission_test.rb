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
