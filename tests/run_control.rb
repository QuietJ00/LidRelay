require 'tmpdir'
require 'minitest/autorun'
require_relative '../lidrelay'

class ControlTest < Minitest::Test
  def setup
    @dir=Dir.mktmpdir
    @s={'info'=>{'status'=>'running','stages'=>[{'status'=>'ok'},{'status'=>'running'}]}}
    RunControl.bind(@dir,@s)
  end

  def teardown
    RunControl.instance_variable_set(:@flag,nil)
    FileUtils.remove_entry_secure(@dir)
  end

  def mark
    File.write(File.join(@dir,'stop-'+@s['attempt_id']),'')
  end

  def test_generation_and_restart
    mark
    assert_raises(RunControl::Stopped){RunControl.pause(10)}
    RunControl.interrupt(@s)
    assert_equal %w[ok interrupted],@s['info']['stages'].map{|r|r['status']}
    assert RunControl.resumable?(@s)
    %w[pending inflight active_command authorized finished].each do |key|
      refute RunControl.resumable?(@s.merge(key=>true))
    end
    RunControl.bind(@dir,@s)
    RunControl.check
  end

  def test_stop_during_dispatch
    @s['collaboration']={'status'=>'analyzing'}
    @s['inflight']={'method'=>'POST'}
    RunControl.interrupt(@s)
    assert_equal 'fallback',@s['collaboration']['status']
    assert_equal 'needs_user',@s['info']['status']
    assert @s['finished']
    refute RunControl.resumable?(@s)
  end

  def test_worker_tree
    runner=Thread.new do
      Thread.current.report_on_exception=false
      capture(['/bin/sh','-c',%q{echo $$ > owner; (trap '' TERM; exec sleep 20) & echo $! > child; wait}],@dir,15,'cli',@dir)
    end
    Timeout.timeout(5){sleep 0.02 until File.size?(File.join(@dir,'child'))}
    mark
    assert_raises(RunControl::Stopped){Timeout.timeout(6){runner.value}}
    %w[owner child].each do |name|
      pid=Integer(File.read(File.join(@dir,name)))
      Timeout.timeout(3){loop{Process.kill(0,pid); sleep 0.05}}
      flunk 'process survived'
    rescue Errno::ESRCH
      assert true
    end
  end
end

class StreamTest < Minitest::Test
  def test_exposes_only_direct_text
    assert_nil AnswerStream.preview('{"tool":"shell","summary":"hello","command":"id"}')
    assert_nil AnswerStream.preview('{"tool":"finish","summary":"draft')
    assert_equal "테스트\n1",AnswerStream.preview('{"tool":"answer","summary":"테스트\n1')
    assert_equal 'ok',AnswerStream.preview('{"tool":"answer","summary":"ok","other":"hidden"}')
    Dir.mktmpdir do |path|
      file=File.join(path,'stream')
      lines=[{type:'stream_event',event:{delta:{type:'thinking_delta',text:'private'}}},
        {type:'stream_event',event:{delta:{type:'text_delta',text:'{"tool":"answer","summary":"abc'}}},
        {type:'result',result:'done'}]
      File.write(file,lines.map{|v|JSON.generate(v)}.join("\n")+"\n{")
      assert_equal 'abc',AnswerStream.read(file)
      assert_equal 'done',AnswerStream.read(file,final:true)
    end
  end
end
