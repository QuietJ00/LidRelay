ENV['PATH']=[File.join(Dir.home,'.local/bin'),'/opt/homebrew/bin','/usr/local/bin','/usr/bin','/bin','/usr/sbin','/sbin'].join(':')
ENV['LANG']=ENV['LC_ALL']='en_US.UTF-8'
Encoding.default_external=Encoding::UTF_8
require_relative 'lidrelay'
require_relative 'menu-review'
def dispatch_next(root)
  db=catalog
  parent=thread_head(db,root)
  s=snapshot(parent)
  return :wait unless s['finished']
  return :blocked if %w[needs_user failed interrupted awaiting_action agent_denied].include?(run_display_status(s))
  return :wait if parent[4,15]>=Time.now.utc.strftime('%Y%m%d-%H%M%S')
  lock=File.open(File.join(BASE,'runs',parent,'run.lock'),'a',0600)
  return :wait unless lock.flock(File::LOCK_EX|File::LOCK_NB)
  lock.close
  entry=edit_inbox(root) do |rows|
    consumed=Array(s['steering']).map{|item|item['id']}
    removed=rows.select{|r|consumed.include?(r['id'])}
    remember_requests(root,removed.map{|r|r['request']})
    rows.reject!{|r|consumed.include?(r['id'])}
    r=rows.first
    if r && r['state']=='waiting'
      r['state']='sending'
      r
    end
  end
  return :stop unless entry
  packet={requestID:entry["request"],text:entry['text'],profile:entry['profile'],format:'auto',autoResume:entry['resume'],files:[],preview:false,
          folderID:db['threads'].fetch(root)['folder'],parentID:parent}
  begin
    out,_,status=Open3.capture3(File.join(BASE,'doc-runtime/bin/python'),'-I','-B',File.join(BASE,'menu-submit.py'),stdin_data:"MP2 "+JSON.generate(packet)+"\n")
    result=JSON.parse(out)
    sent=status.success? && RUN_PATTERN.match?(result['id'].to_s)
  rescue StandardError
    sent=false
  end
  edit_inbox(root) do |rows|
    if sent
      remember_requests(root,[entry['request']])
      rows.reject!{|r|r['id']==entry['id']}
    else
      rows.first.merge!('state'=>'error','error'=>clean_note((result||{})['message'] || '접수 상태를 확인하세요.',160))
    end
  end
  sent ? :wait : :stop
ensure
  lock.close if lock && !lock.closed?
end
if __FILE__==$PROGRAM_NAME
  root=ARGV.fetch(0)
  File.open(inbox_path(root)+'.worker','a',0600) do |f|
    exit unless f.flock(File::LOCK_EX|File::LOCK_NB)
    loop do
      outcome=inbox(root).empty? ? :empty : dispatch_next(root)
      done=edit_inbox(root) do |rows|
        if outcome==:blocked
          rows.each{|r|r.merge!('state'=>'error','error'=>'이전 작업을 확인한 뒤 대기 요청을 복사하여 다시 제출하세요.')}
        end
        stop=rows.empty? || rows.first['state']=='error' || (outcome==:stop && rows.first['state']=='sending')
        f.flock(File::LOCK_UN) if stop
        stop
      end
      break if done
      sleep 4
    end
  end
end
