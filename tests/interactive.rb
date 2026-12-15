require_relative '../lidrelay'
require 'minitest/autorun'
class InteractiveTest < Minitest::Test
  def test_outputs
    ['인터랙티브 대시보드 만들어줘','대화형 퀴즈를 제작해줘','Create an interactive simulation'].each do |task|
      r=Deliverables.requirements(task)
      assert r['interactive'],task
      assert_equal ['html'],r['formats']
      assert_raises(ArgumentError){Deliverables.validate!(r,['document.md'])}
    end
    refute Deliverables.requirements('인터랙티브 그래프를 PDF로 만들어줘')['interactive']
    refute Deliverables.requirements('인터랙티브 차트를 검토해줘')['interactive']
  end
  def test_contract
    ok='<button onclick="this.textContent=1">Start</button>'
    assert_includes Deliverables.inspect_interactive!({'a.html'=>ok}),'button'
    ['text','<button>Static</button>',ok+'<script src="https://example.com/x.js"></script>',ok+'<iframe></iframe>'].each do |html|
      assert_raises(ArgumentError){Deliverables.inspect_interactive!({'a.html'=>html})}
    end
  end
end
