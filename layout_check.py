"""Bounded Office geometry inspection. Never evaluates macros or formulas."""
import json, sys, math
from pathlib import Path
from PIL import ImageFont
from functools import lru_cache

@lru_cache(maxsize=48)
def font(size):
    return ImageFont.truetype('/System/Library/Fonts/AppleSDGothicNeo.ttc',size)

def proof(doc):
    """Reconstruct only generated Office shapes. No links, macros or arbitrary files."""
    from io import BytesIO
    from PIL import Image, ImageDraw
    width,height=768,432
    scale=width/doc.slide_width
    count=len(doc.slides)
    indices=list(range(count)) if count<=16 else [round(i*(count-1)/15) for i in range(16)]
    result=[]
    def color(fill):
        return '#'+str(fill.fore_color.rgb)
    for start in range(0,len(indices),4):
        batch=indices[start:start+4]
        canvas=Image.new('RGB',(width*2+6,height*(1 if len(batch)<=2 else 2)+6*(len(batch)>2)),'#949494')
        for n,index in enumerate(batch):
            slide=doc.slides[index]
            page=Image.new('RGB',(width,height),color(slide.background.fill))
            draw=ImageDraw.Draw(page)
            def text(frame,x,y,w,h,cell=False):
                para=frame.paragraphs[0]
                size=round(para.font.size*scale)
                face=font(max(1,size))
                lines=frame.text.splitlines()
                align=str(para.alignment)
                if cell:
                    y+=(h-len(lines)*size*1.25)/2
                for line in lines:
                    length=face.getlength(line)
                    left=x+(w-length if 'RIGHT' in align else (w-length)/2 if cell else 0)
                    draw.text((left,y),line,font=face,fill='#'+str(para.font.color.rgb),anchor='lt',
                              stroke_width=int(bool(para.font.bold) and size>=18))
                    y+=size*1.25
            for shape in slide.shapes:
                x,y,w,h=[round(v*scale) for v in (shape.left,shape.top,shape.width,shape.height)]
                if shape.shape_type==13:
                    with Image.open(BytesIO(shape.image.blob)) as image:
                        if image.width*image.height>20000000: raise ValueError('image too large')
                        page.paste(image.convert('RGB').resize((w,h)),(x,y))
                elif shape.has_table:
                    table=shape.table
                    for row in table.rows:
                        left=x
                        for cell,col in zip(row.cells,table.columns):
                            cw,ch=col.width*scale,row.height*scale
                            draw.rectangle((left,y,left+cw,y+ch),color(cell.fill),'white')
                            text(cell.text_frame,left,y,cw,ch,True)
                            left+=cw
                        y+=row.height*scale
                elif shape.has_text_frame and shape.text:
                    text(shape.text_frame,x,y,w,h)
                elif shape.shape_type==1:
                    draw.rectangle((x,y,x+w,y+h),color(shape.fill))
            canvas.paste(page,((n%2)*(width+6),(n//2)*(height+6)))
        path='proof-'+'-'.join(str(i+1) for i in batch)+'.png'
        canvas.quantize(colors=240,method=Image.Quantize.FASTOCTREE).save(path)
        result.append(path)
    return result

def check(fmt):
    errors=[]
    if fmt=='pptx':
        from pptx import Presentation
        doc=Presentation('document.pptx')
        dense=0
        for i,slide in enumerate(doc.slides,1):
            del errors[6:]
            shapes=list(slide.shapes)
            new=sys.argv[-1]=='new'
            # Bound the pairwise overlap pass separately from the linear checks.
            pictures=[p for p in shapes if p.shape_type==13] if new else []
            labels=[p for p in shapes if p.has_text_frame and p.text.strip()]
            if len(pictures)*len(labels)>25000:
                dense+=1
                labels=[]
            for shape in pictures:
                if min(shape.left,shape.top)<0 or shape.left+shape.width>doc.slide_width+2 or shape.top+shape.height>doc.slide_height+2:
                    errors.append(f'slide {i} image outside slide')
                for other in labels:
                    if (max(shape.left,other.left)<min(shape.left+shape.width,other.left+other.width) and
                        max(shape.top,other.top)<min(shape.top+shape.height,other.top+other.height)):
                        errors.append(f'slide {i} image overlaps text')
                        break
            for j,shape in enumerate(shapes,1):
                if not shape.has_text_frame or not shape.text.strip() or shape.rotation: continue
                if min(shape.left,shape.top)<-25400 or shape.left+shape.width>doc.slide_width+25400 or shape.top+shape.height>doc.slide_height+25400:
                    errors.append(f'slide {i} box {j} outside slide')
                if sys.argv[-1]=='new':
                    p=shape.text_frame.paragraphs[0]
                    if p.font.size:
                        size=round(p.font.size.pt)
                        lines=sum(max(1,math.ceil(font(size).getlength(s)/max(1,shape.width/12700))) for s in shape.text.splitlines())
                        if lines*size > shape.height/12700+3:errors.append(f'slide {i} box {j} text too tall')
        note=f'PPTX {len(doc.slides)}장 도형 경계 검사 · 실제 글꼴 배치 미확인'
        if dense: note+=f' · 복잡한 {dense}장 겹침 검사 생략'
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
    images=[]
    if fmt=='pptx' and sys.argv[-1]=='new' and not errors:
        try:
            images=proof(doc)
            note+=f' · {min(16,len(doc.slides))}장 배치 미리보기'
        except (ValueError, TypeError, AttributeError, KeyError, OSError, IndexError, OverflowError):
            # Optional proofs must not discard the boundary checks.
            pass
    return dict(note=note,errors=errors[:6],images=images)
print(json.dumps(check(sys.argv[1])))
