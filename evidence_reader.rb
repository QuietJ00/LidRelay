require 'stringio'

# Use only the run's immutable extracts. Never follow paths from a model or
# serve content from the mutable shell workspace.
module EvidenceReader
  module_function
  GUIDE=<<~TEXT
    For precise citations, use {"tool":"read","id":"R1","line":1,"summary":"..."} to read numbered lines from a reference. Continue at nextLine when truncated. For broad analysis enumerate references.json beyond the initial index, use shell to aggregate full data, and re-query truncated outputs. Cite claims as @R1:L12 using actual extract lines. Never equate extraction or delivery to reading.
  TEXT

  def manifest(s,job)
    file=File.join(job,'refs','manifest.json')
    raise '자료 경로 오류' unless File.realpath(file)==file
    raw=File.binread(file)
    raise '자료가 변경됐습니다.' unless Digest::SHA256.hexdigest(raw)==s['refs_digest']
    JSON.parse(raw)
  end

  def extract(job,item)
    return yield StringIO.new(item.fetch('text').b) unless item['stored']
    path=File.join(job,'refs',item.fetch('id'))
    raise '자료 경로 오류' unless File.realpath(path)==path
    File.open(path,File::RDONLY|File::NOFOLLOW) do |io|
      digest=Digest::SHA256.new
      while (chunk=io.read(65536)); digest.update(chunk); end
      raise '자료가 변경됐습니다.' unless digest.hexdigest==item['stored']
      io.rewind
      yield io
    end
  end

  def read(s,job,id,line,limit=5400)
    raise ArgumentError unless /\AR[1-9]\d{0,3}\z/.match?(id.to_s) && line.is_a?(Integer) && line.between?(1,10000000)
    item=manifest(s,job).fetch('items').find{|r|r['id']==id}
    raise '자료를 찾을 수 없습니다.' unless item
    rows=[]
    size=0
    more=nil
    extract(job,item) do |io|
      number=1
      continuation=false
      while (part=io.gets("\n",65536))
        first=!continuation
        continuation=!part.end_with?("\n") && !io.eof?
        if first && number>=line
          text=clean_note(part.chomp,limit)
          if !rows.empty? && (size+text.bytesize>limit || rows.size>=160)
            more=number
            break
          end
          text=text.byteslice(0,limit).scrub('')+'…' if text.bytesize>limit || continuation || part.chomp.bytesize>limit
          rows<<"#{number}  #{text}"
          size+=text.bytesize
        end
        number+=1 unless continuation
      end
    end
    raise '해당 줄에 추출된 텍스트가 없습니다.' if rows.empty?
    {name:clean_note(item['name'],200),id:id,line:line,nextLine:more,text:rows.join("\n")}
  end

  def citations(s,text)
    return [] unless s['refs_digest']
    ids=Array(s.dig('info','references','ids'))
    text.to_s.scan(/@(R[1-9]\d{0,3}):L([1-9]\d{0,7})\b/).uniq.select{|id,n|ids.include?(id) && n.to_i<=10000000}.take(32).map{|id,n|"#{id}:L#{n}"}
  end

  # One bounded pass for explicit full reviews. A delivered page and a
  # model-reported observation are tracked separately, neither proves accuracy.
  def gaps(s,summary)
    return unless s['refs_digest'] && !s['coverage_retry']
    return unless (s['turn_text'] || s['task']).to_s.match?(/전체|모든|전수|빠짐없이|전부|\b(?:all|every|complete|entire)\b/i)
    refs=Array(s.dig('info','references','ids'))
    cited=citations(s,summary).map{|ref|ref.split(':').first}
    seen=Array(s.dig('info','stages')).flat_map{|r|Array(r['inspected'])}.map{|v|v[/R\d+/]}
    visuals=Array(s.dig('info','references','visuals'))
    missing=refs-cited-seen-visuals.map{|_,source|source.to_s.split.first}
    noted=Array(s['observed_visuals'])
    pages=visuals.map(&:first)-noted
    return if missing.empty? && pages.empty?
    {'uncited'=>missing.take(48),'visuals_without_notes'=>pages.take(12)}
  end

  def api(req)
    run=req.fetch('thread')
    s=snapshot(run)
    db=catalog
    root=db['runs'].fetch(run)
    raise '삭제된 작업입니다.' if db.dig('threads',root,'trashed_at')
    {extract:read(s,File.join(BASE,'runs',run),req.fetch('id'),Integer(req.fetch('line'),10),24000)}
  end
end
