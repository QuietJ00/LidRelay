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

class UpdateTest
  def test_channel_and_cache
    assert CodexUpdate.newer?('1.10.0','1.9.9')
    refute CodexUpdate.newer?('1.2.3-beta','1.2.2')
    refute CodexUpdate.newer?(nil,'1.2.2')
    CodexUpdate.stub(:download,'{"tag_name":"rust-v1.2.3"}') do
      refute CodexUpdate.inspect_cli('codex','refresh',true)[:available]
    end
    CodexUpdate.stub(:download,'bad') do
      assert_equal '1.2.3',CodexUpdate.latest('codex',false)
      assert_nil CodexUpdate.latest('codex',true)
      assert_nil CodexUpdate.latest('codex',false)
    end
    refute File.exist?(File.join(Dir.home,'log'))
    assert_raises(ArgumentError){ CodexUpdate.executable('../tool') }
  end

  def test_native_updates
    %w[claude agy].each do |id|
      file=CodexUpdate.executable(id)
      if id=='claude'
        native=File.join(Dir.home,'.local/share/claude/versions/1.0.0')
        FileUtils.mkdir_p(File.dirname(native))
        File.symlink(native,file)
      end
      File.write(file,<<~'SH')
        #!/bin/sh
        case "$1" in
          --version) if test -e "$0.done"; then echo 1.1.0; else echo 1.0.0; fi;;
          update) touch "$0.done";;
        esac
      SH
      File.chmod(0700,file)
      CodexUpdate.stub(:download,id=='agy' ? '{"version":"1.1.0"}' : '1.1.0') do
        CodexUpdate.automatic(false)
        assert CodexUpdate.inspect_cli(id,'periodic',false)[:available]
        assert_nil CodexUpdate.status(id)[:state]
        CodexUpdate.automatic(true)
        CodexUpdate.during_run do
          assert_equal 'waiting',CodexUpdate.inspect_cli(id,'periodic',false)[:state]
          assert_equal '1.0.0',CodexUpdate.status(id)[:version]
        end
        Timeout.timeout(6){ sleep 0.1 until CodexUpdate.status(id)[:state]=='complete' }
        refute CodexUpdate.inspect_cli(id,'periodic',false)[:available]
      end
    end
  end

  def test_unverified_install_and_opt_out
    CodexUpdate.stub(:download,'{"tag_name":"rust-v1.3.0"}') do
      CodexUpdate.automatic(true)
      CodexUpdate.during_run do
        CodexUpdate.inspect_cli('codex','periodic',false)
        CodexUpdate.automatic(false)
      end
      Timeout.timeout(6){ sleep 0.1 until CodexUpdate.status[:state]=='cancelled' }
      refute File.exist?(File.join(Dir.home,'log'))
      CodexUpdate.inspect_cli('codex',nil,true)
      Timeout.timeout(6){ sleep 0.1 until CodexUpdate.status[:state]=='failed' }
    end
  end
end
