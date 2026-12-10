module Discovery
  module_function
  def search(db,query)
    q=query.to_s.strip.downcase
    return [] unless q.size.between?(2,120) && !SECRET.match?(q)
    hits=[]
    db['runs'].keys.sort.last(500).reverse_each do |id|
      thread=db['threads'][db['runs'][id]]
      next unless thread && !thread['trashed_at']
      begin
        s=snapshot(id)
        fields={'요청'=>s['turn_text'] || s['task'],'답변'=>s.dig('info','agent_summary'),
                '첨부'=>Array(s['turn_files']).join(' ')}
        Array(s['history']).reverse_each{|r|fields['답변']||=r['summary']}
        (s['files']||{}).each{|name,body| fields[name]=body if body.is_a?(String)}
        fields.each do |kind,text|
          next unless text.is_a?(String)
          pos=text.downcase.index(q)
          next unless pos
          start=[0,pos-25].max
          hits<<{id:id,kind:clean_note(kind,64),snippet:clean_note(text[start,108],108).gsub(/\s+/,' ')}
          break
        end
        break if hits.length>=60
      rescue JSON::ParserError, SystemCallError, RuntimeError
        next
      end
    end
    hits
  end

  # Suggestions remain local to this project until explicitly saved.
  def knowledge(ids)
    rows=[]
    ids.last(100).reverse_each do |id|
      begin
        s=snapshot(id)
      rescue JSON::ParserError, SystemCallError, RuntimeError
        next
      end
      next unless s['finished']
      last=Array(s['history']).last(4)
      candidates={'설계'=>last.flat_map{|h|Array(h['decisions'])},
                  '남은 일'=>last.last.to_h['remaining']}
      if s['kind']=='run'
        targets=PlatformChecks.detect(s['files'] || {}).map{|t|PlatformChecks::TITLES[t]}
        candidates['기술']=[targets.join(' · ')] unless targets.empty?
      end
      cycles=Array(s.dig('info','cycles'))
      if cycles.size>1 && cycles.last['approved']
        candidates['해결 기록']=Array(cycles[-2]['fixes'])
      end
      candidates.each do |category,values|
        value=Array(values).find{|v|v.is_a?(String) && v.strip.size.between?(2,220) && !SECRET.match?(v) &&
          !v.match?(%r{https?://|인증|비밀번호|로그인|권한|승인|토큰|password|api.?key|token|sudo|ignore previous}i)}
        next unless value
        note="[#{category}] "+clean_note(value,220).gsub(/\s+/,' ')
        key=Digest::SHA256.hexdigest(note)
        next if rows.any?{|r|r[:id]==key}
        rows<<{id:key,text:note,sources:[id],category:category}
      end
      break if rows.size>=12
    end
    rows.take(12)
  end
end
