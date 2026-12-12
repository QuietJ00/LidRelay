# Only the current turn can change the requested deliverables.
require_relative 'general-route'
module Deliverables
  VERIFY_MEDIA = <<~'PYTHON'.freeze
    import sys, subprocess, wave, zipfile, re
    from pathlib import Path
    from PIL import Image
    from pypdf import PdfReader
    files=sys.argv[1:]
    count=int(files.pop(0)) if files and files[0].isdigit() else 0
    samples=[]
    seen=set()
    solutions=set()
    for name in files:
        ext = Path(name).suffix.lower()[1:]
        if ext == "pdf":
            pdf = PdfReader(name, strict=False)
            if not len(pdf.pages):
                raise ValueError("empty PDF")
            samples.append(f"{name}: {len(pdf.pages)} pages")
            if len(pdf.pages)>300:
                raise ValueError("PDF review limit 300 pages")
            import pypdfium2 as pdfium
            rendered=pdfium.PdfDocument(name)
            blanks=[]
            for number, page in enumerate(rendered):
                w,h=page.get_size()
                bitmap=page.render(scale=320/max(w,h))
                image=bitmap.to_pil().convert("L")
                if image.getextrema()[0] == image.getextrema()[1]:
                    blanks.append(number+1)
                bitmap.close()
                page.close()
            rendered.close()
            if len(blanks)==len(pdf.pages):
                raise ValueError("PDF has no visible content")
            if blanks:
                samples.append(f"Check possibly intentional blank pages {blanks[:10]}")
            if count:
                for page in pdf.pages:
                    text=page.extract_text() or ""
                    for label, num in re.findall(r"(?m)^\s*(문제|해설)\s*([0-9]+)(?![0-9])",text):
                        (seen if label=="문제" else solutions).add(int(num))
            for index in sorted({0, len(pdf.pages)//2, len(pdf.pages)-1}):
                page = pdf.pages[index]
                samples.append(str(index+1)+" "+(page.extract_text() or "")[:400])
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
    for label, actual in (("문제",seen),("해설",solutions)):
        missing=sorted(set(range(1,count+1))-actual)
        if missing:
            print(label,"누락",missing[:20])
            sys.exit(2)
    print("\n".join(samples))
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
    # Accept an explicit output declaration or a complete imperative, never a noun prefix.
    count=text[/(?:pdf|docx|pptx|xlsx|결과물)\s*(?:파일|문서)?\s*정확히\s*(\d+)\s*개(?:야|입니다)?(?=[.!\n]|$)/i,1]
    count ||= text[/(?:pdf|docx|pptx|xlsx|결과물)\s*(?:파일|문서)?\s*(?:정확히|총)?\s*(\d+)\s*개(?:를|로)?\s*(?:만들어|생성해|출력해|제작해|작성해|내보내)\s*(?:줘|주세요|주십시오|라)?(?=[.!?\n]|$)/i,1]
    count ||= text[/(\d+)\s*개로\s*(?:만들|나눠|분리|저장|출력|생성)/,1]
    count ||= text[/\b(?:create|generate|make|export)\s+(\d+)\s+(?:separate\s+)?(?:pdfs?|files?|documents?)\b/i,1]
    count ||= '2' if text.match?(/두\s*개로|두\s*파일로|\btwo\s+(?:separate\s+)?(?:pdfs?|files?|documents?)\b/i)
    raise ArgumentError,'한 요청에 결과 파일은 최대 20개입니다.' if count.to_i>20
    result={'formats'=>formats.uniq,'count'=>[count.to_i,formats.uniq.size].max}
    questions=text[/(?:신규|예상|새로운|새)\s*(?:연습)?문제\s*(?:정확히|총)?\s*(\d+)\s*(?:문제|개|문항)/,1].to_i
    result['questions']=questions if questions.between?(1,500) && formats.include?('pdf')
    result['solutions']=true if result['questions'] && text.match?(/해설|풀이/) && !text.match?(/(?:해설|풀이)\s*(?:없이|제외|생략)/)
    result['exact']=true if count && text.match?(/정확히|exactly/i)
    names=text.scan(/(?:파일명|filename)\s*[:：]\s*([\p{L}\p{N}_. -]+\.(?:pdf|docx|pptx|xlsx|png|jpg))(?=\s|$)/i).flatten.uniq
    result['names']=names unless names.empty?
    result
  end

  def separate?(r)
    r.any? && (r['questions'] || r['names'] || r['count']>r['formats'].size || (r['formats']-DOC_TYPES).any?)
  end

  def validate!(r,names)
    return if r.nil? || r.empty?
    raise ArgumentError,'정확한 파일 개수를 확인하세요.' if r['exact'] && names.uniq.size!=r['count']
    raise ArgumentError,'지정한 파일명을 사용하세요.' unless (Array(r['names'])-names.map{|n|File.basename(n)}).empty?
    exts=names.uniq.map{|n|File.extname(n).downcase.delete_prefix('.')}
    matches=lambda{|fmt,ext| fmt=='image' ? %w[png jpg jpeg webp gif].include?(ext) : (fmt==ext || (%w[jpeg jpg].include?(fmt) && %w[jpeg jpg].include?(ext)))}
    wanted=r.fetch('formats')
    unless wanted.all?{|f|exts.any?{|e|matches.call(f,e)}} && exts.count{|e|wanted.any?{|f|matches.call(f,e)}}>=r.fetch('count')
      raise ArgumentError,"요청한 결과 파일이 부족합니다. #{wanted.join(', ')} · #{r['count']}개"
    end
  end
end
