# Only the current turn can change the requested deliverables.
require_relative 'general-route'
module Deliverables
  VERIFY_MEDIA = <<~PYTHON.freeze
    import sys, subprocess, wave, zipfile
    from pathlib import Path
    from PIL import Image
    from pypdf import PdfReader
    for name in sys.argv[1:]:
        ext = Path(name).suffix.lower()[1:]
        if ext == "pdf":
            pdf = PdfReader(name, strict=False)
            if not len(pdf.pages):
                raise ValueError("empty PDF")
        elif ext in ("mp3", "mp4"):
            mime = subprocess.check_output(["/usr/bin/file", "-b", "--mime-type", name], text=True).strip()
            allowed = {"mp3": {"audio/mpeg"}, "mp4": {"video/mp4", "audio/mp4", "application/mp4"}}
            if mime not in allowed[ext]:
                raise ValueError("unexpected media type")
        elif ext == "wav":
            with wave.open(name, "rb") as audio:
                if audio.getnframes() < 1 or not audio.readframes(1):
                    raise ValueError("empty WAV")
        elif ext in ("zip", "pptx", "docx", "xlsx"):
            with zipfile.ZipFile(name) as archive:
                entry = {"pptx": "ppt/presentation.xml", "docx": "word/document.xml", "xlsx": "xl/workbook.xml"}.get(ext)
                if entry and entry not in archive.namelist():
                    raise ValueError("missing Office document")
        else:
            with Image.open(name) as image:
                if image.format.lower() != ("jpeg" if ext == "jpg" else ext):
                    raise ValueError("unexpected image format")
                image.verify()
  PYTHON
  module_function
  def requirements(text)
    text=text.to_s.gsub(%r{/(?:codex|claude|antigravity):[\w-]+}i,'').strip
    return {} unless text.match?(/만들|뽑|생성|작성|저장(?!된|되어)|출력|변환|내보내|그려|제작|바꿔|합쳐|\b(?:generate|create|make|export|convert|save|draw|produce|give)\b/i)
    return {} if GeneralRoute.formats(text)==['code']
    formats=GeneralRoute.named_outputs(text)
    %w[png jpg jpeg webp csv tsv json html gif wav mp3 mp4 zip].each do |ext|
      formats << ext if text.match?(/(?<![a-z0-9])#{ext}(?![a-z0-9])(?:\s*(?:파일|형식))?\s*(?:으로|로|를|을)?\s*(?:만들|생성|뽑|저장(?!된|되어)|출력|내보내|바꿔|변환)|(?:export|convert|save)[^.!?\n]{0,100}?\b(?:as|to)\s+(?:an?\s+)?#{ext}\b|(?:generate|create|make)\s+(?:an?\s+)?#{ext}\b/i)
    end
    if formats.empty? && text.match?(/(?:사진|이미지|그림)(?:을|를)?\s*(?:한\s*장\s*)?(?:만들|생성|뽑|그려)|(?:generate|create|draw)\s+(?:an?\s+)?(?:photo|image|picture)\b/i)
      formats=['image']
    end
    return {} if formats.empty?
    count=text[/(\d+)\s*개로\s*(?:만들|나눠|분리|저장|출력|생성)/,1]
    count ||= text[/\b(?:create|generate|make|export)\s+(\d+)\s+(?:separate\s+)?(?:pdfs?|files?|documents?)\b/i,1]
    count ||= '2' if text.match?(/두\s*개로|두\s*파일로|\btwo\s+(?:separate\s+)?(?:pdfs?|files?|documents?)\b/i)
    raise ArgumentError,'한 요청에 결과 파일은 최대 20개입니다.' if count.to_i>20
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
