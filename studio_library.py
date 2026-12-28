"""Private project data, updated with optimistic locking. Never use client paths."""
import fcntl
import json
import os
import re
import secrets
import shutil
import tempfile
from pathlib import Path

BASE = Path(__file__).resolve().parent
MAX = 512 * 1024 * 1024
SECRET = re.compile(r'-----BEGIN [A-Z ]*PRIVATE KEY-----|(?:(?<![A-Za-z0-9])sk-|(?:\\[nrt]|\\u[0-9a-fA-F]{4}|%[0-9a-fA-F]{2})sk-|sk-(?:proj-|ant-))(?:proj-|ant-)?[\w-]{20,}|github_pat_\w{20,}|gh[pousr]_\w{25,}|AIza[\w-]{30,}',re.ASCII)

def zip_name(info):
    """Korean Windows archives store cp949 names without the UTF-8 flag."""
    if info.flag_bits & 0x800 or info.filename.isascii():
        return info.filename
    try:
        name = info.filename.encode('cp437').decode('cp949')
    except (UnicodeEncodeError, UnicodeDecodeError):
        return info.filename
    return name if name.isprintable() else info.filename

def directory(key):
    if not re.fullmatch('[0-9a-f]{16}',key) or key not in json.loads((BASE/'projects.json').read_text())['folders']:
        raise ValueError('프로젝트를 새로고침하세요.')
    root=BASE/'studio-library'/key
    if root.resolve()!=root:
        raise ValueError('프로젝트 경로 오류')
    return root

def load(root):
    p=root/'profile.json'
    return json.loads(p.read_text()) if p.is_file() else dict(version='',instructions='',memory='',assets=[])

def file_path(root, asset):
    path=root/asset['id']/asset['name']
    if path.resolve()!=path or path.parent.parent!=root or not path.is_file() or path.stat().st_size!=asset['bytes']:
        raise ValueError('프로젝트 자료를 다시 확인하세요.')
    return path

def shared(key):
    if not key:
        return []
    root=directory(key)
    return [file_path(root,a) for a in load(root)['assets'] if a.get('autoAttach',True)]

DEFAULT_DESIGN = dict(template="auto", accent="auto", rules="")


def validate_design(design):
    if not isinstance(design, dict) or set(design) != set(DEFAULT_DESIGN):
        raise ValueError("디자인 설정을 확인하세요.")
    if design["template"] not in ("auto", "editorial", "technical", "presentation"):
        raise ValueError("템플릿을 확인하세요.")
    if design["accent"] not in ("auto", "#2563EB", "#0F766E", "#7C3AED", "#B45309", "#374151"):
        raise ValueError("강조 색상을 확인하세요.")
    value = design["rules"]
    if not isinstance(value, str) or len(value.encode()) > 2000 or SECRET.search(value) or "\0" in value:
        raise ValueError("디자인 지침을 확인하세요.")
    return design


def library(req,stream):
    key=req['folderID']
    root=directory(key)
    if req['method']=='read':
        result = load(root)
        result.setdefault("design", DEFAULT_DESIGN.copy())
        return result
    if req['method'] not in ('save','store-originals'):
        raise ValueError('잘못된 요청입니다.')
    root.mkdir(mode=0o700,parents=True,exist_ok=True)
    rejected=req.get('dismissed',load(root).get('dismissed',[]))
    if not isinstance(rejected,list) or len(rejected)>128 or not all(isinstance(x,str) and re.fullmatch('[0-9a-f]{64}',x) for x in rejected):
        raise ValueError('기억 후보 목록을 확인하세요.')
    note=req['memory']
    rules=req['instructions']
    if len((rules+note).encode())>16000 or SECRET.search(rules+note) or '\0' in rules+note:
        raise ValueError('지침과 기억은 합계 16KB 이내로 작성하고 인증정보를 제외하세요.')
    with tempfile.TemporaryDirectory(dir=root) as folder:
        added=[]
        total=0
        for item in req['files']:
            name=item['name']
            size=item['bytes']
            if not name or name.startswith('.') or Path(name).name!=name or re.search(r'[\\:\x00-\x1f]|credential|password|private.key|secret',name,re.I):
                raise ValueError('공용 자료 이름을 확인하세요.')
            if type(size)!=int or size<0 or total+size>MAX or len(added)>=128:
                raise ValueError('자료는 최대 128개, 합계 512 MiB입니다.')
            total+=size
            uid=secrets.token_hex(12)
            target=Path(folder)/uid
            target.mkdir()
            with (target/name).open('xb') as out:
                tail=b''
                while size:
                    block=stream.read(min(1024*1024,size))
                    if not block:
                        raise ValueError('자료 전송이 중단됐습니다.')
                    if SECRET.search((tail+block).decode('utf-8','ignore')):
                        raise ValueError('인증정보가 포함된 자료는 저장할 수 없습니다.')
                    tail=block[-128:]
                    out.write(block)
                    size-=len(block)
            added.append(dict(id=uid,name=name,bytes=item['bytes'],autoAttach=req['method']!='store-originals'))
        if stream.read(1):
            raise ValueError('자료 크기를 확인하세요.')
        with (BASE/'projects.lock').open('a') as lock:
            fcntl.flock(lock,fcntl.LOCK_EX)
            old=load(directory(key))
            if old['version']!=req['version']:
                raise ValueError('다른 창에서 변경됐습니다. 다시 열어 주세요.')
            retained=[a for a in old['assets'] if a['id'] in req['keep']]
            assets=retained+added
            if len({a['name'].casefold() for a in assets})!=len(assets):
                raise ValueError('같은 이름의 자료가 있습니다.')
            if len(assets)>128 or sum(a['bytes'] for a in assets)>MAX:
                raise ValueError('자료는 최대 128개, 합계 512 MiB입니다.')
            automatic=[a for a in assets if a.get('autoAttach',True)]
            if len(automatic)>64:
                raise ValueError('자동 첨부는 64개까지입니다. 추가할 파일의 자동 첨부를 끄면 원본을 보관할 수 있습니다.')
            design=validate_design(req.get("design", old.get("design", DEFAULT_DESIGN)))
            profile=dict(design=design,version=secrets.token_hex(8),instructions=rules,memory=note,assets=assets,dismissed=rejected)
            tmp=Path(folder)/'profile.json'
            tmp.write_text(json.dumps(profile,ensure_ascii=False))
            for a in added:
                os.rename(Path(folder)/a['id'],root/a['id'])
            os.replace(tmp,root/'profile.json')
            for a in old['assets']:
                if a not in retained:
                    shutil.rmtree(root/a['id'],ignore_errors=True)
            return profile
