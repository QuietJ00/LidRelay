# Only expose the top-level answer prefix. Tool payloads, CLI events, thinking
# blocks and review notes never become user-visible previews.
module AnswerStream
  module_function

  def preview(raw)
    m=raw.match(/\A\s*\{\s*"tool"\s*:\s*"answer"\s*,\s*"summary"\s*:\s*"((?:[^"\\]|\\.)*)/m)
    return unless m
    text=m[1].sub(/\\u[0-9A-Fa-f]{0,3}\z/,'')
    clean_note(JSON.parse('["'+text+'"]').first,48000)
  rescue JSON::ParserError
    nil
  end

  def read(path,final: false)
    return if !File.file?(path) || File.symlink?(path) || File.size(path)>8*1024*1024
    raw=+''
    result=nil
    File.foreach(path) do |line|
      next unless line.end_with?("\n")
      event=JSON.parse(line) rescue nil
      next unless event.is_a?(Hash)
      if event['type']=='result' && !event['is_error']
        result=event['result']
      elsif event['type']=='stream_event' && event.dig('event','delta','type')=='text_delta'
        raw<<event.dig('event','delta','text').to_s if raw.bytesize<200000
      end
    end
    return result if final
    preview(raw)
  rescue SystemCallError,TypeError
    nil
  end

  def current(s)
    row=Array(s.dig('info','stages')).last
    return unless s['kind']=='agent' && !s['finished'] && s.dig('info','status')=='running'
    return unless row && row['status']=='running' && row['stage']=='도구 선택' && row['provider_attempted']=='CLAUDE'
    path=File.join(BASE,'runs',s['info']['run_id'],"agent-#{s['info']['stages'].size}.out")
    read(path)
  end
end
