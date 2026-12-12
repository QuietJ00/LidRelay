require_relative '../lidrelay'
require_relative '../menu-review'
require 'minitest/autorun'

class OutcomeTest < Minitest::Test
  def setup
    @s={'kind'=>'agent','task'=>'비교 분석 요청','profile'=>'deep','automatic'=>true,'steps'=>[],
        'answer_provider'=>'CODEX','quota'=>{},'info'=>{'cycle'=>1,'stages'=>[]},
        'model_policy'=>ModelSettings.defaults['deep']}
  end

  def test_route
    assert Outcome.compare?(@s)
    refute Outcome.compare?(@s.merge('profile'=>'economy'))
    refute Outcome.compare?(@s.merge('task'=>'hello'))
    refute Outcome.compare?(@s.merge('task'=>'최신 통계 비교'))
    refute Outcome.compare?(@s.merge('parent_run'=>'parent'))
    refute Outcome.compare?(@s.merge('refs_digest'=>'digest'))
    refute Outcome.room?(@s.merge('mission'=>{'limit'=>8,'used'=>6,'deadline'=>Time.now.to_i+1000}))
    @s['steps']=[{'tool'=>'shell','result'=>{'exit'=>0}}]
    assert Outcome.compare?(@s)
    @s['steps'][0]['tool']='github'
    refute Outcome.compare?(@s)
  end

  def test_keep_checked_version_without_false_approval
    @s['verified_once']=true
    @s['files']={'a.rb'=>'good'}
    i=@s['info']
    i.merge!('check_state'=>'passed','independent_review'=>true,'final_answer'=>'first')
    Outcome.record(@s)
    @s['files']['a.rb']='regression'
    i.merge!('cycle'=>2,'independent_review'=>false,'review_fixes'=>['defect'],'final_answer'=>'second')
    Outcome.record(@s)
    refute Outcome.prefer_prior?(@s)
    @s['finished']=true
    assert Outcome.prefer_prior?(@s)
    assert_equal 'first',result_snapshot(@s).dig('info','final_answer')
    assert_equal 'good',result_snapshot(@s)['files']['a.rb']
    assert_equal false,i['independent_review']
    assert_equal 'regression',@s['files']['a.rb']
    i.merge!('independent_review'=>true,'approved'=>true,'review_fixes'=>[])
    refute Outcome.prefer_prior?(@s)
  end

  def test_no_mechanical_pass_no_saved_version
    @s['verified_once']=true
    @s['info']['check_state']='failed'
    Outcome.record(@s)
    refute @s.key?('best_checked')
  end

  def test_actions_cannot_be_compared
    @s['steps']=[{'tool'=>'github','request'=>{'method'=>'POST'},'result'=>{'exit'=>0}}]
    assert_equal 'original',Outcome.choose_answer(@s,'unused','original')
    assert_empty @s['info']['stages']
  end
end

class AnswerComparisonTest < Minitest::Test
  def setup
    @s={'task'=>'정량 분석','profile'=>'deep','automatic'=>true,'steps'=>[],'quota'=>{},
        'answer_provider'=>'CODEX','info'=>{'stages'=>[]},'model_policy'=>ModelSettings.defaults['deep']}
  end

  def simulate(winner)
    # The third party must not receive provider names or execution privileges.
    calls=[]
    query=lambda do |state,job,provider,stage,title,prompt|
      calls<<provider
      if stage==1
        {'summary'=>'alternative'}
      else
        refute_includes prompt,'CODEX'
        refute_includes prompt,'CLAUDE'
        answers=JSON.parse(prompt.lines.last)['answers']
        {'winner'=>answers.key(winner) || winner,'reason'=>'Recalculated the total.'}
      end
    end
    tools=TOOLS.keys.map{|key|[key,'/usr/bin/true']}.to_h
    Routing.stub(:rank,[[],{}]) do
      assert_equal 'original',Outcome.choose_answer(@s,'unused','original',tools)
    end
    Routing.stub(:rank,[%w[CLAUDE ANTIGRAVITY],{}]) do
      Outcome.stub(:query,query) do
        value=Outcome.choose_answer(@s,'unused','original',tools)
        assert_equal %w[ANTIGRAVITY CLAUDE],calls
        value
      end
    end
  end

  def test_blind_selection
    assert_equal 'alternative',simulate('alternative')
    assert_equal 'ANTIGRAVITY',@s['answer_provider']
    refute Outcome.compare?(@s)
  end

  def test_tie_keeps_first
    assert_equal 'original',simulate('tie')
    assert_equal 'CODEX',@s['answer_provider']
  end

  def test_draft_guard
    @s['checked_draft']={'fixes'=>['missing section']}
    @s['info']['review_fixes']=['missing section','incorrect total']
    assert Outcome.draft_regressed?(@s)
    @s['info']['review_fixes']=['incorrect total']
    refute Outcome.draft_regressed?(@s)
  end
end
