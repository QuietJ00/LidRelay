# Group is selected from the server catalogue, never from client-supplied paths.
def trash_stamp(db)
  entries=db['threads'].select{|_,t|t['trashed_at']}.sort.map do |root,t|
    [root,t['trashed_at'],db['runs'].select{|_,r|r==root}.keys.sort]
  end
  Digest::SHA256.hexdigest(JSON.generate(entries))
end

def empty_trash(req)
  locks=[]
  moved=[]
  committed=false
  staging=nil
  begin
    edit_catalog do |db|
      roots=db['threads'].select{|_,t|t['trashed_at']}.keys
      raise '휴지통이 변경됐습니다. 새로고침 후 다시 확인하세요.' unless !roots.empty? && req['stamp']==trash_stamp(db)
      paths=[]
      runs=File.join(BASE,'runs')
      raise '작업 경로 오류' unless File.realpath(runs)==runs
      roots.each do |root|
        ids=db['runs'].select{|_,r|r==root}.keys
        raise '작업 목록 오류' unless ids.include?(root) && ids.all?{|id|RUN_PATTERN.match?(id)}
        ids.each do |id|
          dir=File.join(runs,id)
          raise '작업 경로 오류' unless File.realpath(dir)==dir && File.directory?(dir)
          lock=File.open(File.join(dir,'run.lock'),File::RDWR|File::CREAT|File::NOFOLLOW,0600)
          locks<<lock
          raise '작업이 실행 중입니다.' unless lock.flock(File::LOCK_EX|File::LOCK_NB)
          s=snapshot(id)
          raise '진행 중인 작업은 비울 수 없습니다.' unless s.dig('info','run_id')==id && (s['finished'] || %w[failed interrupted].include?(s.dig('info','status'))) && !s['pending'] && !s['authorized'] && !s['inflight']
          paths<<dir
        end
        raise '대기 요청을 확인하세요.' unless inbox(root).empty?
        dir=conversation_dir(db,root)
        if File.exist?(dir)
          raise '결과 경로 오류' unless File.realpath(dir)==dir && File.directory?(dir)
          raise '결과 폴더에 별도 파일이 있습니다. 먼저 확인하세요.' unless Dir.children(dir).all? do |name|
            name=='.DS_Store' || (ids.include?(name[0,26]) && name[26..-1].match?(/\A(?:-[a-z_]+-[a-f0-9]+)?\z/) && !File.symlink?(File.join(dir,name)))
          end
          paths<<dir
        end
        db['threads'].delete(root)
        ids.each{|id|db['runs'].delete(id)}
      end
      staging=Dir.mktmpdir('empty-trash-',BASE)
      paths.each_with_index do |path,i|
        dest=File.join(staging,i.to_s)
        File.rename(path,dest)
        moved<<[path,dest]
      end
    end
    committed=true
    FileUtils.remove_entry_secure(staging)
    {ok:true}
  ensure
    unless committed
      moved.reverse_each{|path,dest|File.rename(dest,path)}
      Dir.rmdir(staging) if staging && Dir.empty?(staging)
    end
    locks.each(&:close)
  end
end
