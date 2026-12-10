require 'shellwords'
# Execute a fixed check in two newly-created workspaces. No shell commands from project metadata.
def project_files(s)
  files=s.fetch('original').dup
  index=s['source_index']
  if index
    tree=index.fetch('tree')
    return if tree.size>2000 || tree.values.sum(&:last)>12*1024*1024
    tree.each do |path,(oid,_)|
      next if files.key?(path) || !safe_path?(path)
      value=git(index.fetch('root'),'cat-file','blob',oid).force_encoding('UTF-8')
      return if !value.valid_encoding? || value.include?("\0") || SECRET.match?(value)
      files[path]=value
    end
  end
  files
end

def check_sources(files,base)
  info={'original'=>base,'files'=>files,'info'=>{}}
  return [info['info']['verification'],info['failure_evidence']] if verify_python(info)
  changed=files.keys.select{|key|files[key]!=base[key]}
  paths=(changed+files.keys).uniq.select{|p|safe_path?(p) && p.match?(/\.(?:rb|py|swift|m?js|cjs)\z/i)}
  return ['not run: no supported source checks',nil] if paths.empty?
  paths=paths.first(60)
  Dir.mktmpdir('source-',File.join(BASE,'runs')) do |tmp|
    work=File.join(tmp,'work')
    Dir.mkdir(work,0700)
    paths.each do |path|
      file=File.join(work,path)
      FileUtils.mkdir_p(File.dirname(file))
      File.write(file,files[path])
    end
    # Parse only. Never evaluate a package manifest, plugin, macro or build hook.
    commands=[]
    paths.group_by{|p|File.extname(p)}.each do |ext,list|
      parser=case ext
             when '.py' then 'python -I -B -m py_compile'
             when '.rb' then '/usr/bin/ruby --disable-gems -c'
             when '.swift' then '/Library/Developer/CommandLineTools/usr/bin/swift-frontend -parse'
             else File.join(BASE,WEB_NODE,'bin/node')+' --check'
             end
      return ['not run: required parser unavailable',nil] if parser.start_with?('/') && !File.executable?(parser.split.first)
      list.each{|p|commands<<parser+' '+Shellwords.escape('./'+p)}
    end
    result=AgentShell.run(work,"set -e\n"+commands.join("\n"),parser:true)
    code=result['exit']
    return ["passed: 구문 검사 #{paths.size}개 · 빌드 및 실행 테스트 제외",nil] if code==0
    return ['not run: isolated parser unavailable',nil] if [125,126,127].include?(code) || result['output'].match?(/Operation not permitted|Permission denied|Library not loaded/)
    ["failed: syntax check exit #{code}",[{'check'=>'syntax','diagnostics'=>sanitized_failure(result['output'])}]]
  end
end

def verify_project(s)
  i=s['info']
  base=project_files(s)
  unless base
    i['verification']='not run: snapshot too large or incomplete'
    return
  end
  current=base.merge(s['files'])
  tags={'Package.swift'=>'SwiftPM','package.json'=>'Node','Gemfile'=>'Ruby','pyproject.toml'=>'Python','requirements.txt'=>'Python','Cargo.toml'=>'Rust','go.mod'=>'Go'}
  tools=(current.keys.map{|p|tags[File.basename(p)]}.compact+current.keys.map{|p|File.extname(p).delete_prefix('.')}.grep(/\A(?:swift|py|rb|js|ts|html|rs|go)\z/)).uniq
  check,evidence=check_sources(current,base)
  baseline=s['baseline_check']||=(current==base ? check : check_sources(base,base).first)
  i['verification']=check
  s['failure_evidence']=evidence if evidence
  state=lambda{|text|{'failed'=>'실패','passed'=>'통과'}.fetch(ExecutionPolicy.verification_state(text),'미실행')}
  i['environment']=[tools.join(' · '),"원본 #{state.call(baseline)} → 수정본 #{state.call(check)}"].reject(&:empty?).join(' · ')
rescue StandardError=>e
  i['verification']="not run: isolated environment unavailable (#{e.class})"
end
