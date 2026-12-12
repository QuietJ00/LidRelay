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
