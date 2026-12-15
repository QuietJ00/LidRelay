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
    import json, csv, warnings
    warnings.simplefilter("error", Image.DecompressionBombWarning)
    recheck=json.loads(files.pop(0)) if files and files[0].startswith("{") else {}
    samples=[]
    def sample(text,limit):
        if len(text)<=limit: return text
        n=max(1,limit//3)
        mid=(len(text)-n)//2
        return " … ".join([text[:n],text[mid:mid+n],text[-n:]])
    def office(name,ext,limit):
        if ext=="docx":
            from docx import Document
            doc=Document(name)
            body=[p.text for p in doc.paragraphs]
            body.extend(" | ".join(c.text for c in row.cells) for t in doc.tables for row in t.rows)
            return f"{len(doc.inline_shapes)} inline shapes, {len(doc.tables)} tables. "+sample("\n".join(body),limit)
        if ext=="pptx":
            from pptx import Presentation
            slides=Presentation(name).slides
            if not slides: raise ValueError("No slides")
            parts=[]
            for i,slide in enumerate(slides,1):
                text=" ".join(getattr(x,"text","") for x in slide.shapes)
                parts.append(f"slide {i} ({len(slide.shapes)} shapes) "+sample(text,max(30,limit//len(slides))))
            return "\n".join(parts)
        from openpyxl import load_workbook
        book=load_workbook(name,read_only=True,keep_links=False)
        parts=[]
        try:
            for sheet in book.worksheets:
                rows=[]
                for row in sheet.iter_rows(max_col=min(sheet.max_column or 48,48)):
                    if len(rows)>100000: break
                    cells=[str(c.value)[:160] for c in row if c.value is not None]
                    if any(c.data_type=="e" for c in row) and len(parts)<16:
                        parts.append(f"{sheet.title}: inspect error cell "+next(c.coordinate for c in row if c.data_type=="e"))
                    if cells: rows.append(" | ".join(cells)[:480])
                parts.append(sheet.title+" "+sample("\n".join(rows),max(60,limit//len(book.worksheets))))
        finally:
            book.close()
        return "\n".join(parts)
    budget=36000//max(1,len(files))
    previews=0
    excerpts={}
    visual_count=sum(Path(f).suffix.lower() in {".pdf",".png",".jpg",".jpeg",".webp",".gif"} for f in files)
    allocation=max(1,8//max(1,visual_count))
    seen=set()
    solutions=set()
    for name in files:
        ext = Path(name).suffix.lower()[1:]
        samples.append(name)
        if not Path(name).stat().st_size: raise ValueError("empty output")
        if ext in ("csv","tsv","json","jsonl"):
            with open(name,encoding="utf-8-sig",newline="") as src:
                if ext=="json":
                    obj=json.load(src,parse_constant=lambda x: (_ for _ in ()).throw(ValueError(x)))
                    samples.append("JSON "+type(obj).__name__)
                elif ext=="jsonl":
                    for line in src:
                        if line.strip(): json.loads(line)
                else:
                    csv.field_size_limit(32000000)
                    widths=set()
                    for index,row in enumerate(csv.reader(src,delimiter="," if ext=="csv" else "\t",strict=True),1):
                        if row: widths.add(len(row))
                    if not widths: raise ValueError("no data rows")
                    samples.append(f"{index} rows, observed column counts {sorted(widths)[:10]}")
        elif ext == "pdf":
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
            # Choose samples across files and topics. Render larger copies only for review.
            texts=[]
            for p in pdf.pages:
                texts.append(p.extract_text() or "")
                if sum(map(len,texts))>8_000_000: raise ValueError("PDF text inspection budget exceeded")
            n=len(texts)
            # Cover late solutions and prefer pages with an explicit visual gap.
            candidates=[0]
            missing=next((i for i,t in enumerate(texts) if re.search(r"그림 미판독|회로도 누락|missing diagram",t,re.I)),None)
            if missing is not None: candidates.append(missing)
            if n>4: candidates.append(n-1)
            for pattern in (r"회로|데이터패스|circuit|datapath",r"타이밍|포워딩|load.use|timing",r"캐시|cache"):
                match=next((i for i,t in enumerate(texts) if i not in candidates and re.search(pattern,t,re.I)),None)
                if match is not None: candidates.append(match)
            if n>4:
                candidates.insert(3,n//2)
            candidates.extend([n//2,n-1,n//4,3*n//4,*range(n)])
            focus=[i-1 for i in recheck.get(name,[]) if isinstance(i,int) and 1<=i<=n]
            selected=list(dict.fromkeys(focus+candidates))[:max(0,min(allocation,8-previews))]
            for index in selected:
                if len(excerpts)<8:
                    excerpts[f"{name}:{index+1}"]=sample(texts[index],900)
                page=rendered[index]
                w,h=page.get_size()
                bitmap=page.render(scale=1360/max(w,h))
                bitmap.to_pil().convert("RGB").save(f"{name}.p{index+1}.preview.png")
                bitmap.close()
                page.close()
                previews+=1
            samples.append("Visual sample pages "+str([i+1 for i in selected]))
            rendered.close()
            if len(blanks)==len(pdf.pages):
                raise ValueError("PDF has no visible content")
            if blanks:
                samples.append(f"Check possibly intentional blank pages {blanks[:10]}")
            samples.append(f"Rendered {len(pdf.pages)} pages. Layout not certified.")
            # Give every page a share of the audit budget, including late solutions.
            per_page=max(1,budget//len(pdf.pages))
            for index,page in enumerate(pdf.pages):
                text=texts[index]
                if count:
                    for label, num in re.findall(r"(?m)^\s*(문제|해설)\s*([0-9]+)(?![0-9])",text):
                        (seen if label=="문제" else solutions).add(int(num))
                if len(text)>per_page:
                    cut=per_page*2//3
                    text=text[:cut]+" … "+text[-(per_page-cut):]
                samples.append(f"p.{index+1} "+text)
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
                entries=archive.infolist()
                if not entries or len(entries)>20000 or sum(e.file_size for e in entries)>256*1024**2:
                    raise ValueError("archive empty or exceeds safe inspection budget")
                if archive.testzip(): raise ValueError("damaged archive")
                if ext=="zip": samples.append(sample("\n".join(archive.namelist()),budget))
                entry = {"pptx": "ppt/presentation.xml", "docx": "word/document.xml", "xlsx": "xl/workbook.xml"}.get(ext)
                if entry and entry not in archive.namelist():
                    raise ValueError("missing Office document")
            if ext!="zip": samples.append(sample(office(name,ext,budget),budget))
        else:
            with Image.open(name) as image:
                if image.format.lower() != ("jpeg" if ext == "jpg" else ext):
                    raise ValueError("unexpected image format")
                image.verify()
            with Image.open(name) as image:
                image.load()
                samples.append(f"{image.width}x{image.height}, {getattr(image,'n_frames',1)} frames")
                if previews<8:
                    image.thumbnail((1024,1024))
                    image.convert("RGBA").save(name+".preview.png")
                    previews+=1
    for label, actual in (("문제",seen),("해설",solutions)):
        missing=sorted(set(range(1,count+1))-actual)
        if missing:
            print(label,"누락",missing[:20])
            sys.exit(2)
    if excerpts:
        Path("focus.json").write_text(json.dumps(excerpts,ensure_ascii=False),encoding="utf-8")
    Path("review.txt").write_text(sample("\n".join(samples),40000),encoding="utf-8")
    print("Verified",len(files),"files")
  PYTHON
  module_function
  # Match destinations independently from source phrases, including filenames
  # that sit between "save ... as" and the extension.
  def destinations(text)
    formats=[]
    extensions='pdf|pptx|docx|xlsx|txt|md|csv|tsv|json|html|png|jpg|jpeg|webp|gif|wav|mp3|mp4|zip'
    text.scan(/(?<![a-z0-9])(?:[\p{L}\p{N}_.-]{1,200}\.)?(#{extensions})(?![a-z0-9])/i) do |ext,|
      match=Regexp.last_match
      before=match.pre_match[-160..-1] || match.pre_match
      after=match.post_match
      next if after.match?(/\A\s*(?:파일)?\s*(?:으로|로|을|를)?\s*(?:만들|저장|작성|생성|제작|출력)지\s*마/)
      if before.match?(/\b(?:save|export|convert|render)\b[^!?;\n]{0,120}?\b(?:as|to|into|named|called)\s+(?:an?\s+)?["'`]*\z/i) ||
         before.match?(/\b(?:write|produce|output|create|generate|give|make|deliver|return)\b[^!?;\n]{0,120}?\b(?:as|named|called)\s+(?:an?\s+)?["'`]*\z/i) ||
         before.match?(/\b(?:write|output)\s+(?:(?:the|my|your)\s+)?(?:results?|summary|conclusions?|findings?|data|report|answer|output|it)\s+(?:to|into)\s+["'`]*\z/i) ||
         before.match?(/\b(?:save|write|export|create|generate|produce|deliver|return|make|give)\s+(?:me\s+)?(?:an?\s+)?["'`]*\z/i) ||
         after.match?(/\A["'`]*\s*(?:파일|형식)?\s*(?:으로|로|에|을|를)?\s*(?:결과(?:물)?를?\s*)?(?:저장(?!된|되어)|내보내|변환해|만들어|생성해|작성해|출력해|제작해)/)
        formats<<ext.downcase
      end
    end
    formats.uniq
  end

  def interactive?(text)
    return false if text.match?(/만들지|제작하지|생성하지|do not (?:create|make)|without (?:an? )?interactive/i)
    text.match?(/(?:인터랙티브|상호작용|조작할 수 있|조절할 수 있|대화형|interactive).{0,42}(?:대시보드|그래프|차트|시뮬레|퀴즈|계산기|모형|프로토타입|dashboard|chart|graph|simulation|quiz|calculator|prototype)/i)
  end

  def inspect_interactive!(files)
    files.select{|k,_|k.downcase.end_with?('.html')}.map do |_,data|
      raise ArgumentError,'Keep each HTML file within 2 MiB.' if data.bytesize>2097152
      python=File.join(BASE,'doc-runtime','bin','python')
      python=Host.tool('python3') unless File.executable?(python)
      out,err,status=Open3.capture3(python,'-I','-B',File.join(__dir__,'artifact_check.py'),stdin_data:data)
      raise ArgumentError,clean_note(err,400) unless status.success?
      "Offline controls (static inspection): "+out
    end.join("\n")
  end

  def requirements(text)
    text=text.to_s.gsub(%r{/(?:codex|claude|antigravity):[\w-]+}i,'').strip
    return {} unless text.match?(/만들|뽑|생성|작성|저장(?!된|되어)|출력|변환|내보내|그려|제작|바꿔|합쳐|\b(?:generate|create|make|export|convert|save|draw|produce|give|write|render|output|deliver|return)\b/i)
    return {} if GeneralRoute.formats(text)==['code']
    formats=GeneralRoute.named_outputs(text) | destinations(text)
    %w[png jpg jpeg webp csv tsv json html gif wav mp3 mp4 zip].each do |ext|
      formats << ext if text.match?(/(?<![a-z0-9])#{ext}(?![a-z0-9])(?:\s*(?:파일|형식))?\s*(?:으로|로|를|을)?\s*(?:만들|생성|뽑|저장(?!된|되어)|출력|내보내|바꿔|변환)|(?:export|convert|save)[^.!?\n]{0,100}?\b(?:as|to)\s+(?:an?\s+)?#{ext}\b|(?:generate|create|make)\s+(?:an?\s+)?#{ext}\b/i)
    end
    if formats.empty? && text.match?(/(?:사진|이미지|그림)(?:을|를)?\s*(?:한\s*장\s*)?(?:만들|생성|뽑|그려)|(?:generate|create|draw)\s+(?:an?\s+)?(?:photo|image|picture)\b/i)
      formats=['image']
    end
    interactive=interactive?(text) && (formats.empty? || formats.include?('html'))
    formats << 'html' if interactive && formats.empty?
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
    result['interactive']=true if interactive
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
