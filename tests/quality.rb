require_relative '../lidrelay'
require_relative '../menu-review'
require 'minitest/autorun'
class QualityTest < Minitest::Test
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
