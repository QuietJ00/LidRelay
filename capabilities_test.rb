require 'minitest/autorun'
require 'tmpdir'
require 'fileutils'
require 'open3'
HOME_FIXTURE=File.realpath(Dir.mktmpdir)
ENV['HOME']=HOME_FIXTURE
FileUtils.mkdir_p(File.join(Dir.home,'.local/bin'))
%w[claude codex agy].each do |name|
  path=File.join(Dir.home,'.local/bin',name)
  File.write(path,"#!/bin/sh\necho '{\"summary\":\"checked\"}'\n")
  File.chmod(0700,path)
end
require_relative 'lidrelay'
Minitest.after_run {FileUtils.remove_entry_secure(HOME_FIXTURE)}

class CapabilitiesTest < Minitest::Test
  def setup
    FileUtils.rm_rf(BASE)
    FileUtils.mkdir_p(BASE)
    File.write(File.join(BASE,'projects.json'),JSON.generate(folders:{'abc'=>{name:'Project'}},threads:{},runs:{}))
    @state={'profile'=>'balanced','info'=>{'run_id'=>'fixture'},'task'=>'/team /fixture analyse'}
    @guide="---\nname: fixture\ndescription: Fixture guide\n---\nExample."
  end

  def api(action,params)
    Capabilities.api({'revision'=>Capabilities.api({})[:revision],'action'=>action}.merge(params))
  end

  def test_scope_and_integrity
    original=Capabilities.api({})[:revision]
    item=api('import','body'=>@guide)[:skills].first
    refute item.key?('path')
    assert_raises(Capabilities::Error) { Capabilities.api('action'=>'import','revision'=>original,'body'=>@guide) }
    api('save','scope'=>'abc','policy'=>Capabilities.defaults.merge('enabled'=>[item['id']]))
    assert_empty Capabilities.skills(@state,'CLAUDE',{})
    s=@state.merge('folder_id'=>'abc','info'=>{'run_id'=>'new'})
    row={}
    assert_includes Capabilities.skills(s,'CLAUDE',row),'Example.'
    assert_equal ['fixture'],row['skills']
    assert_empty Capabilities.skills(s,'CODEX',{},10)
    assert_includes Capabilities.skills(s.merge('task'=>'fixture'),'CODEX',{}),'Example.'
    api('import','body'=>@guide+' changed')
    assert_empty Capabilities.skills(s,'CLAUDE',{})
    api('save','scope'=>'abc','policy'=>nil)
    assert_empty Capabilities.api({})[:policies]
    assert_raises(Capabilities::Error) {api('import','body'=>"---\nname: ../foo\n---\n")}
  end

  def test_plugin_catalog_and_provider_specific_selection
    plugins=%w[.claude/plugins/synced/account/package/skills .codex/plugins/cache/store/package/1.2/skills .codex/plugins/cache/store/package/1.10/skills]
    paths=plugins.map{|root|File.join(Dir.home,root,'fixture','SKILL.md')}
    paths.each{|path|FileUtils.mkdir_p(File.dirname(path));File.write(path,@guide)}
    items=Capabilities.api({})[:skills]
    assert_equal %w[CLAUDE CODEX],items.map{|item|item['provider']}.sort
    assert_includes Capabilities.inventory.map{|x|x['path']},paths.last
    api('save','scope'=>'','policy'=>Capabilities.defaults.merge('enabled'=>items.map{|x|x['id']}))
    scoped=@state.merge('task'=>'/codex:fixture review','info'=>{'run_id'=>'plugin-fixture'})
    assert_empty Capabilities.skills(scoped,'CLAUDE',{})
    assert_includes Capabilities.skills(scoped,'CODEX',{}),'Example.'
    assert_includes Capabilities.skills(scoped.merge('task'=>'/fixture'),'CLAUDE',{}),'Example.'
  ensure
    paths.to_a.each{|path|FileUtils.rm_f(path)}
  end

  def test_limits_and_actual_workers
    assert_equal [0,2,4], %w[economy balanced deep].map{|p|Delegation.count(@state.merge('profile'=>p))}
    assert_equal 0,Delegation.count(@state.merge('task'=>'hello'))
    row={}
    notes=Delegation.run(@state,row,'CLAUDE',BASE,['default','low'])
    assert_equal 2,row['helpers']['completed']
    assert_includes notes,'checked'
    assert_equal notes,Delegation.run(@state,{},'CLAUDE',BASE,['default','low'])
    assert_empty Delegation.run(@state.merge('next'=>2),{},'CLAUDE',BASE,['default','low'])
    assert_equal 2,Dir.glob(File.join(BASE,'helper-*.out')).size
  end

  def test_browser_binding
    bin=File.join(BASE,'browser-runtime/bin')
    FileUtils.mkdir_p(bin)
    File.symlink('/usr/bin/true',File.join(bin,'python'))
    api('save','scope'=>'','policy'=>Capabilities.defaults.merge('browser'=>true))
    File.write(File.join(BASE,'test.html'),'ok')
    request={'tool'=>'browser','file'=>'test.html','steps'=>[{'click'=>'button'}]}
    action=AgentExtensions.pending(@state,request,BASE)['action']
    assert_equal action,AgentExtensions.canonical(@state,action,BASE)
    File.write(File.join(BASE,'test.html'),'changed')
    refute_equal action,AgentExtensions.canonical(@state,action,BASE)
    assert_raises(ArgumentError) {AgentExtensions.canonical(@state,request.merge('file'=>'../test.html'),BASE)}
    assert_raises(ArgumentError) {AgentExtensions.canonical(@state,request.merge('steps'=>[{'eval'=>'bad'}]),BASE)}
  end

  def test_extension_failures_are_isolated
    File.write(File.join(BASE,'capabilities.json'),'{')
    assert_equal 'off',Capabilities.policy(@state)['team']
    assert @state['capability_warning']
    assert_empty AgentExtensions.instructions(@state)
    req={'tool'=>'mcp','server'=>'missing','name'=>'tools/list','arguments'=>{}}
    assert_raises(ArgumentError) {AgentExtensions.pending(@state,req,BASE)}
    assert AgentExtensions.call(@state,req,BASE,BASE)['not_started']
  end

  def test_connector
    script=File.join(BASE,'fixture.py')
    File.write(script,<<~PY)
      import sys,json
      for line in sys.stdin:
          req=json.loads(line)
          if "id" not in req: continue
          r={"protocolVersion":"2025-03-26"} if req["id"]==1 else {"content":[{"type":"text","text":"ok"}],"tools":[{"name":"read"},{"name":"extra"}]}
          print(json.dumps({"id":req["id"],"result":r,"jsonrpc":"2.0"}),flush=True)
    PY
    path=File.join(BASE,'mcp-servers.json')
    config={'command'=>'/usr/bin/python3','args'=>[script],'tools'=>['read']}
    File.write(path,JSON.generate(mcpServers:{fixture:config}))
    File.chmod(0600,path)
    id=Capabilities.api({})[:servers].first['id']
    api('save','scope'=>'','policy'=>Capabilities.defaults.merge('servers'=>[id]))
    FileUtils.cp('extension_tools.py',BASE)
    req={'tool'=>'mcp','server'=>'fixture','name'=>'read','arguments'=>{}}
    assert_raises(ArgumentError){AgentExtensions.pending(@state,req.merge('name'=>'extra'),BASE)}
    %w[read tools/list].each do |name|
      action=AgentExtensions.pending(@state,req.merge('name'=>name),BASE)['action']
      refute RunPermission.automatic?(@state,action)
      file=File.join(BASE,'request.json')
      File.write(file,JSON.generate(action))
      out,err,status=Open3.capture3('/usr/bin/python3','-I','-B',File.join(BASE,'extension_tools.py'),file)
      assert status.success?,err
      assert_includes out,name=='read' ? 'ok' : 'read'
      refute_includes out,'extra'
    end
    File.write(script,"raise SystemExit(1)\n")
    _,msg,status=Open3.capture3('/usr/bin/python3','-I','-B',File.join(BASE,'extension_tools.py'),File.join(BASE,'request.json'))
    assert_equal 78,status.exitstatus,msg
    File.chmod(0644,path)
    assert_empty AgentExtensions.available(@state)
  end
end
