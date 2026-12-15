"""Bounded Office geometry inspection. Never evaluates macros or formulas."""
import json, sys, math
from pathlib import Path
from PIL import ImageFont
from functools import lru_cache

@lru_cache(maxsize=48)
def font(size):
    return ImageFont.truetype('/System/Library/Fonts/AppleSDGothicNeo.ttc',size)

def check(fmt):
    errors=[]
    if fmt=='pptx':
        from pptx import Presentation
        doc=Presentation('document.pptx')
        for i,slide in enumerate(doc.slides,1):
            # Check every slide, bounding the diagnostics and pair comparisons.
            if len(slide.shapes)>1000:
                raise ValueError("Too many shapes to inspect on slide %d" % i)
            del errors[6:]
            boxes=[]
            for j,shape in enumerate(slide.shapes,1):
                if shape.shape_type==13 and sys.argv[-1]=='new':
                    if min(shape.left,shape.top)<0 or shape.left+shape.width>doc.slide_width+2 or shape.top+shape.height>doc.slide_height+2:
                        errors.append(f'slide {i} image outside slide')
                    for other in slide.shapes:
                        if not other.has_text_frame or not other.text.strip(): continue
                        if (max(shape.left,other.left)<min(shape.left+shape.width,other.left+other.width) and
                            max(shape.top,other.top)<min(shape.top+shape.height,other.top+other.height)):
                            errors.append(f'slide {i} image overlaps text')
                if not shape.has_text_frame or not shape.text.strip() or shape.rotation: continue
                if min(shape.left,shape.top)<-25400 or shape.left+shape.width>doc.slide_width+25400 or shape.top+shape.height>doc.slide_height+25400:
                    errors.append(f'slide {i} box {j} outside slide')
                if sys.argv[-1]=='new':
                    rect=(shape.left,shape.top,shape.left+shape.width,shape.top+shape.height)
                    if rect in boxes and len(errors)<6:
                        errors.append(f'slide {i} duplicate text bounds')
                    boxes.append(rect)
                    p=shape.text_frame.paragraphs[0]
                    if p.font.size:
                        size=round(p.font.size.pt)
                        lines=sum(max(1,math.ceil(font(size).getlength(s)/max(1,shape.width/12700))) for s in shape.text.splitlines())
                        if lines*size > shape.height/12700+3:errors.append(f'slide {i} box {j} text too tall')
        note=f'PPTX {len(doc.slides)}장 도형 경계 검사 · 실제 글꼴 배치 미확인'
    else:
        from openpyxl import load_workbook
        doc=load_workbook('document.xlsx',keep_links=False)
        for i,ws in enumerate(doc,1):
            for row in ws.iter_rows():
                for cell in row:
                    if cell.value is None:continue
                    if cell.data_type=='e': errors.append(f'sheet {i} {cell.coordinate} formula error')
                    h=ws.row_dimensions[cell.row].height or 15
                    if h>409: errors.append(f'sheet {i} row {cell.row} too tall')
                    if cell.data_type=='s' and cell.alignment.wrap_text:
                        width=ws.column_dimensions[cell.column_letter].width*6
                        lines=sum(max(1,math.ceil(font(11).getlength(t)/max(1,width))) for t in cell.value.splitlines())
                        if lines*11>h+4:errors.append(f'sheet {i} {cell.coordinate} height insufficient')
                    if len(errors)>=6:break
                if len(errors)>=6:break
        note=f'XLSX 시트 {len(doc.sheetnames)}개 행 높이·셀 오류 검사 · 수식 재계산 제외'
    return dict(note=note,errors=errors[:6])
print(json.dumps(check(sys.argv[1])))
