# frozen_string_literal: true
require_relative 'lidrelay'
require 'base64'
require_relative 'menu-review'
require_relative 'artifacts'
def receive_reference_job
  expected=STDIN.gets(66).to_s.strip
  raw=STDIN.read(40*1024*1024+1)
  raise 'Incomplete or oversized upload' unless raw && raw.bytesize<=40*1024*1024 && Digest::SHA256.hexdigest(raw)==expected
  packet=JSON.parse(raw)
  raise 'Bad request version' unless packet['version']==1
  items=packet.fetch('items')
  images=packet.fetch('images')
  raise 'Reference limit' unless items.size<=3000 && JSON.generate(items).bytesize<=4*1024*1024 && images.size<=512
  items.each_with_index do |e,i|
    raise 'Invalid reference' unless e['id']=="R#{i+1}" && e['sha256']=~/\A[a-f0-9]{64}\z/ && !SECRET.match?(e.fetch('text')) && !SECRET.match?(e.fetch('name'))
  end
  if packet['spool']
    raise 'Invalid spool' unless packet['spool'].match?(/\Aextract-[a-z0-9_]+\z/)
    spool=File.join(__dir__,packet['spool'])
    raise 'Invalid directory' unless File.realpath(spool)==spool
    raise 'Invalid size' unless items.all?{|e|e['size'].is_a?(Integer) && e['size']>=0 && e['text']==''} && items.sum{|e|e['size']}<=512*1024*1024
  else
    raise 'Missing spool' if items.any?{|e|e['stored']}
  end
  raise 'Invalid image metadata' unless images.is_a?(Array) && images.all?{|im| im.is_a?(Hash) && im['data'].is_a?(String) && im['sha256'].is_a?(String) && im['source'].is_a?(String)}
  raise 'Image byte limit' if images.sum{|im| im['data'].bytesize}>31*1024*1024
  blobs=images.each_with_index.map do |e,i|
    b=Base64.strict_decode64(e.delete('data'))
    raise 'Invalid image' unless e['id']=="V#{i+1}" && b.start_with?("\xff\xd8".b) && Digest::SHA256.hexdigest(b)==e['sha256']
    b
  end
  name=packet.fetch('project')
  root=PROJECTS
  raise 'Invalid project name' if name.empty? || name.match?(/[[:cntrl:]]/) || name.split('/').include?('..')
  repo=File.expand_path(name,root)
  raise 'Use a project under your 실행 Mac home directory' unless repo.start_with?(Dir.home+'/') && !repo.start_with?(BASE+'/',RESULTS+'/') && repo!=BASE && repo!=RESULTS
  raise 'Invalid request' if packet.fetch('request').strip.empty? || SECRET.match?(packet['request']) || !MODEL_PROFILES.key?(packet['profile'])
  if packet['agent']==true
    raise 'Invalid agent task' if packet['request'].bytesize>30000 || packet['new'] || (packet['slide_source'] && !packet['automatic'])
    ARGV.replace(['--profile',packet['profile']])
    ARGV << '--auto-resume' if packet['auto_resume']==true
    ARGV.push('--max-wait',packet['max_wait']) if packet['max_wait']
    job,state=initial_checkpoint('pilot')
    setup_agent(state,packet['request'])
    if packet['automatic']
      state['automatic']=true
      state['project']='작업 분석 중'
    end
  elsif (formats=packet['document_formats'])
    raise 'Bad document options' unless formats.is_a?(Array) && formats.any? && formats.uniq==formats && (formats-DOC_TYPES).empty? && !packet['new'] && packet['scopes']==[] && !packet['verify_web'] && packet['request'].bytesize<=30000
    ARGV.replace(['--profile',packet['profile']])
    ARGV << '--auto-resume' if packet['auto_resume']==true
    ARGV.push('--max-wait',packet['max_wait']) if packet['max_wait']
    job,state=initial_checkpoint('pilot')
    state.merge!('kind'=>'document','task'=>packet['request'],'document_formats'=>formats,'project'=>"문서 · #{formats.join('/').upcase}",'files'=>{},'original'=>{},'scopes'=>['document.json'])
    state['info'].merge!('mode'=>'document','document_formats'=>formats)
  else
    if packet['new']
      raise 'Use a new single project name and no --scope' unless name.match?(/\A[\p{L}\p{N}_][\p{L}\p{N} _.+-]{0,100}\z/) && packet['scopes'].empty?
      start_new_project(repo,name)
    end
    raise 'Project not found or symlinked' unless File.directory?(repo) && File.realpath(repo)==repo
    ARGV.replace([repo,packet['request'],'--profile',packet['profile']]+packet.fetch('scopes').flat_map {|s| ['--scope',s]})
    ARGV << '--verify-web' if packet['verify_web']==true
    ARGV << '--auto-resume' if packet['auto_resume']==true
    ARGV.push('--max-wait',packet['max_wait']) if packet['max_wait']
    job,state=initial_checkpoint('run')
  end
  if packet['slide_source']
    raise 'Invalid PPTX request' unless packet['slide_runs'].is_a?(Hash) && images.empty? &&
        ((formats==['pptx'] && (items.empty? || (packet['indexed_slides'] && spool && items.size==1))) || (state['automatic'] && items.size==1))
    source=packet.fetch('slide_path')
    raise 'Invalid PPTX path' unless File.file?(source) && !File.symlink?(source)
    deck=source
    raise '원본이 변경되었습니다. 다시 제출하세요.' unless File.size(deck)<=512*1024*1024 && Digest::SHA256.file(deck).hexdigest==packet['slide_source']
    if state['automatic']
      state['deck_digest']=packet['slide_source']
      state['deck_runs']=packet['slide_runs']
    else
      state['slide_source']=packet['slide_source']
      state['slide_runs']=packet['slide_runs']
      state['project']='PPTX · 텍스트 편집'
    end
  end
  folder=ENV.fetch('LIDRELAY_FOLDER','')
  parent=ENV.fetch('LIDRELAY_PARENT','')
  raise '프로젝트를 찾을 수 없습니다.' unless folder.empty? || catalog['folders'].key?(folder)
  options=JSON.parse(ENV.delete('LR_WORK_OPTIONS') || '{}')
  fork=options['fork']==true
  raise ArgumentError if fork && parent.empty?
  if !parent.empty?
    parent_lock=File.open(File.join(review_dir(parent),'run.lock'),File::RDWR|File::CREAT,0600)
    raise '이전 작업이 실행 중입니다.' unless parent_lock.flock(File::LOCK_EX|File::LOCK_NB)
    db=catalog
    root=db['runs'].fetch(parent)
    raise '최신 작업을 새로고침해 주세요.' unless (fork || db['runs'].select{|_,r|r==root}.keys.max==parent) && db['threads'].fetch(root)['folder']==folder && !db['threads'][root]['trashed_at']
    raise '종료된 작업만 이어갈 수 있습니다.' unless snapshot(parent)['finished']
  end
  reference=JSON.parse(ENV.delete('LIDRELAY_ARTIFACT') || 'null')
  parent=artifact_base(db,parent,folder,reference) if reference
  if (bundle=ENV.delete('LIDRELAY_SOURCE'))
    raise '새 작업으로 소스 폴더를 제출하세요.' unless parent.empty? && state['automatic'] && !packet['slide_source']
    raise 'Invalid folder snapshot' unless File.realpath(bundle).start_with?(File.realpath(BASE)+'/input-') && !File.symlink?(bundle) && File.size(bundle)<=32*1024*1024
    raw=File.binread(bundle)
    sources=JSON.parse(raw)
    raise '소스 목록을 확인하세요.' unless sources.is_a?(Hash) && sources.size.between?(1,2000) &&
      sources.all?{|p,v|safe_path?(p) && v.is_a?(String) && !v.include?("\0") && !SECRET.match?(v)} && sources.values.sum(&:bytesize)<=12*1024*1024
    state.delete('automatic')
    state.merge!('kind'=>'run','next'=>0,'original'=>sources,'files'=>sources.dup,'project'=>'소스 폴더','scopes'=>[])
    state['info'].merge!('mode'=>'run','max_cycles'=>CYCLE_LIMITS.fetch(state['profile']),'base_commit'=>Digest::SHA256.hexdigest(raw))
  end
  id=state['info']['run_id']
  FileUtils.mkdir_p(File.dirname(job))
  token=ENV.delete('LIDRELAY_RECEIPT')
  if token && token.match?(/\A[0-9a-fA-F-]{32,64}\z/)
    File.open(File.join(BASE,'receipts',token+'.run'),'wx',0600){|f| f.write(id); f.fsync}
  end
  Dir.mkdir(job,0700)
  dir=File.join(job,'refs')
  Dir.mkdir(dir,0700)
  if deck
    copy=File.join(dir,'original.pptx')
    FileUtils.copy_file(deck,copy)
    raise 'PPTX changed during copy' unless Digest::SHA256.file(copy).hexdigest==packet['slide_source']
  end
  if spool
    items.each do |e|
      src=File.join(spool,e['id'])
      raise 'Invalid extract' unless File.realpath(src)==src && File.file?(src) && File.size(src)==e['size'] && Digest::SHA256.file(src).hexdigest==e['stored']
      File.link(src,File.join(dir,e['id']))
    end
    state['indexed_refs']=true
  end
  blobs.each_with_index {|b,i| File.binwrite(File.join(dir,"V#{i+1}.jpg"),b)}
  manifest=JSON.generate({'items'=>items,'images'=>images,'omitted'=>packet['omitted']})
  File.binwrite(File.join(dir,'manifest.json'),manifest)
  state['refs_digest']=Digest::SHA256.hexdigest(manifest)
  state['info']['references']={'ids'=>items.map {|e| e['id']},'visuals'=>images.map {|e| [e['id'],e['source']]},'omitted'=>packet['omitted']}
  begin
    state=continue_project(state,job,parent,packet['request'],reference) unless parent.empty?
    notes = Array(packet['attachment_notes'])
    state['info']['attachment_notes'] = notes unless notes.empty?
    Mission.configure(state,options)
    PlatformChecks.inherit_images(state,job,parent) unless parent.empty?
    if fork
      state['forked_from']=state.delete('parent_run') || parent
      state['info'].delete('parent_run')
    else
      state.delete('forked_from')
    end
    state['base_artifact']=reference if reference
    state['turn_text']=packet['request']
    RunPermission.set(state,ENV.delete('LIDRELAY_PERMISSION') || 'manual')
    state['turn_files']=items.map{|e|e['name']}.take(64)
    state['turn_files'].unshift("소스 폴더 · #{sources.size}개") if bundle
    state['folder_id']=folder
    state['info']['status']='queued'
    write_checkpoint(job,state)
    ensure_registered(state,folder)
  rescue StandardError
    FileUtils.remove_entry_secure(job)
    raise
  end
  parent_lock.close if parent_lock
  puts "RUN_ID #{id}"
  STDOUT.flush
  raise "Worker launch failed. Run #{INSTANCE} resume #{id}" unless Host.launch('lidrelay.rb','resume',id)
  puts "#{INSTANCE} status #{id}"
end
if __FILE__==$PROGRAM_NAME
  begin
    receive_reference_job
  rescue StandardError=>e
    warn clean_note(e.message,250)
    exit 1
  end
end
