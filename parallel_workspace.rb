# Helpers edit independent in-memory copies of bounded source excerpts.
# Only the ordinary implementation step can turn proposals into real edits.
module ParallelWorkspace
  module_function
  MAX=12_000
  def catalog(s)
    s['files'].to_h.keys.select{|path|safe_path?(path)}.first(120)
  end

  def partition(s,plan,tasks,data)
    assignments=Array(plan['assignments']).grep(Hash)
    allowed=catalog(s)
    tasks.to_h do |key,question|
      item=assignments.find{|a|a['provider']==key && a['question']==question}
      targets=Array(item && item['paths']).grep(String).uniq & allowed
      remaining=MAX
      files={}
      targets.first(4).each do |path|
        value=s['files'][path]
        next unless value.is_a?(String) && value.bytesize<=remaining && !SECRET.match?(value)
        files[path]=value.dup.freeze
        remaining-=value.bytesize
      end
      [key,files.empty? ? data : data.merge('workspace'=>files.freeze)]
    end
  end

  def edits(data,result)
    base=data['workspace']
    return {} unless base && result['edits'].is_a?(Array)
    candidate=base.dup
    result['edits'].first(6).each do |edit|
      next unless edit.is_a?(Hash)
      key,old,replacement=edit.values_at('path','old','new')
      next unless candidate.key?(key) && old.is_a?(String) && replacement.is_a?(String)
      next if old.empty? || old.bytesize>3000 || replacement.bytesize>3000 || SECRET.match?(replacement) || replacement.include?("\0")
      text=candidate[key]
      start=text.index(old)
      next unless start && start==text.rindex(old)
      candidate[key]=text.sub(old){replacement}
    end
    candidate.reject{|key,v|v==base[key] || v.bytesize>MAX}
  end

  def merge(notes)
    proposals={}
    notes.each do |key,_,_,changes|
      changes.to_h.each{|path,text|(proposals[path]||=[])<<[key,text]}
    end
    conflicts=proposals.keys.select{|path|proposals[path].map(&:last).uniq.length>1}
    clean=proposals.reject{|k,_|conflicts.include?(k)}.transform_values{|rows|rows.first.last}
    {'candidates'=>clean,'conflicts'=>conflicts}
  end
end
