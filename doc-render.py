"""Render a bounded, data-only document. No model-supplied code or paths."""
import json, re, sys, math
from pathlib import Path
from xml.sax.saxutils import escape
from zipfile import ZipFile
from textwrap import wrap
from unicodedata import east_asian_width
root=Path(__file__).resolve().parent
d=json.loads(Path('input.json').read_text(encoding='utf8'))
formats=sys.argv[1:]
palettes = {
    'amber':  ('13181F', '895100', 'FFE4AA', 'FFC554'),
    'forest': ('103B32', '087353', 'E6F1E7', 'BDEBD0'),
    'marine': ('102D48', '16579F', 'E8F2FC', 'A9D7FE'),
    'plum':   ('3C203D', '873C62', 'F7EBF1', 'F7CBDF'),
    'ink':    ('121E28', '96401E', 'F5EEE5', 'FFAF75'),
}
navy, teal, tint, highlight = palettes.get(str(d.get('theme')), palettes['marine'])
font='Apple SD Gothic Neo'
def check(ok,msg):
    if not ok: raise ValueError(msg)
def string(s):
    check(isinstance(s,str) and s.strip() and not re.search(r'[\x00-\x08\x0b-\x0c\x0e-\x1f]',s),'Missing or invalid text')
    return s.strip()
def seq(v,maxn=300,name='list'):
    check(isinstance(v,list) and 0<len(v)<=maxn,f'Missing or oversized {name}: use 1 to {maxn} items')
    return v
def units(s):
    return sum(2 if east_asian_width(c) in 'WF' else 1 for c in str(s))
# -I excludes the script directory. Load only our bundled renderer.
import importlib.util
spec=importlib.util.spec_from_file_location("document_figures",root/"document_figures.py")
figures=importlib.util.module_from_spec(spec)
spec.loader.exec_module(figures)
def formulas():
    spec=importlib.util.spec_from_file_location("sheet_formulas",root/"sheet_formulas.py")
    module=importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module
figures.INK,figures.ACCENT,figures.WASH = "#"+navy,"#"+teal,"#"+tint
assets={}
def asset(s):
    if not s.get("visual"): return None
    key=id(s)
    if key not in assets:
        check(len(assets)<80,"Too many figures")
        path=figures.figure(s["visual"],len(assets))
        with figures.Image.open(path) as image:
            assets[key]=(str(path),image.width,image.height)
    return assets[key]
def fit(img,w,h):
    factor=min(w/img[1],h/img[2])
    return img[1]*factor,img[2]*factor
title=string(d['title'])
sub=string(d['subtitle']) if d.get('subtitle') else ''
def column_widths(rows,total):
    # Allow more space for prose than IDs, bounding the influence of long outliers.
    weights=[math.sqrt(max(5,min(64,max(units(v) for v in col)))) for col in zip(*rows)]
    return [total*(.42/len(weights)+.58*w/sum(weights)) for w in weights]

def sections():
    for s in seq(d.get('sections')):
        h=string(s['heading'])
        p=[string(v) for v in s.get('paragraphs',[])]
        b=[string(v) for v in s.get('bullets',[])]
        t=[[str(c) if c is not None else '' for c in seq(row,6)] for row in s.get('table',[])]
        check((p or b or t) and all(len(r)==len(t[0]) for r in t),'Empty section or inconsistent table')
        yield h,p,b,t
def textfile(path,md):
    parts=[('# ' if md else '')+title,sub]
    for section,(h,p,b,t) in zip(d["sections"],sections()):
        parts.extend([('## ' if md else '')+h,*p])
        if section.get("visual"):
            vis=section["visual"]
            parts.append(str(vis.get("title",vis.get("id","")))+" "+", ".join(str(x) for x in vis.get("labels",[])))
            if section.get('caption'): parts.append(string(section['caption']))
            if vis.get("rows"): parts.extend(' | '.join(row) for row in vis['rows'])
            if vis.get("widths"): parts.append(' / '.join(map(str,vis['widths'])))
            if vis.get("values"): parts.append(" / ".join(map(str,vis["values"])))
        if b: parts.append('\n'.join('- '+x for x in b))
        if t:
            lines=[' | '.join(c.replace('|','／').replace('\n',' ') for c in row) for row in t]
            if md: lines.insert(1,' | '.join(['---']*len(t[0])))
            parts.append('\n'.join(lines))
    v='\n\n'.join(filter(None,parts))+'\n'
    path.write_text(v,encoding='utf8')
    check(path.read_text(encoding='utf8')==v,'Text mismatch')
def pdf(path):
    from reportlab.platypus import SimpleDocTemplate,Paragraph,LongTable,TableStyle,Spacer
    from reportlab.lib.styles import ParagraphStyle
    from reportlab.lib import colors
    from reportlab.lib.pagesizes import A4
    from reportlab.pdfbase import pdfmetrics
    from reportlab.pdfbase.ttfonts import TTFont
    from pypdf import PdfReader
    for k in ['Regular','Bold']:
        pdfmetrics.registerFont(TTFont(k,str(root/'doc-fonts'/('NanumGothic-'+k+'.ttf'))))
    doc=SimpleDocTemplate(str(path),pagesize=A4,leftMargin=49,rightMargin=49,topMargin=59,bottomMargin=56,title=title,author='lidrelay')
    def para(v,size=11,bold=False,color=navy,after=8,before=0,keep=False):
        style=ParagraphStyle('text',fontName='Bold' if bold else 'Regular',fontSize=size,leading=size*1.6,spaceAfter=after,spaceBefore=before,textColor=colors.HexColor('#'+color),wordWrap='CJK',keepWithNext=keep)
        parts=figures.spans(v.replace('−','-'))
        if any(other for other,_ in parts) and 'Fallback' not in pdfmetrics.getRegisteredFontNames():
            pdfmetrics.registerFont(TTFont('Fallback',str(figures.FALLBACK)))
        return Paragraph(''.join(f'<font name="Fallback">{escape(p)}</font>' if other else escape(p)
                                 for other,p in parts).replace('\n','<br/>'),style)
    def page(c,doc):
        c.setStrokeColor(colors.HexColor('#'+teal));c.setLineWidth(1.3);c.line(55,802,540,802)
        c.setFont('Regular',9);c.setFillColor(colors.HexColor('#'+teal));c.drawRightString(540,32,'%02d'%doc.page)
    items=[para(title,23,True,keep=True)]
    if sub: items.append(para(sub,12,False,teal,keep=True))
    for section,(h,p,b,t) in zip(d["sections"],sections()):
        items.append(para(h,16,True,navy,8,15,True))
        items.extend(para(v) for v in p)
        items.extend(para('•  '+v,11,False,navy,4) for v in b)
        if t:
            rows=[[para(c,9,i==0,'FFFFFF' if i==0 else navy,0) for c in row] for i,row in enumerate(t)]
            items.extend([LongTable(rows,colWidths=column_widths(t,doc.width-13),repeatRows=1,splitInRow=1,style=TableStyle([('BACKGROUND',(0,0),(-1,0),'#'+navy),('ROWBACKGROUNDS',(0,1),(-1,-1),['#'+tint,'#FFFFFF']),('VALIGN',(0,0),(-1,-1),'TOP'),('TOPPADDING',(0,0),(-1,-1),7),('BOTTOMPADDING',(0,0),(-1,-1),7)])),Spacer(1,9)])
        img=asset(section)
        if img:
            from reportlab.platypus import Image
            items.append(Image(img[0],*fit(img,doc.width-16,314)))
            if section.get('caption'):
                items[-1].keepWithNext=True
                items.append(para(string(section['caption']),10,True,teal,8,7))
            items.append(Spacer(1,12))
    doc.build(items,onFirstPage=page,onLaterPages=page)
    r=PdfReader(path)
    check(len(r.pages)>0 and all(p.extract_text().strip() or p.get('/Resources',{}).get('/XObject') for p in r.pages),'PDF readback failed')
def docx(path):
    from docx import Document
    from docx.shared import Pt,RGBColor
    from docx.oxml.ns import qn
    doc=Document()
    section=doc.sections[0]
    section.page_width,section.page_height=Pt(595.3),Pt(841.9)
    section.left_margin=section.right_margin=section.top_margin=section.bottom_margin=Pt(72)
    # Theme fonts win over a named font in Word, so remove them from every style.
    for fonts in doc.styles.element.iter(qn('w:rFonts')):
        for key in [k for k in fonts.attrib if k.endswith('Theme')]:
            del fonts.attrib[key]
        for key in ('ascii','hAnsi','eastAsia'): fonts.set(qn('w:'+key),font)
    for lang in doc.styles.element.iter(qn('w:lang')): lang.set(qn('w:eastAsia'),'ko-KR')
    for k,size,color in [('Normal',11,navy),('Title',26,navy),('Heading 1',16,teal)]:
        style=doc.styles[k];style.font.name=font;style.font.size=Pt(size);style.font.color.rgb=RGBColor.from_string(color)
        style.element.rPr.rFonts.set(qn('w:eastAsia'),font)
    doc.styles['Normal'].paragraph_format.space_after=Pt(8)
    doc.styles['Normal'].paragraph_format.line_spacing=1.22
    doc.styles['Normal'].paragraph_format.widow_control=True
    doc.styles['Heading 1'].paragraph_format.keep_with_next=True
    doc.styles['Heading 1'].paragraph_format.space_after=Pt(5)
    doc.add_heading(title,0)
    if sub: doc.add_paragraph(sub)
    for section,(h,p,b,t) in zip(d["sections"],sections()):
        doc.add_heading(h,1)
        for v in p: doc.add_paragraph(v)
        for v in b: doc.add_paragraph(v,'List Bullet')
        if t:
            table=doc.add_table(rows=0,cols=len(t[0]));table.style='Table Grid'
            table.autofit=False
            for col,w in zip(table.columns,column_widths(t,425)):col.width=Pt(w)
            # Without a total width some viewers shrink the columns to their text.
            total=table._tbl.tblPr.find(qn('w:tblW'))
            if total is None: total=table._tbl.tblPr._add_tblW()
            total.set(qn('w:type'),'dxa');total.set(qn('w:w'),str(425*20))
            from docx.oxml import OxmlElement
            for index,row in enumerate(t):
                tr=table.add_row()
                if index==0:
                    tr._tr.get_or_add_trPr().append(OxmlElement('w:tblHeader'))
                for cell,v,col in zip(tr.cells,row,table.columns):
                    cell.width=col.width
                    cell.text=v
                    shade=OxmlElement('w:shd')
                    shade.set(qn('w:val'),'clear')
                    shade.set(qn('w:fill'),navy if index==0 else tint if index%2 else 'FFFFFF')
                    cell._tc.get_or_add_tcPr().append(shade)
                    for run in cell.paragraphs[0].runs:
                        run.bold=index==0
                        run.font.color.rgb=RGBColor.from_string('FFFFFF' if index==0 else navy)
        img=asset(section)
        if img:
            w,h=fit(img,425,330)
            doc.add_picture(img[0],width=Pt(w),height=Pt(h))
            doc.paragraphs[-1].alignment=1
            if section.get('caption'):
                doc.paragraphs[-1].paragraph_format.keep_with_next=True
                doc.add_paragraph(string(section['caption']),'Caption')
    doc.save(path)
    loaded=Document(path)
    check(len(loaded.inline_shapes)==sum(bool(x.get("visual")) for x in d["sections"]),"Missing Word figure")
    check(loaded.paragraphs[0].text==title,'DOCX readback failed')
def pptx(path):
    from pptx import Presentation
    from pptx.util import Pt
    from pptx.dml.color import RGBColor
    from pptx.enum.text import MSO_AUTO_SIZE, PP_ALIGN, MSO_ANCHOR
    from pptx.oxml.xmlchemy import OxmlElement
    from functools import lru_cache
    from copy import deepcopy

    # Model output is data only. Never evaluate styling instructions or resource paths.
    ink, accent, wash, light = navy, teal, tint, highlight
    doc = Presentation()
    doc.slide_width, doc.slide_height = Pt(960), Pt(540)
    slides = seq(d.get('slides'),80)
    doc.core_properties.title = string(d['title'])[:255]

    @lru_cache(maxsize=64)
    def metrics(size):
        return figures.ImageFont.truetype('/System/Library/Fonts/AppleSDGothicNeo.ttc', size)

    def wrap_lines(text, width, size, bold):
        # Make word boundaries deterministic across PowerPoint/Keynote font substitution.
        face = metrics(size)
        limit = width * (.89 if bold else .92)
        lines, line = [], ''
        for token in re.findall(r'\S+\s*', text):
            if line and face.getlength((line + token).rstrip()) > limit:
                lines.append(line.rstrip())
                line = ''
            if face.getlength(token.rstrip()) > limit:
                for c in token:
                    if line and face.getlength((line+c).rstrip()) > limit:
                        lines.append(line.rstrip())
                        line = ''
                    line += c
            else:
                line += token
        if line.strip():
            lines.append(line.rstrip())
        # Balance two-line headings at word boundaries instead of stranding a final word.
        if size >= 16 and len(lines)==2 and len(text)<=100 and (bold or len(lines[1])<len(lines[0])*.48):
            best = float('inf')
            for gap in re.finditer(r'\s+',text):
                left,right=text[:gap.start()],text[gap.end():]
                a,b=face.getlength(left),face.getlength(right)
                if min(a,b)>0 and max(a,b)<=limit and abs(a-b)<best:
                    best,lines=abs(a-b),[left,right]
        return lines

    def typeset(text, width, height, pt, bold=False):
        for size in range(pt, 13, -1):
            lines = wrap_lines(text, width, size, bold)
            if len(lines) * size * 1.28 <= height:
                return lines, size
        raise ValueError('Shorten slide text or move detail to speaker notes')

    def dress(p,size,bold,color):
        """Set the style on the paragraph and on every run. PowerPoint ignores the first."""
        p.font.name, p.font.size, p.font.bold = font, Pt(size), bold
        p.font.color.rgb = RGBColor.from_string(color)
        ea = OxmlElement('a:ea')
        ea.set('typeface',font)
        base = p.font._element
        base.append(ea)
        for item in p._p:
            if item.tag.rpartition('}')[2] not in ('r','br'): continue
            style = OxmlElement('a:rPr')
            style.set('lang','ko-KR' if re.search('[가-힣]',text_of(p)) else 'en-US')
            for k,v in base.attrib.items(): style.set(k,v)
            style.extend(deepcopy(child) for child in base)
            old = item.find(style.tag)
            if old is not None: item.remove(old)
            item.insert(0,style)
    def text_of(p): return ''.join(r.text for r in p.runs)

    def box(x,y,w,h,text,pt,color,bold=False,right=False):
        lines,size = typeset(text,w,h,pt,bold)
        f = slide.shapes.add_textbox(*map(Pt,(x,y,w,h))).text_frame
        f.word_wrap = False
        f.auto_size = MSO_AUTO_SIZE.NONE
        f.margin_left = f.margin_right = f.margin_top = f.margin_bottom = 0
        f.text = '\v'.join(lines)
        p = f.paragraphs[0]
        p.alignment = PP_ALIGN.RIGHT if right else PP_ALIGN.LEFT
        p.space_before = p.space_after = Pt(0)
        p.line_spacing = Pt(size*1.25)
        dress(p,size,bold,color)

    def stack(lines,x,y,w,h,pt,color,emphasis=None):
        if not lines: return
        gap = min(23, h*.05)
        # Reserve more lines for longer points, keeping body text consistent.
        for size in range(pt,13,-1):
            heights = [math.ceil(len(wrap_lines(v,w,size,j==emphasis))*size*1.28)
                       for j,v in enumerate(lines)]
            room = (h - sum(heights)) / max(1, len(lines)-1)
            if room >= (5 if size<=16 else gap) or (len(lines)==1 and room>=0):
                gap = min(room,gap)
                break
        else:
            raise ValueError('Shorten the slide or move details to speaker notes')
        for j,(v,height) in enumerate(zip(lines,heights)):
            box(x,y,w,height,v,size,accent if j==emphasis else color,j==emphasis)
            y += height + gap

    def rule(x,y,w,color):
        from pptx.enum.shapes import MSO_SHAPE
        line=slide.shapes.add_shape(MSO_SHAPE.RECTANGLE,Pt(x),Pt(y),Pt(w),Pt(1.4))
        line.fill.solid()
        line.fill.fore_color.rgb=RGBColor.from_string(color)
        line.line.fill.background()
        line.shadow.inherit=False

    def matrix(rows):
        rows = seq(rows,5)
        cols = len(seq(rows[0],4))
        check(2<=cols and len(rows)>=2 and all(isinstance(r,list) and len(r)==cols for r in rows),
              'Expected a rectangular comparison table')
        h = 325//len(rows)
        table = slide.shapes.add_table(len(rows),cols,Pt(54),Pt(147),Pt(493),Pt(h*len(rows))).table
        for r,row in enumerate(rows):
            for c,value in enumerate(row):
                cell = table.cell(r,c)
                v = string(str(value)) if isinstance(value,(float,int)) else string(value)
                check(len(v)<=18 and '\n' not in v,'Keep table cells to 18 characters')
                for edge in ('B','T','R','L'):
                    border=OxmlElement('a:ln'+edge)
                    border.set('w','12700')
                    fill=OxmlElement('a:solidFill')
                    rgb=OxmlElement('a:srgbClr')
                    rgb.set('val','FFFFFF' if not r else 'D3DADF')
                    fill.append(rgb)
                    border.append(fill)
                    cell._tc.get_or_add_tcPr().insert(0,border)
                content,size = typeset(v,493/cols-18,h-9,18,not r or not c)
                cell.margin_top = cell.margin_bottom = Pt(3)
                cell.margin_left = cell.margin_right = Pt(5)
                cell.vertical_anchor=MSO_ANCHOR.MIDDLE
                cell.fill.solid()
                cell.fill.fore_color.rgb = RGBColor.from_string(ink if not r else light if s.get('focus')==[r+1,c+1] else wash if not c else 'F4F6F6')
                cell.text_frame.word_wrap = False
                cell.text_frame.text = '\v'.join(content)
                paragraph = cell.text_frame.paragraphs[0]
                paragraph.alignment = PP_ALIGN.CENTER
                dress(paragraph,size,not r or not c,'FFFFFF' if not r else ink)

    def spread(labels,lines):
        # Only commit to a three-column spread if every column fits at presentation size.
        return all(len(wrap_lines(label,268,16,True))<=1 and
                   len(wrap_lines(line,268,18,False))<=4 for label,line in zip(labels,lines))
    case_run=0
    for i,s in enumerate(slides,1):
        slide = doc.slides.add_slide(doc.slide_layouts[6])
        heading = string(s['title'])
        reserved=s.get('layout')=='reserved' and not s.get('visual') and not s.get('table') and not s.get('bullets')
        lines = [heading] if reserved else [string(v) for v in seq(s['bullets'],5)]
        check(len(heading)<=40 and '\n' not in heading,'Slide title exceeds 40 characters')
        check(all(len(v)<=60 and '\n' not in v for v in lines),'Slide item exceeds 60 characters')
        img = asset(s)
        layout = s.get('layout')
        cover = i == 1 and not s.get('table') and not reserved
        check(not (img and s.get('table')), 'Separate the image and table into two slides')
        compare = not img and not cover and not s.get('table') and layout=='compare' and len(lines) in (2,4)
        case=bool(not cover and img and s['visual']['kind']=='image' and s.get('caption') and len(lines)==3)
        # Keep qualifications and decisions visible even when the requested layout falls back.
        for field,dedicated,limit in [('caption',case,90),('takeaway',compare,60)]:
            if s.get(field):
                value=string(s[field])
                check(len(value)<=limit and '\n' not in value, 'Shorten '+field)
                if not dedicated and value not in lines:
                    check(not (reserved or compare or case) and len(lines)<5,
                          'Move '+field+' into the visible slide items or split the slide')
                    lines.append(value)
        statement = not cover and not img and len(lines)==1
        section = not img and not cover and not compare and not statement and (
            layout=='editorial' or (layout not in ('body','steps') and units(lines[0])<=50))
        case_run=case_run+1 if case else 0
        labels=s.get("labels")
        if not isinstance(labels,list) or len(labels)!=3:labels=['01','02','03']
        labels=[string(str(v)) for v in labels] if case else []
        panorama=case and case_run%3==2 and img[1]>=1.35*img[2] and spread(labels,lines)
        dark=cover or compare or panorama
        bg = 'FFFFFF' if s.get('table') else ink if dark else wash if statement else 'FCFBF8'
        if s.get('table'): dark=False
        slide.background.fill.solid()
        slide.background.fill.fore_color.rgb = RGBColor.from_string(bg)
        kicker=s.get('kicker')
        author = s.get("byline") if cover else None
        if cover and not author and len(lines)>1:
            author=next((v for v in lines if len(v)<=48 and re.search(r'(학과|학부|전공|학번)\s*[:·]?\s*\d{6,12}\b',v)),None)
        if author:
            author=string(author)
            check(len(author)<=48 and '\n' not in author,'Shorten byline')
            if author in lines: lines.remove(author)
            box(477,22,429,42,author,15,'FFFFFF',True,True)
        if kicker and not reserved:
            kicker=string(kicker)
            check(len(kicker)<=36 and '\n' not in kicker,'Shorten slide kicker')
            box(54,24,410 if author else 835,26,kicker,15,light if dark else accent,True)
        if s.get('notes'):
            notes = string(s['notes'])
            check(len(notes)<=4000,'Slide notes exceed 4000 characters')
            slide.notes_slide.notes_text_frame.text = notes
        if s.get('source'):
            source = string(s['source'])
            check(len(source)<=80 and '\n' not in source,'Shorten source credit')
            credit=re.sub(r'(?<!\S)@R\d+\s+(?=\S)|\s*·\s*V\d+(?=\s|$)', '',source)
            if source!=credit:
                tf=slide.notes_slide.notes_text_frame
                tf.text=(tf.text+'\n\n'+source).strip()
            box(54,485,765,44,credit,14,light if dark else accent)
        if reserved:
            box(54,54,852,160,heading,34,light if dark else ink,True)
        elif s.get('table'):
            box(54,54,852,89,heading,32,ink,True)
            matrix(s['table'])
            stack(lines,578,150,328,325,20,ink,0)
        elif img and s['visual']['kind']=='image':
            if cover:
                box(54,84,369,196,heading,43,'FFFFFF',True)
                rule(54,294,78,light)
                stack(lines,54,316,366,162,20,light)
                # Preserve the full reference. Let wide images reach the outer trim.
                w,h=fit(img,511,398)
                slide.shapes.add_picture(img[0],Pt(960-w),Pt(273-h/2),Pt(w),Pt(h))
            elif panorama:
                w,h=fit(img,420,213)
                slide.shapes.add_picture(img[0],Pt(696-w/2),Pt(169-h/2),Pt(w),Pt(h))
                box(54,61,404,126,heading,32,'FFFFFF',True)
                box(54,194,404,92,string(s['caption']),17,light)
                for j,(label,line) in enumerate(zip(labels,lines)):
                    x=54+j*292
                    rule(x,311,268,light)
                    box(x,324,268,25,label,16,light,True)
                    box(x,355,268,122,line,18,'FFFFFF')
            elif case:
                box(54,53,852,82,heading,32,ink,True)
                caption=string(s['caption'])
                # Keep the reading order in the XML. Mirror consecutive cases as spreads.
                mirror=s.get('image_side')=='right' or (s.get('image_side')!='left' and case_run%2==0)
                photo_x,copy_x=(489,54) if mirror else (54,504)
                w,h=fit(img,417,244)
                slide.shapes.add_picture(img[0],Pt(photo_x+(417-w)/2),Pt(138+(244-h)/2),Pt(w),Pt(h))
                box(photo_x,392,417,86,caption,17,ink,True)
                for j,(label,line) in enumerate(zip(labels,lines)):
                    y=137+j*115
                    rule(copy_x,y,401,accent if j==2 else 'AAB1B5')
                    box(copy_x,y+7,401,23,string(str(label)),15,accent,True)
                    box(copy_x,y+32,401,80,line,19,ink,j==2)
            else:
                box(54,54,852,84,heading,32,ink,True)
                w,h=fit(img,428,325)
                slide.shapes.add_picture(img[0],Pt(268-w/2),Pt(145),Pt(w),Pt(h))
                stack(lines,516,145,391,330,21,ink,len(lines)-1)
        elif img:
            # Keep source images uncropped, even when their aspect ratio is unusual.
            box(54,54,852,84,heading,32,'FFFFFF' if cover else ink,True)
            # A wide process diagram needs a horizontal reading path.
            if img[1]>=2*img[2] and lines and len(lines)<=2 and max(map(units,lines))<=62:
                w,h=fit(img,836,220)
                slide.shapes.add_picture(img[0],Pt(480-w/2),Pt(254-h/2),Pt(w),Pt(h))
                stack(lines,62,374,836,106,20,'FFFFFF' if cover else ink)
            else:
                w,h = fit(img,480,318)
                slide.shapes.add_picture(img[0],Pt(666-w/2),Pt(309-h/2),Pt(w),Pt(h))
                stack(lines,54,150,338,325,21,'FFFFFF' if cover else ink)
        elif cover:
            box(56,73,848,206,heading,51,'FFFFFF',True)
            stack(lines,58,294,844,181 if s.get('source') else 215,20,light)
        elif statement:
            box(56,106,848,149,heading,42,ink,True)
            box(58,287,820,177,lines[0],30,accent)
        elif compare:
            box(54,54,852,104,heading,35,'FFFFFF',True)
            stride = len(lines)//2
            for n,x in enumerate((54,506)):
                group = lines[n*stride:(n+1)*stride]
                rule(x,164,397,light)
                box(x,180,397,85,group[0],27,light,True)
                if stride==2:
                    box(x,266,397,134,group[1],22,'FFFFFF')
            if s.get('takeaway'):
                box(54,405,852,75,string(s['takeaway']),21,light,True)
        elif layout=="steps" and 2<=len(lines)<=4 and all(len(wrap_lines(v,353,20,False))<=4 for v in lines):
            box(54,54,852,90,heading,34,ink,True)
            for j,v in enumerate(lines):
                x,y=54+438*(j%2),158+165*(j//2)
                rule(x,y,410,accent)
                box(x,y+15,50,52,f'{j+1:02d}',24,accent,True)
                box(x+56,y+16,353,132,v,20,ink)
        elif section and sum(units(v) for v in lines[1:])<=360:
            box(54,56,346,222,heading,35,ink,True)
            box(55,301,345,161,lines[0],20,accent,True)
            stack(lines[1:],445,62,459,412,21,ink)
        else:
            box(54,54,852,96,heading,35,ink,True)
            numbered = layout=='steps'
            content = [f'{n}.  {v}' for n,v in enumerate(lines,1)] if numbered else lines
            stack(content,56,165,848,312,23,ink,None if numbered else 0)
        if not cover:
            box(824,502,82,21,f'{i:02d} / {len(slides):02d}',14,light if dark else accent,True,True)
    doc.save(path)
    loaded = Presentation(path)
    check(all(not s.get("visual") or any(x.shape_type==13 for x in slide.shapes) for s,slide in zip(slides,loaded.slides)),"Missing slide figure")
    check(len(loaded.slides)==len(slides),'PPTX readback failed')
NUMBER_FORMATS=('0','0.0','0.00','#,##0','#,##0.0','#,##0.00','0%','0.0%','0.00%','"₩"#,##0','"$"#,##0.00','yyyy-mm-dd','@')
def xlsx(path):
    from openpyxl import Workbook,load_workbook
    from openpyxl.styles import Font,PatternFill,Alignment
    from openpyxl.utils import get_column_letter
    wb=Workbook();wb.remove(wb.active)
    calc=formulas()
    contents,sources,literal={},{},[]
    body=Font(name=font,size=11)
    for s in seq(d.get('sheets'),25,'top-level sheets'):
        name=string(s['name'])
        check(len(name)<=31 and not re.search(r'[\\/*?:\[\]]',name) and name.strip("'")==name and name.casefold() not in [a.casefold() for a in wb.sheetnames],'Invalid or duplicate sheet name')
        ws=wb.create_sheet(name);ws.freeze_panes='A2'
        # An empty row separates two tables.
        rows=contents[name]=[[] if i>1 and row==[] else list(seq(row,30,f'row {i} in sheet {name}'))
                             for i,row in enumerate(seq(s.get('rows'),2000,f'rows in sheet {name}'),1)]
        styles=s.get('formats') or {}
        check(isinstance(styles,dict) and all(re.fullmatch('[A-Z]{1,2}',str(k)) and v in NUMBER_FORMATS for k,v in styles.items()),
              'Use column formats from: '+', '.join(NUMBER_FORMATS))
        widths={}
        for i,row in enumerate(rows,1):
            for j,v in enumerate(row,1):
                check(v is None or isinstance(v,(str,float,int)) and (not isinstance(v,float) or math.isfinite(v)),'Invalid cell')
                # Excel keeps 15 digits. Longer numbers are identifiers.
                if type(v) is int and abs(v)>=10**15: v=row[j-1]=str(v)
                formula=isinstance(v,str) and calc.looks_like_formula(v)
                if isinstance(v,str) and v.startswith("'="):
                    v=row[j-1]=v[1:]
                    if calc.looks_like_formula(v): literal.append((name,i,j,v))
                c=ws.cell(i,j,v)
                if isinstance(v,str):
                    check(len(v)<=3000,'Cell too long')
                    if formula: sources[name,i,j]=v
                    else: c.data_type='s'
                style=styles.get(get_column_letter(j))
                if style and i>1: c.number_format=style
                elif isinstance(v,float) and abs(v)>=.01 and round(v,4)!=v: c.number_format='#,##0.00##'
                c.font=body
                if i==1:
                    c.font=Font(name=font,bold=True,color='FFFFFF');c.fill=PatternFill('solid',fgColor=navy)
                elif i%2==0: c.fill=PatternFill('solid',fgColor=tint)
                c.alignment=Alignment(vertical='center',wrap_text=True)
                widths[j]=max(widths.get(j,14),min(52,units(v)+5))
        for j,w in widths.items(): ws.column_dimensions[get_column_letter(j)].width=w
        # A later long cell can widen the whole column. Measure against final widths.
        for i,row in enumerate(rows,1):
            ws.row_dimensions[i].height=min(409,24*max(sum(max(1,math.ceil(units(line)/(widths[j]-4))) for line in str(v).split('\n')) for j,v in enumerate(row,1)) if row else 1)
        ws.auto_filter.ref=ws.dimensions
        ws.print_title_rows='1:1'
        ws.sheet_view.showGridLines=False
        ws.sheet_properties.pageSetUpPr.fitToPage=True
        ws.page_setup.fitToWidth=1
        ws.page_setup.fitToHeight=0
        ws.page_setup.orientation='landscape' if sum(widths.values())>100 else 'portrait'
        img=asset(s)
        if img:
            from openpyxl.drawing.image import Image
            obj=Image(img[0])
            obj.width,obj.height=fit(img,760,480)
            ws.add_image(obj,"A"+str(ws.max_row+3))
    results=calc.calculate(contents,sources)
    for (name,i,j),value in results.items():
        cell=wb[name].cell(i,j)
        if isinstance(value,float) and cell.number_format=='General': cell.number_format='#,##0.00##'
    wb.save(path)
    if results: calc.store(path,wb.sheetnames,results)
    if results or literal:
        # Text that looks like a formula is often one with a needless apostrophe. The author sees it here.
        cells=[{'cell':f'{name}!{get_column_letter(j)}{i}','formula':v[:160],'shown_as_text':True} for name,i,j,v in literal[:40]]
        cells+=[{'cell':f'{name}!{get_column_letter(j)}{i}','formula':sources[name,i,j][:160],'value':calc.display(value)[:80]}
               for (name,i,j),value in list(results.items())[:80-len(cells)]]
        print('calculated',json.dumps(cells,ensure_ascii=False))
    loaded=load_workbook(path)
    check(all(not s.get("visual") or sheet._images for s,sheet in zip(d["sheets"],loaded.worksheets)),"Missing sheet figure")
    check(loaded.sheetnames==wb.sheetnames,'XLSX readback failed')
for fmt in formats:
    check(fmt in ('md','txt','pdf','docx','pptx','xlsx'),'Unknown format')
    path=Path('document.'+fmt)
    if fmt in ('md','txt'): textfile(path,fmt=='md')
    else: {'pdf':pdf,'docx':docx,'pptx':pptx,'xlsx':xlsx}[fmt](path)
    if fmt in ('docx','pptx','xlsx'):
        with ZipFile(path) as z: check(z.testzip() is None,'Invalid Office package')
    print(fmt,path.stat().st_size)
