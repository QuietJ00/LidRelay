require 'minitest/autorun'
require 'tmpdir'
require 'fileutils'
HOME_FIXTURE=File.realpath(Dir.mktmpdir)
ENV['HOME']=HOME_FIXTURE
FileUtils.mkdir_p(File.join(Dir.home,'.local/bin'))
tool=File.join(Dir.home,'.local/bin/claude')
File.write(tool,"#!/bin/sh\nexit 1\n")
File.chmod(0700,tool)
require_relative 'lidrelay'
require_relative 'plan_preview'
Minitest.after_run {FileUtils.remove_entry_secure(HOME_FIXTURE)}

def provider_answer(*args)
  {'steps'=>['First','Second'],'questions'=>['Which screen?']}
end

class PlatformTest < Minitest::Test
  def setup
    FileUtils.rm_rf(BASE)
    FileUtils.mkdir_p(BASE)
  end

  def test_recording_scope
    dir=Dir.mktmpdir('layout-',BASE)
    path=File.join(dir,'walkthrough.webm')
    bytes="\x1a\x45\xdf\xa3sample".b
    File.binwrite(path,bytes)
    state={'walkthrough'=>[File.basename(dir),Digest::SHA256.hexdigest(bytes)]}
    assert_equal bytes,PlatformChecks.recording(state,BASE)
    File.binwrite(path,bytes+'other')
    assert_raises(ArgumentError){PlatformChecks.recording(state,BASE)}
    state['walkthrough'][0]='../outside'
    assert_raises(ArgumentError){PlatformChecks.recording(state,BASE)}
  end

  def test_preview
    req={'profile'=>'balanced','text'=>'Build an app','files'=>['Notes.txt']}
    assert_equal ['First','Second'],PlanPreview.generate(req)[:steps]
    assert_empty Dir.children(BASE)
    assert PlanPreview.generate(req.merge('text'=>'sk-'+('Z'*42)))[:error]
  end

  def test_cancel
    reader,writer=IO.pipe
    writer.close
    Thread.current[:preview_pipe]=reader
    assert_raises(RuntimeError){capture(['/bin/sleep','15'],BASE,20,'preview-test',BASE)}
  ensure
    Thread.current[:preview_pipe]=nil
    reader.close
  end

  def test_targets
    files={'web/index.html'=>'','ios/App.swift'=>'import UIKit','mac/App.swift'=>'import AppKit',
           'android/app/AndroidManifest.xml'=>'','go.mod'=>'','src/main.dart'=>'','pubspec.yaml'=>'',
           'Cargo.toml'=>'','tool.csproj'=>'','pyproject.toml'=>'','Gemfile'=>'','CMakeLists.txt'=>''}
    assert_equal %w[web ios macos android flutter go rust dotnet cpp python ruby].sort,PlatformChecks.detect(files).sort
    assert_equal ['macos'],PlatformChecks.detect('app.swift'=>"import AppKit\n@available(iOS 16, *) // UIKit")
    assert_equal ['ios'],PlatformChecks.detect('demo.xcodeproj/project.pbxproj'=>'SDKROOT = iphoneos;', 'a.swift'=>'import Cocoa')
    assert_equal ['swift'],PlatformChecks.detect('App.swift'=>'import SwiftUI')
    assert_empty PlatformChecks.detect('watch.xcodeproj/project.pbxproj'=>'SDKROOT = watchos;', 'App.swift'=>'import SwiftUI')
    assert safe_path?('ios/Demo.xcodeproj/project.pbxproj')
    refute safe_path?('ios/GoogleService-Info.plist')
    refute safe_path?('app/google-services.json')
    refute safe_path?('../unsafe.swift')
  end

  def test_incomplete_build_does_not_trigger_revision
    worker=File.join(BASE,'check-worker')
    File.write(worker,"#!/bin/sh\nexit 127\n")
    File.chmod(0700,worker)
    state={'info'=>{'verification'=>'passed: syntax'},'kind'=>'run','original'=>{},'files'=>{'App.swift'=>'import UIKit'}}
    PlatformChecks.run(state,BASE)
    assert_equal 'skipped',state['info']['platform_checks'].first['status']
    assert_equal 'passed: syntax',state['info']['verification']
    assert_nil state['failure_evidence']
  end

  def test_opt_in_and_integrity
    state={'info'=>{'verification'=>'not run: fixture'},'kind'=>'run','original'=>{},'files'=>{'App.swift'=>'import UIKit'}}
    worker=File.join(BASE,'check-worker')
    File.write(worker,<<~'WORKER')
      #!/usr/bin/ruby
      require 'json'
      abort unless JSON.parse(File.read(ARGV[0]))['platform']=='ios'
      File.binwrite('a.png',"\x89PNG\r\n\x1a\n".b)
      puts JSON.generate(status:'failed',note:'assertion failed',images:['a.png','../b.png'])
    WORKER
    File.chmod(0755,worker)
    PlatformChecks.run(state,BASE)
    assert_equal 'skipped',state['info']['platform_checks'].first['status']
    File.chmod(0700,worker)
    PlatformChecks.run(state,BASE)
    assert_match(/^failed:/,state['info']['verification'])
    assert_equal 'iOS',state['failure_evidence'].first['check']
    assert_equal 1,state['platform_images'].size
    assert_equal 8,PlatformChecks.image(state,BASE,0).size
    File.write(File.join(BASE,state['platform_images'][0][0],'a.png'),'tampered')
    assert_raises(ArgumentError){PlatformChecks.image(state,BASE,0)}
  end
end
