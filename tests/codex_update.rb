require_relative '../codex_update'
require 'minitest/autorun'
class UpdateTest < Minitest::Test
  def setup
    @home=ENV['HOME']
    ENV["HOME"]=File.realpath(Dir.mktmpdir)
    base=File.join(Dir.home,'.codex/packages/standalone')
    FileUtils.mkdir_p(File.join(base,'releases/example/bin'))
    FileUtils.mkdir_p(File.dirname(CodexUpdate.executable))
    File.symlink('releases/example',File.join(base,'current'))
    File.symlink(File.join(base,'current/bin/codex'),CodexUpdate.executable)
    File.write(CodexUpdate.executable,<<~'SH')
      #!/bin/sh
      case "$1" in
        --version) echo 'codex-cli 1.2.3';;
        update) echo update >> "$HOME/log";;
        *) exit 2;;
      esac
    SH
    File.chmod(0700,CodexUpdate.executable)
  end
  def teardown
    temp=ENV['HOME']
    ENV['HOME']=@home
    FileUtils.remove_entry_secure(temp)
  end
  def test_wait_and_deduplicate
    CodexUpdate.during_run do
      CodexUpdate.request
      assert_raises(RuntimeError){ CodexUpdate.request }
      sleep 0.3
      assert_equal 'waiting',CodexUpdate.status[:state]
      refute File.exist?(File.join(Dir.home,'log'))
    end
    Timeout.timeout(6){ sleep 0.1 until CodexUpdate.status[:state]=='complete' }
    assert_equal ["update"],File.readlines(File.join(Dir.home,'log')).map(&:strip)
    assert_equal '1.2.3',CodexUpdate.status[:version]
  end
  def test_preexisting_run
    path=File.join(Dir.home,'.local/share/lidrelay/runs/dev-fixture')
    FileUtils.mkdir_p(path)
    File.open(File.join(path,'run.lock'),'w') do |lock|
      lock.flock(File::LOCK_EX)
      CodexUpdate.request
      sleep 0.35
      refute File.exist?(File.join(Dir.home,'log'))
    end
    Timeout.timeout(6){ sleep 0.1 until CodexUpdate.status[:state]=='complete' }
  end
  def test_unmanaged_install
    File.unlink(CodexUpdate.executable)
    File.symlink('/usr/bin/true',CodexUpdate.executable)
    refute CodexUpdate.standalone?
    assert_raises(RuntimeError){ CodexUpdate.request }
  end
end
