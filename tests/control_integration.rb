# Exercise the projects endpoint and the real runner without touching the user's
# history, provider accounts, tmux server or calling external services.
require 'tmpdir'
require 'fileutils'
require 'json'
require 'timeout'
require 'open3'
Dir.mktmpdir do |dir|
  ENV['HOME']=File.realpath(dir)
  base=File.join(Dir.home,'.local/share/lidrelay')
  id='dev-20000101-000000-abcdef'
  job=File.join(base,'runs',id)
  FileUtils.mkdir_p(job)
  FileUtils.cp(Dir.glob(File.expand_path('../*.rb',__dir__)),base)
  Dir.chdir(base) do
    fixture=<<~'RUBY'
      Object.send(:remove_const,:TOOLS); TOOLS=({'CLAUDE'=>File.join(BASE,'fixture')})
      def Host.tool(name); nil; end
    RUBY
    source=File.read('lidrelay.rb')
    raise 'Fixture entry point missing' unless source.lines.count{|line|line.chomp=='if __FILE__ == $PROGRAM_NAME'}==1
    File.write('lidrelay.rb',source.sub('if __FILE__ == $PROGRAM_NAME',fixture+"\nif __FILE__ == $PROGRAM_NAME"))
    File.write('fixture',<<~'SCRIPT')
      #!/usr/bin/ruby
      require 'json'
      STDOUT.sync=true
      text='{"tool":"answer","summary":"hello"}'
      puts JSON.generate(type:'stream_event',event:{delta:{type:'text_delta',text:text}})
      sleep 15 unless File.exist?(File.join(__dir__,'ready'))
      puts JSON.generate(type:'result',result:text)
    SCRIPT
    File.chmod(0700,'fixture')
    require File.join(base,'lidrelay')
    state={'version'=>1,'automatic'=>true,'profile'=>'economy','model_policy'=>ModelSettings.defaults['economy'],'info'=>{'run_id'=>id,'status'=>'queued','stages'=>[],'started_utc'=>utc}}
    setup_agent(state,'hello')
    write_checkpoint(job,state)
    edit_catalog{|db|register_thread(db,state,'')}
    call=lambda do |action,token|
      out,err,st=Open3.capture3('/usr/bin/ruby','menu-status.rb','projects',stdin_data:JSON.generate(action:action,thread:id,name:token))
      raise err unless st.success?
      JSON.parse(out)
    end
    poll=lambda do |&condition|
      Timeout.timeout(10){sleep 0.1 until condition.call(snapshot(id))}
    rescue Timeout::Error
      raise snapshot(id)['info'].inspect
    end
    pid=Process.spawn('/usr/bin/ruby','lidrelay.rb','resume',id)
    poll.call{|s| AnswerStream.current(s)=='hello'}
    token=snapshot(id).fetch('attempt_id')
    raise unless call.call('stopRun',token)=={}
    Process.wait(pid)
    raise unless RunControl.resumable?(snapshot(id))
    File.write('ready','')
    raise unless call.call('resumeRun',token)=={}
    poll.call{|s|s['finished']}
    raise unless snapshot(id).dig('info','agent_summary').include?('hello')
    raise unless call.call('stopRun',token)['error']
    manifest=JSON.generate(items:[{id:'R1',name:'sample',text:"first\n둘째"}])
    FileUtils.mkdir_p(File.join(job,'refs'))
    File.write(File.join(job,'refs','manifest.json'),manifest)
    state=snapshot(id)
    state['refs_digest']=Digest::SHA256.hexdigest(manifest)
    write_checkpoint(job,state)
    extract=lambda do
      input=JSON.generate(action:'extract',thread:id,id:'R1',line:'2')
      out,err,st=Open3.capture3('/usr/bin/ruby','menu-status.rb','projects',stdin_data:input)
      raise err unless st.success?
      JSON.parse(out)
    end
    reply=extract.call
    raise reply.inspect unless reply.dig('extract','text')=='2  둘째'
    edit_catalog{|db| db['threads'][db['runs'][id]]['trashed_at']=utc}
    raise unless extract.call['error']
    puts 'PASS cited extract and trash restriction'
    puts 'PASS isolated runner stream, stop, resume and stale request'
  end
end
