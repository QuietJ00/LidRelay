# Run without a provider account or a network connection.
require 'tmpdir'
require 'json'
require 'open3'
require 'fileutils'
require 'rbconfig'
require 'minitest/autorun'

TEST_HOME = Dir.mktmpdir
ENV['HOME'] = TEST_HOME
FileUtils.mkdir_p(File.join(TEST_HOME,'.local/bin'))
%w[claude codex agy].each do |tool|
  path = File.join(TEST_HOME,'.local/bin',tool)
  File.write(path,"#!/bin/sh\nexit 1\n")
  File.chmod(0700,path)
end
require_relative 'lidrelay'
require_relative 'model_catalog'
require 'stringio'
FileUtils.mkdir_p(BASE)
Minitest.after_run { FileUtils.remove_entry_secure(TEST_HOME) }

class PipelineTest < Minitest::Test
  def setup
    @policy = ModelSettings.defaults['balanced']
    @policy['providers'] = %w[CODEX ANTIGRAVITY CLAUDE CODEX]
    @state = {'model_policy'=>@policy, 'info'=>{'cycle'=>1,'stages'=>[]}, 'history'=>[],
              'task'=>'document', 'files'=>{}, 'original'=>{}, 'next'=>0, 'quota'=>{}, 'kind'=>'run'}
    @calls = []
  end

  def write_checkpoint(*) end
  def reference_context(*) ['',[]] end
  def advance_cycle(*) end
  def guarded_answer(_,row,provider,_,_,_,spec,_)
    @calls << [provider, spec]
    case @state['next']
    when 2 then {'review_ok'=>true,'checks'=>['demo.rb contents inspected'],'remaining'=>[],'files'=>{},'summary'=>'ok'}
    when 3 then {'approve'=>true,'summary'=>'ok'}
    else {'files'=>{'demo.rb'=>provider},'summary'=>'ok'}
    end
  end

  def test_all_four_roles_and_model_values
    @policy['CODEX'][0]=%w[planner high]
    @policy['CODEX'][3]=%w[final low]
    4.times { perform_phase(@state,BASE) }
    assert_equal @policy['providers'], @calls.map(&:first)
    assert_equal %w[planner high], @calls.first.last
    assert_equal %w[final low], @calls.last.last
    assert @state['info']['independent_review']
  end

  def test_reviewer_cannot_review_own_change
    @policy['providers'][2]='CODEX'
    3.times { perform_phase(@state,BASE) }
    assert_equal 'CLAUDE', @calls.last.first
    assert @state['info']['stages'].last['fallback']
  end

  def test_quota_and_legacy
    @state['quota']['CODEX']='weekly'
    perform_phase(@state,BASE)
    refute_equal 'CODEX', @calls.first.first
    assert @state['info']['stages'].first['fallback']
    assert_equal 'ANTIGRAVITY', Routing.rank(@state,4,%w[CLAUDE ANTIGRAVITY]).first.first
    @policy.delete('providers')
    assert_equal 'CODEX', ModelSettings.preferred(@policy,1,'CODEX')
  end

  def request(packet)
    out,err,st=Open3.capture3(RbConfig.ruby,File.join(__dir__,'menu-status.rb'),'models',stdin_data:JSON.generate(packet))
    assert st.success?,err
    JSON.parse(out)
  end

  def test_every_three_provider_order
    ModelSettings::AGENTS.permutation.each do |order|
      setup
      @policy['providers'] = order + ['CLAUDE']
      4.times { perform_phase(@state, BASE) }
      assert_equal order + ['CLAUDE'], @calls.map(&:first)
      assert @state['info']['independent_review']
    end
  end

  def test_model_lists
    text = "Fetching available models...\ngemini-demo-high\tDemo\n../x\tinvalid\n"
    assert_equal({'gemini-demo-high'=>['high']}, ModelCatalog.antigravity(text))
    input = StringIO.new
    rows = [{'model'=>'demo', 'supportedReasoningEfforts'=>[{'reasoningEffort'=>'low'}, {'reasoningEffort'=>'invalid'}]},
            {'model'=>'hidden', 'hidden'=>true}, {'id'=>'bad name'}]
    output = StringIO.new([{'id'=>1}, {'id'=>2, 'result'=>{'data'=>rows}}].map(&:to_json).join("\n"))
    assert_equal({'demo'=>['low']}, ModelCatalog.codex(input, output))
    assert_equal %w[initialize initialized model/list], input.string.lines.map { |line| JSON.parse(line)['method'] }
    assert_equal({'CODEX'=>{}, 'ANTIGRAVITY'=>{}}, request(catalog:true)['catalog'])
  end

  def test_atomic_settings_and_stale_write
    initial=request({}).fetch('profiles')
    changed=JSON.parse(JSON.generate(initial))
    changed['balanced']=@policy
    assert_equal changed, request(before:initial,after:changed)['profiles']
    assert request(before:initial,after:initial)['error']
    [%w[CODEX], %w[AUTO AUTO AUTO bad], nil].each do |v|
      bad=JSON.parse(JSON.generate(changed))
      bad['deep']['providers']=v
      assert request(before:changed,after:bad)['error']
    end
    assert_equal changed, request({})['profiles']
  end
end

class AutomaticCatalogTest < Minitest::Test
  def test_family_version_and_effort
    rows={'gpt-6.9-astra'=>['medium'],'gpt-6.10-astra'=>['medium'],'gpt-7-astra'=>['max'],
          'gpt-8-sol'=>['medium'],'gpt-9-astra-preview'=>['medium']}
    profiles=ModelSettings.defaults
    profiles.each_value do |p|
      p['CODEX'][1]=['gpt-6.2-astra','medium']
      p['ANTIGRAVITY'][2]=['gemini-4-neon-medium','medium']
      p['CLAUDE'][0]=['claude-opus-5-5','high']
    end
    ModelCatalog.upgrade(profiles,{'CODEX'=>rows,'ANTIGRAVITY'=>{'gemini-5-neon-medium'=>['medium']}})
    profiles.each_value do |p|
      assert_equal %w[gpt-6.10-astra medium],p['CODEX'][1]
      assert_equal %w[gemini-5-neon-medium medium],p['ANTIGRAVITY'][2]
      assert_equal %w[opus high],p['CLAUDE'][0]
      assert_equal 'default',p['CODEX'][0][0]
    end
    assert_equal 'gpt-6.3-astra',ModelCatalog.latest('CODEX','gpt-6.3-astra','medium',{})
    assert_equal 'gpt-6.3-astra',ModelCatalog.latest('CODEX','gpt-6.3-astra','medium',{'gpt-6-astra'=>['medium']})
  end
end

class ClaudeUsageWindowTest < Minitest::Test
  def quota_clock
    Time.new(2026,12,13,1,4,0,'+09:00').to_i
  end

  def test_reset_with_and_without_progress
    screen=<<~TEXT
      Current session
      6% used
      Resets 5:20am (Asia/Seoul) · 45m of 5h
      Current week (all models)
      16% used
      Resets Dec 19 at 5pm (Asia/Seoul) · day 1 of 7
    TEXT
    rows=claude_windows(screen)
    assert_equal claude_windows(screen.gsub(/ · .+$/,'')),rows
    assert_equal [94,84],rows.map{|r|r['remaining']}
    assert_equal [Time.new(2026,12,13,5,20,0,'+09:00').to_i,
                  Time.new(2026,12,19,17,0,0,'+09:00').to_i],rows.map{|r|r['reset']-60}
    assert_nil claude_windows("Current session\n6% used\nResets unknown · 45m of 5h").first['reset']
  end
end

class PipelineTest
  def test_paused_phase_is_not_committed
    @state['info']['run_id']='dev-20260101-000000-123456'
    @state['required_packages']=['hello']
    Toolchain.stub(:brew_path,'brew') do
      PackageCatalog.stub(:names,['hello']){perform_phase(@state,BASE)}
    end
    assert_equal 0,@state['next']
    assert_empty @state['files']
    assert_equal 'awaiting_action',@state['info']['status']
    assert_nil @state['info']['finished_utc']
    assert_equal ['formula:hello'],@state.dig('pending','action','packages')
  end
end
