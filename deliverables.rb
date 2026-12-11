# Only the current turn can change the requested deliverables.
require_relative 'general-route'
module Deliverables
  VERIFY_MEDIA = <<~PYTHON.freeze
    import sys
    from pathlib import Path
    from PIL import Image
    from pypdf import PdfReader
    for name in sys.argv[1:]:
        ext = Path(name).suffix.lower()[1:]
        if ext == "pdf":
            pdf = PdfReader(name, strict=True)
            if not len(pdf.pages):
                raise ValueError("empty PDF")
        else:
            with Image.open(name) as image:
                if image.format.lower() != ("jpeg" if ext == "jpg" else ext):
                    raise ValueError("unexpected image format")
                image.verify()
  PYTHON
  module_function
  def requirements(text)
    text=text.to_s.gsub(%r{/(?:codex|claude|antigravity):[\w-]+}i,'').strip
    return {} unless text.match?(/만들|뽑|생성|작성|저장|출력|변환|내보내|그려|제작|바꿔|줘|주세요|\b(?:generate|create|make|export|convert|save|draw|produce|give)\b/i)
    return {} if GeneralRoute.formats(text)==['code']
    formats=GeneralRoute.named_outputs(text)
    %w[png jpg jpeg webp csv tsv json html svg gif wav mp3 mp4 zip].each do |ext|
      formats << ext if text.match?(/(?<![a-z0-9])#{ext}(?![a-z0-9])(?:\s*(?:파일|형식))?\s*(?:로|으로|만들|생성|뽑|파일로)|(?:as|to|generate|create|make|export)\s+(?:an?\s+)?#{ext}\b/i)
    end
    if formats.empty? && text.match?(/(?:사진|이미지|그림)(?:을|를)?\s*(?:한\s*장\s*)?(?:만들|생성|뽑|그려)|(?:generate|create|draw)\s+(?:an?\s+)?(?:photo|image|picture)\b/i)
      formats=['image']
    end
    return {} if formats.empty?
    count=text[/(\d{1,2})\s*(?:개(?:의)?\s*(?:파일|문서)|개로|files?\b)/i,1]
    count ||= '2' if text.match?(/(?:두|2)\s*(?:개로|개의?\s*(?:파일|문서)|파일로)|\btwo\s+(?:separate\s+)?(?:pdfs?|files?|documents?)\b/i)
    {'formats'=>formats.uniq,'count'=>[count.to_i,formats.uniq.size].max}
  end

  def separate?(r)
    r.any? && (r['count']>r['formats'].size || (r['formats']-DOC_TYPES).any?)
  end

  def validate!(r,names)
    return if r.nil? || r.empty?
    exts=names.uniq.map{|n|File.extname(n).downcase.delete_prefix('.')}
    matches=lambda{|fmt,ext| fmt=='image' ? %w[png jpg jpeg webp gif].include?(ext) : (fmt==ext || (%w[jpeg jpg].include?(fmt) && %w[jpeg jpg].include?(ext)))}
    wanted=r.fetch('formats')
    unless wanted.all?{|f|exts.any?{|e|matches.call(f,e)}} && exts.count{|e|wanted.any?{|f|matches.call(f,e)}}>=r.fetch('count')
      raise ArgumentError,"요청한 결과 파일이 부족합니다. #{wanted.join(', ')} · #{r['count']}개"
    end
  end
end
