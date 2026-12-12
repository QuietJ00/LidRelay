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
navy='192F45'
teal='006C68'
font='Apple SD Gothic Neo'
def check(ok,msg):
    if not ok: raise ValueError(msg)
def string(s):
    check(isinstance(s,str) and s.strip() and not re.search(r'[\x00-\x08\x0b-\x0c\x0e-\x1f]',s),'Missing or invalid text')
    return s.strip()
def seq(v,maxn=300):
    check(isinstance(v,list) and 0<len(v)<=maxn,'Missing or oversized list')
    return v
def units(s):
    return sum(2 if east_asian_width(c) in 'WF' else 1 for c in str(s))
# -I excludes the script directory. Load only our bundled renderer.
import importlib.util
spec=importlib.util.spec_from_file_location("document_figures",root/"document_figures.py")
figures=importlib.util.module_from_spec(spec)
spec.loader.exec_module(figures)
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
        return Paragraph(escape(v.replace('−','-')).replace('\n','<br/>'),style)
    def page(c,doc):
        c.setStrokeColor(colors.HexColor('#'+teal));c.setLineWidth(1.3);c.line(55,802,540,802)
        c.setFont('Regular',9);c.setFillColor(colors.HexColor('#'+teal));c.drawRightString(540,32,'%02d'%doc.page)
    items=[para(title,23,True)]
    if sub: items.append(para(sub,12,False,teal))
    for section,(h,p,b,t) in zip(d["sections"],sections()):
        items.append(para(h,16,True,navy,8,15,True))
        items.extend(para(v) for v in p)
        items.extend(para('•  '+v,11,False,navy,4) for v in b)
        if t:
            rows=[[para(c,9,i==0,'FFFFFF' if i==0 else navy,0) for c in row] for i,row in enumerate(t)]
            items.extend([LongTable(rows,colWidths=[(doc.width-13)/len(t[0])]*len(t[0]),repeatRows=1,splitInRow=1,style=TableStyle([('BACKGROUND',(0,0),(-1,0),'#'+navy),('ROWBACKGROUNDS',(0,1),(-1,-1),['#F1F6F7','#FFFFFF']),('VALIGN',(0,0),(-1,-1),'TOP'),('TOPPADDING',(0,0),(-1,-1),7),('BOTTOMPADDING',(0,0),(-1,-1),7)])),Spacer(1,9)])
        img=asset(section)
        if img:
            from reportlab.platypus import Image
            items.extend([Image(img[0],*fit(img,doc.width-16,342)),Spacer(1,12)])
    doc.build(items,onFirstPage=page,onLaterPages=page)
    r=PdfReader(path)
    check(len(r.pages)>0 and all(p.extract_text().strip() or p.get('/Resources',{}).get('/XObject') for p in r.pages),'PDF readback failed')
def docx(path):
    from docx import Document
    from docx.shared import Pt,RGBColor
    from docx.oxml.ns import qn
    doc=Document()
    for k,size,color in [('Normal',11,navy),('Title',26,navy),('Heading 1',16,teal)]:
        style=doc.styles[k];style.font.name=font;style.font.size=Pt(size);style.font.color.rgb=RGBColor.from_string(color)
        style.element.rPr.rFonts.set(qn('w:eastAsia'),font)
    doc.add_heading(title,0)
    if sub: doc.add_paragraph(sub)
    for section,(h,p,b,t) in zip(d["sections"],sections()):
        doc.add_heading(h,1)
        for v in p: doc.add_paragraph(v)
        for v in b: doc.add_paragraph(v,'List Bullet')
        if t:
            table=doc.add_table(rows=0,cols=len(t[0]));table.style='Light Shading Accent 1'
            for row in t:
                for cell,v in zip(table.add_row().cells,row): cell.text=v
        img=asset(section)
        if img:
            w,h=fit(img,425,330)
            doc.add_picture(img[0],width=Pt(w),height=Pt(h))
            doc.paragraphs[-1].alignment=1
    doc.save(path)
    loaded=Document(path)
    check(len(loaded.inline_shapes)==sum(bool(x.get("visual")) for x in d["sections"]),"Missing Word figure")
    check(loaded.paragraphs[0].text==title,'DOCX readback failed')
def pptx(path):
    from pptx import Presentation
    from pptx.util import Inches,Pt
    from pptx.dml.color import RGBColor
    from pptx.enum.text import MSO_AUTO_SIZE
    doc=Presentation();doc.slide_width=Inches(13.333);doc.slide_height=Inches(7.5)
    slides=seq(d.get('slides'),80)
    for i,s in enumerate(slides,1):
        slide=doc.slides.add_slide(doc.slide_layouts[6])
        dark=i==1
        slide.background.fill.solid();slide.background.fill.fore_color.rgb=RGBColor.from_string(navy if dark else 'F7FAFA')
        def box(x,y,w,h,v,pt,color,bold=False):
            f=slide.shapes.add_textbox(*[Inches(z) for z in (x,y,w,h)]).text_frame
            f.word_wrap=True;f.auto_size=MSO_AUTO_SIZE.NONE
            f.margin_left=f.margin_right=f.margin_top=f.margin_bottom=0
            f.text=v
            for p in f.paragraphs:
                p.font.name=font;p.font.size=Pt(pt);p.font.bold=bold;p.font.color.rgb=RGBColor.from_string(color)
        fg='FFFFFF' if dark else navy;accent='86DAD1' if dark else teal
        heading=string(s['title']);lines=[string(v) for v in seq(s['bullets'],5)]
        check(len(heading)<=40 and '\n' not in heading,'Slide title exceeds 40 characters')
        box(.8,.48,10,.4,' / '.join(['%02d'%i,'%02d'%len(slides)]),15,accent,True)
        box(.78,1,11.8,1.35,heading,32 if units(heading)<48 else 26,fg,True)
        img=asset(s)
        if img:
            w,h=fit(img,6.38,4.36)
            slide.shapes.add_picture(img[0],Inches(9.38-w/2),Inches(4.63-h/2),Inches(w),Inches(h))
        for j,v in enumerate(lines):
            if img: check(units(v)<=40,"Shorten slide text beside figure to 40 Latin or 20 Korean characters")
            check(len(v)<=60 and '\n' not in v,'Slide item exceeds 60 characters')
            y=2.55+j*.92
            box(.8,y,.6,.5,'%02d'%(j+1),16,accent,True)
            box(1.52,y-.04,4.25 if img else 10.98,.9,v,17 if img or units(v)>=66 else 21,fg)
    doc.save(path)
    loaded=Presentation(path)
    check(all(not s.get("visual") or any(x.shape_type==13 for x in slide.shapes) for s,slide in zip(slides,loaded.slides)),"Missing slide figure")
    check(len(loaded.slides)==len(slides),'PPTX readback failed')
def xlsx(path):
    from openpyxl import Workbook,load_workbook
    from openpyxl.styles import Font,PatternFill,Alignment
    from openpyxl.utils import get_column_letter
    wb=Workbook();wb.remove(wb.active)
    for s in seq(d.get('sheets'),25):
        name=string(s['name'])
        check(len(name)<=31 and not re.search(r'[\\/*?:\[\]]',name) and name.casefold() not in [a.casefold() for a in wb.sheetnames],'Invalid or duplicate sheet name')
        ws=wb.create_sheet(name);ws.freeze_panes='A2'
        rows=seq(s['rows'],2000)
        widths={}
        for i,row in enumerate(rows,1):
            for j,v in enumerate(seq(row,30),1):
                check(v is None or isinstance(v,(str,float,int)) and (not isinstance(v,float) or math.isfinite(v)),'Invalid cell')
                c=ws.cell(i,j,v)
                if isinstance(v,str):
                    check(len(v)<=3000,'Cell too long')
                    if not re.fullmatch(r'=(SUM|AVERAGE|MIN|MAX|COUNT)\([A-Z]{1,2}[1-9]\d{0,3}:[A-Z]{1,2}[1-9]\d{0,3}\)',v,re.I): c.data_type='s'
                if i==1:
                    c.font=Font(name=font,bold=True,color='FFFFFF');c.fill=PatternFill('solid',fgColor=navy)
                elif i%2==0: c.fill=PatternFill('solid',fgColor='EBF4F3')
                c.alignment=Alignment(vertical='center',wrap_text=True)
                widths[j]=max(widths.get(j,14),min(52,units(v)+5))
            ws.row_dimensions[i].height=24*max(1,max(math.ceil(units(v)/47) for v in row))
        for j,w in widths.items(): ws.column_dimensions[get_column_letter(j)].width=w
        ws.auto_filter.ref=ws.dimensions
        img=asset(s)
        if img:
            from openpyxl.drawing.image import Image
            obj=Image(img[0])
            obj.width,obj.height=fit(img,760,480)
            ws.add_image(obj,"A"+str(ws.max_row+3))
    wb.save(path)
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
