# No request text, account information, paths or provider output in this cache.
module Routing
  module_function
  def cache
    path=File.join(BASE,'routing.json')
    File.open(path+'.lock',File::RDWR|File::CREAT,0600) do |lock|
      lock.flock(File::LOCK_EX)
      data=File.file?(path) ? JSON.parse(File.read(path)) : {}
      return data unless block_given?
      yield data
      File.write(path+'.tmp',JSON.generate(data),perm:0600)
      File.rename(path+'.tmp',path)
    end
  rescue StandardError
    {}
  end
  def quota(groups,requested)
    cache do |d|
      q=d['quota']||={}
      requested.each{|k|q.delete(k)}
      groups.each do |group|
        next unless ['Claude Code','Codex','Antigravity · Gemini'].include?(group[:title])
        now=Time.now.to_i
        rows=group[:rows].select{|r| r[:remaining].is_a?(Numeric) && r[:remaining].between?(0,100) && (!r[:reset] || r[:reset].to_i>now)}
        next if rows.empty?
        q[group[:key]]=[rows.map{|r|r[:remaining]}.min,([now+600]+rows.map{|r|r[:reset]}.compact.map(&:to_i)).min]
      end
    end
  end
  def record(row,phase)
    secs=(Time.parse(row['finished_utc'])-Time.parse(row['started_utc'])).round
    cache do |d|
      d['samples']=(Array(d['samples'])+[[row['model_requested'],phase,row['status']=='ok',secs,Time.now.to_i]]).last(120)
    end
  rescue StandardError
    nil
  end
  def quality(state,review)
    writers=Array(state['info']['stages']).select{|r| (state['kind']=='agent' || r['cycle']==state['info']['cycle']) && r['status']=='ok' && r['stage']!='독립 검토'}
    writer=writers.reverse.find{|r| %w[claude-plan-code codex-implement].include?(r['stage']) || ['명령 실행','답변'].include?(r['stage'])}
    return unless writer && writer['model_requested']
    cache do |data|
      data['reviews']=(Array(data['reviews'])+[[writer['model_requested'],review['review_ok']==true,Time.now.to_i]]).last(120)
    end
  end
  def rank(s,ix,allowed)
    data=cache
    phase=ix==4 ? 1 : ix
    task=s['task'].to_s
    target,reason=if ix==2
      s['visual_samples'] && !s['visual_samples'].empty? ? ['CODEX','렌더링 이미지 검토'] : [allowed.first,'독립 검토']
    elsif ix==1 && s.dig('info','cycle').to_i>1
      [Array(s['history']).reverse.find{|r|r['stage']=='codex-implement'}.to_h['actual'] || 'CODEX','수정 연속성']
    elsif ix==3 || ix==0
      [allowed.first,ix==3 ? '최종 판단' : '설계']
    elsif s['kind']=='document' || task.match?(/문서|보고서|교정|번역|요약|pptx|docx/i)
      ['CLAUDE','문서 작성']
    elsif task.match?(/이미지|디자인|스크린샷|레이아웃/i)
      ['CODEX','시각 자료']
    elsif ix==4 && task.length<75 && !task.match?(/개발|구현|코드|github|테스트|실행|수정/i)
      ['ANTIGRAVITY','짧은 요청']
    else
      ['CODEX','코드·도구']
    end
    notes={}
    now=Time.now.to_i
    order=allowed.sort_by do |p|
      model=s.fetch('model_policy').fetch(p)[phase][0]
      samples=Array(data['samples']).select{|m,i,_,_,t|m==model && ix==i && t>now-604800}.last(12)
      score=(p==target ? 3 : 0)-allowed.index(p)*0.25
      factors=[reason]
      demanding=task.length>500 || Array(s.dig('info','references','ids')).size>4 || s['smart_reason']=='complex'
      reviews=Array(data['reviews']).select{|m,_,t| m==model && t>now-604800}.last(12)
      if [0,1,4].include?(ix) && reviews.size>=2
        fraction=reviews.count{|r|r[1]}.to_f/reviews.size
        score+=(fraction-0.5)*(demanding ? 8 : 4)
        factors<<"검토 통과 #{(100*fraction).round}% (#{reviews.size}건)"
      end
      score-=2 if demanding && s['model_policy'][p][phase][1]=='low'
      if samples.size>=3
        rate=samples.count{|a|a[2]}.to_f/samples.size
        median=samples.map{|a|a[3]}.sort[samples.size/2]
        score-=(1-rate)*7+[median/60.0,demanding ? 0.5 : 4].min
        factors<<"최근 #{samples.size}회 성공 #{(rate*100).round}% · 중앙값 #{median}초"
      end
      left,expiry=data.dig('quota',p)
      if left && expiry>now
        score-=left.zero? ? 30 : (left<8 ? 5 : 0)
        factors<<"잔여 #{left}%"
      end
      notes[p]=factors.join(' · ')
      -score
    end
    # Only promote a provider already eligible for this phase. Never reinsert a writer.
    chosen = s.dig('model_policy', 'providers', phase)
    if chosen && order.include?(chosen)
      order = [chosen] + (order - [chosen])
      notes[chosen] = (['사용자 지정'] + notes[chosen].to_s.split(' · ').drop(1)).join(' · ')
    end
    [order,notes]
  rescue StandardError
    [allowed,{}]
  end
end
