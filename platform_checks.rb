# The only executable chosen outside the app is an owner-installed isolation bridge.
require 'tmpdir'
module PlatformChecks
  module_function
  TITLES={'web'=>'웹','ios'=>'iOS','macos'=>'macOS','android'=>'Android','flutter'=>'Flutter',
          'node'=>'Node.js','go'=>'Go','rust'=>'Rust','jvm'=>'JVM','dotnet'=>'.NET','python'=>'Python','ruby'=>'Ruby',
          'desktop'=>'데스크톱','swift'=>'Swift','cpp'=>'C/C++'}.freeze
  READY={'ios'=>'Xcode · iPhone 시뮬레이터','macos'=>'macOS 빌드 및 UI 테스트 환경',
         'android'=>'Android SDK · 에뮬레이터','flutter'=>'Flutter SDK','web'=>'격리 브라우저 또는 웹 빌드 환경'}.freeze
  def detect(files)
    paths=files.keys
    names=paths.map{|p|File.basename(p)}
    found=[]
    found<<'web' if names.include?('index.html') || paths.any?{|p|p.match?(/\.(?:tsx|jsx|vue|svelte)$/)}
    swift=files.select{|p,_|p.end_with?('.swift')}.values.join("\n")
    settings=files.select{|p,_|p.end_with?('.pbxproj')}.values.join("\n").scan(/^\s*(?:SDKROOT|SUPPORTED_PLATFORMS)\s*=\s*([^;]+)/).flatten.join(' ')
    packages=files.select{|p,_|File.basename(p)=='Package.swift'}.values.join("\n").gsub(%r{//[^\n]*},'')
    if settings.empty?
      found<<'ios' if swift.match?(/^\s*import\s+UIKit\b/) || packages.match?(/\.iOS\s*\(/)
      found<<'macos' if swift.match?(/^\s*import\s+(?:AppKit|Cocoa)\b/) || packages.match?(/\.macOS\s*\(/)
    else
      found<<'ios' if settings.match?(/\b(?:iphoneos|iphonesimulator)\b/)
      found<<'macos' if settings.match?(/\bmacosx\b/)
    end
    found<<'swift' if settings.empty? && !swift.empty? && (found & %w[ios macos]).empty?
    found<<'android' if names.include?('AndroidManifest.xml') || paths.any?{|p|p.start_with?('android/')} ||
      files.any?{|p,v|p.end_with?('.gradle','.kts','.kt','.java') && v.match?(/com\.android\.application|import android\./)}
    found<<'flutter' if names.include?('pubspec.yaml') && paths.any?{|p|p.end_with?('.dart')}
    found<<'desktop' if files.any?{|p,v|File.basename(p)=='package.json' && v.include?('"electron"')} || names.include?('tauri.conf.json')
    found<<'node' if names.include?('package.json') && (found & %w[web desktop]).empty?
    found<<'go' if names.include?('go.mod')
    found<<'rust' if names.include?('Cargo.toml')
    found<<'jvm' if !found.include?('android') && !(names & %w[pom.xml build.gradle build.gradle.kts]).empty?
    found<<'dotnet' if paths.any?{|p|p.end_with?('.csproj','.sln')}
    found<<'cpp' if names.include?('CMakeLists.txt')
    found<<'python' if !(names & %w[pyproject.toml requirements.txt]).empty?
    found<<'ruby' if names.include?('Gemfile')
    found.uniq
  end

  def bridge
    path=File.join(BASE,'check-worker')
    return nil unless File.file?(path) && File.realpath(path)==path && File.executable?(path)
    stat=File.stat(path)
    path if stat.uid==Process.uid && (stat.mode & 0o077).zero?
  end

  def execute(s,dir,files,platform,html,worker)
    if platform=='web' && html && AgentExtensions.browser?(s)
      config=files['lidrelay.ui.json']
      steps=config ? JSON.parse(config).fetch('steps') : []
      raise ArgumentError unless steps.is_a?(Array) && steps.size<=8
      packet={'entry'=>html,'files'=>files.select{|p,_|p.match?(/\.(?:html|m?js|css|json|svg|txt)$/i)},'steps'=>steps}
      command=[File.join(BASE,'browser-runtime/bin/python'),'-I','-B',File.join(__dir__,'web_probe.py')]
      limit=70
    elsif worker
      packet={'platform'=>platform,'files'=>files}
      command=[worker]
      limit=600
    else
      return {'status'=>'skipped','note'=>READY.fetch(platform,'전용 테스트 환경')+' 필요'}
    end
    file=File.join(dir,'snapshot.json')
    File.open(file,'wx',0600){|io|io.write(JSON.generate(packet))}
    code,out,_=capture(command+[file],dir,limit,'probe',dir,AUTH_ENV)
    raise 'probe' unless code==0
    data=JSON.parse(out)
    raise 'invalid result' unless %w[passed failed partial skipped].include?(data['status']) && data['note'].is_a?(String)
    data
  rescue JSON::ParserError, KeyError, TypeError
    {'status'=>'partial','note'=>'검사 설정 또는 응답 형식을 확인하세요.'}
  rescue StandardError
    {'status'=>'skipped','note'=>'검사 환경 오류 또는 시간 초과'}
  ensure
    File.unlink(file) if file && File.file?(file)
  end

  def run(s,job)
    i=s['info']
    i.delete('platform_checks')
    previous_images=Array(s.delete('platform_images'))
    s.delete('baseline_images')
    s['walkthrough']=nil
    return unless s['kind']=='run'
    files=project_files(s)
    unless files
      i['platform_checks']=[{'target'=>'소스','status'=>'skipped','note'=>'원본의 크기 또는 파일 형식을 확인하세요.'}]
      return
    end
    original_steps=files['lidrelay.ui.json']
    files.merge!(s['files'])
    files['lidrelay.ui.json']=original_steps if original_steps
    if files.size>2000 || files.values.sum(&:bytesize)>12*1024*1024
      i['platform_checks']=[{'target'=>'소스','status'=>'skipped','note'=>'검사 한도 초과 · 2,000개 또는 12MiB'}]
      return
    end
    targets=detect(files)
    return if targets.empty?
    html=files.keys.select{|p|File.basename(p)=='index.html'}.min_by{|p|[p.count('/'),p]}
    worker=bridge
    rows=[]
    images=[]
    previous=s['screen_hashes'] || {}
    hashes={}
    targets.each do |platform|
      dir=Dir.mktmpdir('layout-',job)
      data=execute(s,dir,files,platform,html,worker)
      if platform=='web' && data['recorded']==true
        clip=File.join(dir,'walkthrough.webm')
        if File.file?(clip) && File.realpath(clip)==clip && File.stat(clip).nlink==1 && File.size(clip).between?(5,4000000)
          s['walkthrough']=[File.basename(dir),Digest::SHA256.file(clip).hexdigest]
        end
      end
      details=[data['note'],*Array(data['errors']).take(2),*Array(data['warnings']).take(2)]
      compared=changed=0
      Array(data['images']).take(6).each do |name|
        next unless name.is_a?(String) && name.match?(/\A[\w-]{1,80}\.png\z/)
        path=File.join(dir,name)
        next unless File.file?(path) && File.realpath(path)==path && File.stat(path).nlink==1 &&
          File.size(path).between?(8,3_000_000) && File.binread(path,8)=="\x89PNG\r\n\x1a\n".b
        sha=Digest::SHA256.file(path).hexdigest
        key=platform+'/'+name
        if previous[key]
          compared+=1
          changed+=1 if previous[key]!=sha
        end
        hashes[key]=sha
        images<<[File.basename(dir),name,sha] if images.size<12
      end
      details<<"이전 회차와 #{compared}장 중 #{changed}장 변경" if compared>0
      rows<<{'target'=>TITLES[platform],'status'=>data['status'],'note'=>clean_note(details.join(' · '),360)}
    end
    s['screen_hashes']=hashes
    s['platform_images']=images
    s['baseline_images']=images.map{|_,name,_|previous_images.find{|r|r[1]==name}}
    unless images.empty?
      old=s['baseline_images']
      rows.first['note']+=' · 이전 화면과 비교 가능' if old.compact.any? && compared==0
    end
    samples=images.size>=6 ? images.values_at(0,3,4) : images.take(3)
    s['visual_samples']=samples unless samples.empty?
    i['platform_checks']=rows
    i['layout']=[i['layout'],rows.map{|r|r.values.join(' ')}.join(' / ')].compact.join(' · ')[0,1800]
    failures=rows.select{|r|r['status']=='failed'}
    if !failures.empty?
      i['verification']='failed: '+failures.map{|r|r['target']+' 실행 검사'}.join(', ')
      s['failure_evidence']=Array(s['failure_evidence'])+failures.map{|r|{'check'=>r['target'],'diagnostics'=>[r['note']]}}
    elsif rows.all?{|r|r['status']=='passed'} && i['verification'].to_s.start_with?('not run:')
      i['verification']='passed: '+rows.select{|r|r['status']=='passed'}.map{|r|r['target']+' 실행 검사'}.join(' · ')
    end
  rescue StandardError
    i['platform_checks']=[{'target'=>'실행 환경','status'=>'skipped','note'=>'검사 자료를 확인하지 못했습니다.'}]
  end

  def inherit_images(state,job,parent)
    return unless state['kind']=='run' && parent && RUN_PATTERN.match?(parent)
    source=result_snapshot(snapshot(parent))
    paths=[]
    Array(source['platform_images']).take(12).each_with_index do |row,index|
      begin
        bytes=image(source,File.join(BASE,'runs',parent),index)
        dir=Dir.mktmpdir('layout-',job)
        File.binwrite(File.join(dir,row[1]),bytes)
        paths<<[File.basename(dir),row[1],row[2]]
      rescue SystemCallError, ArgumentError
        next
      end
    end
    state['platform_images']=paths unless paths.empty?
  end

  def recording(s,job)
    dir,digest=s.fetch('walkthrough')
    raise ArgumentError unless dir && dir.match?(/\Alayout-[\w-]+\z/)
    path=File.join(job,dir,'walkthrough.webm')
    raise ArgumentError unless File.realpath(path)==path && File.file?(path) && File.size(path)<=4000000
    data=File.binread(path)
    raise ArgumentError unless data.start_with?("\x1a\x45\xdf\xa3".b) && Digest::SHA256.hexdigest(data)==digest
    data
  end

  def image(s,job,index,baseline=false)
    dir,name,digest=Array(s[baseline ? 'baseline_images' : 'platform_images']).fetch(index)
    raise ArgumentError unless dir && name
    raise ArgumentError unless dir.match?(/\Alayout-[\w-]+\z/) && name.match?(/\A[\w-]+\.png\z/)
    path=File.join(job,dir,name)
    raise ArgumentError unless File.realpath(path)==path && File.file?(path) && File.size(path)<=3_000_000
    data=File.binread(path)
    raise ArgumentError unless Digest::SHA256.hexdigest(data)==digest
    data
  end
end
