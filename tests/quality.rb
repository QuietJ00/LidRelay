require_relative '../lidrelay'
require_relative '../menu-review'
require 'minitest/autorun'
class QualityTest < Minitest::Test
  def test_source_quantities
    assert_equal 1,Deliverables.requirements('PDF 25개 요약해서 보고서 PDF로 만들어줘')['count']
    assert_equal 1,Deliverables.requirements('PDF 3개에서 핵심만 뽑아 PDF 하나로 만들어줘')['count']
    %w[작성자별로 생성일순으로 출력물을 만들어진].each do |noun|
      assert_equal 1,Deliverables.requirements("첨부한 PDF 3개 #{noun} 정리해서 PDF 하나로 만들어줘")['count']
    end
    assert_equal 3,Deliverables.requirements('보고서 PDF 3개 만들어줘')['count']
  end
  def test_unavailable_review
    state={'info'=>{},'steps'=>[],'answer_provider'=>'CLAUDE','quota'=>TOOLS.keys.map{|k|[k,true]}.to_h}
    assert_equal :unreviewed,Quality.audit(state,'unused','ok')
    assert_equal false,state['info']['independent_review']
  end
  def test_requested_pair
    request="기말 자료를 만들어줘. 한국어 PDF 파일 정확히 2개야.\n1권 파일명: 개념.pdf\n2권 파일명: 기출.pdf\n신규 예상문제 60문제"
    req=Deliverables.requirements(request)
    assert_equal 2,req['count']
    assert Deliverables.separate?(req)
    assert_raises(ArgumentError){Deliverables.validate!(req,['개념.pdf'])}
    assert_raises(ArgumentError){Deliverables.validate!(req,['개념.pdf','잘못.pdf'])}
    Deliverables.validate!(req,['개념.pdf','기출.pdf'])
    assert_equal 8,Quality.plan({'task'=>request,'deliverables'=>req}).size
  end
  def test_invalid_action_preserves_checkpoint
    def provider_answer(*args)
      raise TransientCLI.new('invalid_json')
    end
    def write_checkpoint(*args); end
    def studio_context(*args); ''; end
    state={'kind'=>'agent','steps'=>[{'tool'=>'shell'}],'mission'=>nil}
    assert_raises(RetryElsewhere){guarded_answer(state,{},'CLAUDE','x'*225001,'/tmp','test',[],[])}
    assert_equal 1,state['steps'].size
  end
end

class ReviewRecoveryTest < Minitest::Test
  def setup
    @state={'profile'=>'balanced','steps'=>[], 'info'=>{'cycle'=>32,'max_cycles'=>32,'review_fixes'=>['해설 57']}}
  end

  def publish(id,info,summary,changes,*)
    @files=changes
  end

  def test_review_budget_and_no_summary_only_retry
    assert Quality.retry_review?(@state,'first',{'a.pdf'=>'a'})
    assert_equal 40,@state['info']['max_cycles']
    refute Quality.retry_review?(@state,'rewritten',{'a.pdf'=>'a'})
    @state['info']['cycle']=40
    assert Quality.retry_review?(@state,'second',{'a.pdf'=>'b'})
    assert_equal 48,@state['info']['max_cycles']
    refute Quality.retry_review?(@state,'third',{'a.pdf'=>'c'})
    assert_includes Quality.review_instructions(@state),'해설 57'
    assert_includes unreviewed_summary(@state,'ok'),'해설 57'
  end

  def test_snapshot_integrity_and_cleanup
    Dir.mktmpdir do |tmp|
      job=File.realpath(tmp)
      remember_draft(@state,job,{'a.pdf'=>'checked'})
      dir=draft_path(@state,job)
      File.binwrite(File.join(dir,'0'),'changed')
      refute recover_draft(@state,job)
      assert_nil @files
      remember_draft(@state,job,{'a.pdf'=>'checked'})
      refute File.exist?(dir)
      assert recover_draft(@state,job)
      assert_equal 'review_incomplete',@state['info']['status']
      assert_equal 'checked',@files['a.pdf']
      assert_includes @state['info']['agent_summary'],'해설 57'
      forget_draft(@state,job)
      refute @state.key?('checked_draft')
    end
  end
end

class DeliveryTest < Minitest::Test
  def test_review_needs_support
    refute Quality.substantiated?({'checks'=>[],'remaining'=>[]})
    refute Quality.substantiated?({'checks'=>['ok'],'remaining'=>['bug']})
    goals=[{'title'=>'calculate'}]
    review={'answer'=>'The product is 42','evidence'=>'','files'=>[]}
    refute Quality.goals_supported?(goals,review,{'goalEvidence'=>['fabricated']})
    quote={'goalEvidence'=>['product is 42']}
    refute Quality.goals_supported?(goals,review,quote)
    review['observations']=[{'exit'=>1,'sample'=>'product is 42'}]
    refute Quality.goals_supported?(goals,review,quote)
    review['observations'][0]['exit']=0
    refute Quality.goals_supported?(goals,review,{'goalEvidence'=>['42']})
    refute Quality.goals_supported?(goals,review,quote)
    review['files']=[['result.txt',13,'product is 42']]
    assert Quality.goals_supported?(goals,review,quote)
    assert_equal 'product is 42',goals.first['evidence']
  end

  def test_external_goal_needs_recorded_operation
    goals=[{'title'=>'Create PR on GitHub'}]
    claim='Created PR #12'
    step={'tool'=>'shell','result'=>{'exit'=>0,'output'=>claim}}
    review={'files'=>[['claim.txt',14,claim]],'answer'=>claim,'evidence'=>claim}
    supported=lambda do
      review['observations']=Quality.observations({'steps'=>[step]})
      Quality.goals_supported?(goals,review,{'goalEvidence'=>[claim]})
    end
    refute supported.call
    step['tool']='github'
    refute supported.call
    step['request']={'tool'=>'github','method'=>'GET'}
    refute supported.call
    step['request']['method']='POST'
    assert supported.call
    step['result']['exit']=1
    refute supported.call
  end

  def test_samples_preserve_conclusion
    sample=Quality.excerpt('start'+'a'*500+'middle'+'b'*500+'end',160)
    %w[start middle end].each{|key| assert_includes sample,key}
  end

  def test_draft_answer_and_status_are_distinct
    state={'finished'=>true,'info'=>{'delivery'=>'answer','independent_review'=>false}}
    assert_equal '답변 완료',delivery_label(state,'review_incomplete')
    state['info']['review_fixes']=['missing section']
    assert_equal '답변 완료',delivery_label(state,'review_incomplete')
    assert unreviewed_summary(state,'answer text').start_with?('answer text')
    assert_equal '실행 승인 필요',delivery_label(state,'awaiting_action')
  end
end

class DeliveryTraceTest < Minitest::Test
  def test_single_trace_keeps_failed_step_and_explains_review
    state={'kind'=>'agent','finished'=>true,'steps'=>[{'tool'=>'shell','summary'=>'check','command'=>'private'}],
      'rejected_versions'=>%w[x y],'info'=>{'delivery'=>'files','verification'=>'실행 기록 1건 · 결과 파일 2개',
      'independent_review'=>false,'status'=>'review_incomplete','review_fixes'=>['index'],'cycle'=>2,'stages'=>[
        {'cycle'=>1,'stage'=>'명령 실행','status'=>'failed'},
        {'cycle'=>2,'stage'=>'독립 검토','status'=>'ok'}]}}
    rows=studio_events(state)
    assert_equal ['명령 실행','독립 검토'],rows.map{|row|row[:title]}
    assert_equal 'failed',rows.first[:state]
    refute_includes rows.to_s,'private'
    assert_includes rows.last[:detail],'2단계'
    assert_includes rows.last[:detail],'자동 수정 2회'
    assert_equal '파일 생성 완료',delivery_label(state,'review_incomplete')
    assert_empty outcome_summary(state)
    state['info']['delivery']='partial'
    assert_equal '부분 답변',delivery_label(state,'review_incomplete')
  end

  def test_independent_and_visual_same_location
    assessment={'remaining'=>['book.pdf 3쪽 · correct table','another'],'review_ok'=>false}
    VisualReview.apply({'state'=>'revise','fixes'=>['book.pdf 3쪽 · fix diagram']},assessment)
    assert_equal ['book.pdf 3쪽 · fix diagram / correct table','another'],assessment['remaining']
  end
end
