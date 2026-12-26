"""Receive a single LidRelay submission over SSH stdin."""
import base64
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile

os.umask(0o077)
BASE = Path(__file__).resolve().parent
sys.path.insert(0,str(BASE))
import studio_library, receipts, hashlib
MAX_BYTES = 512 * 1024 * 1024


def web_project_bundle(path):
    """Keep offline model web projects intact. Do not unpack paths or nested archives."""
    import zipfile, unicodedata
    if not zipfile.is_zipfile(path):
        return None
    with zipfile.ZipFile(path) as z:
        members = [m for m in z.infolist() if not m.is_dir() and not m.filename.startswith('__MACOSX/')]
        if not any(Path(m.filename).name=='index.html' for m in members) or not any(
                Path(m.filename).suffix.lower() in ('.wasm','.tflite','.onnx') for m in members):
            return None
        bad='프로젝트 ZIP에 누락 위험이 있습니다. 압축을 풀고 폴더로 첨부해 제외 목록을 확인하세요.'
        if len(members)>2000 or sum(m.file_size for m in members)>MAX_BYTES:
            raise ValueError(bad)
        top = members[0].filename.partition('/')[0]+'/'
        if not all(m.filename.startswith(top) for m in members):
            top=''
        sources, assets, seen = {}, [], set()
        size = 0
        for m in members:
            name=unicodedata.normalize('NFC',m.filename)
            if (any(not part or part.startswith('.') for part in name.split('/')) or '\\' in name
                    or (m.external_attr>>16)&0o170000==0o120000 or m.flag_bits&1):
                raise ValueError(bad)
            key=name[len(unicodedata.normalize('NFC',top)):]
            if key.casefold() in seen or not key:
                raise ValueError(bad)
            seen.add(key.casefold())
            if Path(key).suffix.lower() in ('.wasm','.tflite','.onnx','.mp4','.webm','.mp3','.wav','.png','.jpg','.jpeg','.gif','.webp','.woff','.woff2','.zip'):
                assets.append((key,m))
            else:
                size+=m.file_size
                if size>12*1024*1024:
                    raise ValueError(bad)
                sources[key]=z.read(m).decode('utf-8')
        header=json.dumps(dict(sources=sources,assets=[[k,m.file_size] for k,m in assets]),ensure_ascii=False).encode()
        if len(header)+sum(m.file_size for _,m in assets)+5>MAX_BYTES:
            raise ValueError(bad)
        dest=path.parent/'project.mp-source.txt'
        with dest.open('xb') as f:
            f.write(b'LR2\n'+header+b'\n')
            for _,m in assets:
                with z.open(m) as src:
                    while block:=src.read(1024*1024):
                        f.write(block)
        return dest


def submit(data, stream=None):
    if data.get('format')=='library':
        return studio_library.library(data,stream)
    key = data.get("requestID")
    if data.get("format") == "receipt":
        with receipts.journal(key) as path:
            return receipts.previous(path)
    digest = hashlib.sha256(json.dumps(data,sort_keys=True).encode())
    request = data['text'].strip()
    profile = data['profile']
    options = dict(data.get('options') or {})
    options.pop('reason',None)
    if profile == 'smart':
        complex_task = re.search(r'보안|마이그레이션|리팩토링|아키텍처|전수|인증|security|refactor|migration|architecture',request,re.I)
        small = re.search(r'오탈자|맞춤법|정렬|여백|번역|typo|spelling|padding|translate',request,re.I)
        if complex_task or len(request)>500 or len(data['files'])>3 or options.get('debate') or options.get('goals'):
            profile,options['reason']='deep','complex'
        elif small and len(request)<100 and not data['files']:
            profile,options['reason']='economy','short'
        else:
            profile,options['reason']='balanced','normal'
    kind = data['format']
    if kind == 'solo':
        if not isinstance(options.get('solo'), dict):
            raise ValueError('단독 모드에서 사용할 AI를 선택하세요.')
        kind = 'auto'
    files = data['files']
    if not request or len(request.encode()) > 30000 or request.startswith('-'):
        raise ValueError('요청 첫 글자와 길이를 확인하세요. 최대 30KB입니다.')
    if profile not in ('economy', 'balanced', 'deep') or kind not in (
            'agent','auto','pdf','pptx','xlsx','docx','md','txt','code','edit'):
        raise ValueError('형식 또는 프로필을 확인하세요.')
    shared=studio_library.shared(data['folderID']) if data.get('folderID') and not data.get('parentID') else []
    if len(files)+len(shared)>64 and shared:
        raise ValueError('직접 첨부와 프로젝트 자동 첨부는 합계 64개까지입니다.')
    if len(files)>64:
        raise ValueError('파일은 최대 64개입니다.')
    command = [str(BASE/'lidrelay-runner'),'ask',request,'--profile',profile]
    permission=data.get('permission','manual')
    if permission not in ('manual','auto','turbo'): raise ValueError('권한 설정을 확인하세요.')
    bundle=None
    if kind=='auto' and (permission!='manual' or data.get('folderID') or data.get('parentID') or any(f['name'].endswith('.mp-source.txt') for f in files)):
        command=[str(BASE/'doc-runtime/bin/python'),'-I','-B',str(BASE/'ref-process.py'),'agent','Agent',request,'--automatic','--profile',profile]
    elif kind == 'agent':
        command[1]='agent'
    elif kind == 'edit':
        command.append('--keep-layout')
    elif kind != 'auto':
        command.extend(['--format',kind])
        if kind == 'pptx':
            command.append('--new-layout')
    if data.get('autoResume') is True:
        command.append('--auto-resume')
    with tempfile.TemporaryDirectory(dir=BASE,prefix='input-') as tmp:
        total=0
        for index, item in enumerate(files):
            name=item['name']
            if not name or name.startswith('.') or Path(name).name!=name or re.search(r'[\\\x00-\x1f]',name):
                raise ValueError('파일 이름을 확인하세요.')
            if stream is None:
                content=base64.b64decode(item['data'],validate=True)
                size=len(content)
            else:
                size=item['bytes']
            if type(size) is not int or size<0 or total+size>MAX_BYTES:
                raise ValueError('첨부 용량은 합계 512MiB까지입니다.')
            total+=size
            folder=Path(tmp)/str(index)
            folder.mkdir()
            path=folder/name
            with path.open('xb') as target:
                if stream is None:
                    target.write(content)
                else:
                    while size:
                        block=stream.read(min(size,1024*1024))
                        if not block:
                            raise ValueError('첨부 파일 전송이 중단됐습니다.')
                        size-=len(block)
                        digest.update(block)
                        target.write(block)
            if kind=='auto' and name.lower().endswith('.zip'):
                converted=web_project_bundle(path)
                if converted:
                    if bundle:
                        raise ValueError('소스 폴더 또는 프로젝트 ZIP 하나만 첨부하세요.')
                    bundle=converted
                    if command[1]=='ask':
                        command=[str(BASE/'doc-runtime/bin/python'),'-I','-B',str(BASE/'ref-process.py'),'agent','Agent',request,'--automatic','--profile',profile]
                        if data.get('autoResume') is True:
                            command.append('--auto-resume')
                    continue
            if name.endswith('.mp-source.txt'):
                if bundle or kind!='auto' or path.stat().st_size>MAX_BYTES:
                    raise ValueError('소스 폴더 하나만 첨부하세요.')
                bundle=path
            else:
                command.extend(['--ref',str(path)])
        if stream is not None and stream.read(1):
            raise ValueError('첨부 파일 크기가 일치하지 않습니다.')
        if data.get('folderID') and not data.get('parentID'):
            for path in shared:
                total+=path.stat().st_size
                if total>MAX_BYTES:
                    raise ValueError('프로젝트 자료와 첨부 합계는 512 MiB까지입니다.')
                command.extend(['--ref',str(path)])
        command.append('--preview'  if data.get('preview') else '--yes')
        env=os.environ.copy()
        if len(json.dumps(options).encode())>90000: raise ValueError('작업 설정이 너무 큽니다.')
        env['LR_WORK_OPTIONS']=json.dumps(options,ensure_ascii=False)
        env['LIDRELAY_PERMISSION']=permission
        env.pop('LIDRELAY_SOURCE',None)
        if bundle:env['LIDRELAY_SOURCE']=str(bundle)
        env['LIDRELAY_FOLDER']=data.get('folderID') or ''
        if data.get('reference'):
            if not data.get('parentID'):raise ValueError('원래 대화에서 이어서 요청하세요.')
            env['LIDRELAY_ARTIFACT']=json.dumps(data['reference'])
        env['LIDRELAY_PARENT']=data.get('parentID') or ''
        def launch(token):
            if token:
                env['LIDRELAY_RECEIPT'] = token
            result=subprocess.run(command,capture_output=True,text=True,stdin=subprocess.DEVNULL,env=env)
            receipt=re.search(r'^RUN_ID (dev-\d{8}-\d{6}-[a-f0-9]{6})$',result.stdout,re.M)
            if receipt:
                return {'id':receipt[1], 'message':'작업이 등록됐습니다.' if not result.returncode else '접수 후 실행 대기 중입니다. 작업 상태를 확인하세요.'}
            if not result.returncode and data.get('preview'):
                return {'message':result.stdout[:500]}
            detail=(result.stderr or result.stdout).strip().splitlines()
            message = detail[-1] if detail else '작업을 등록할 수 없습니다.'
            message = re.sub(r'^중단: \w+ ', '', message)
            if re.search(r'(?<!\S)--[a-z]', message):
                message = '첨부 파일 형식과 크기를 확인하고 필요한 부분만 선택해 다시 보내세요.'
            raise ValueError(message[:180])
        if key and not data.get("preview"):
            return receipts.once(key,digest.hexdigest(),launch)
        return launch(None)


try:
    stream=sys.stdin.buffer
    prefix=stream.read(4)
    if prefix==b'MP2 ':
        header=stream.readline(256*1024)
        if not header.endswith(b'\n'):raise ValueError('요청 헤더가 너무 큽니다.')
        response=submit(json.loads(header),stream)
    else:
        response=submit(json.loads(prefix+stream.read(92*1024*1024+1)))
except ValueError as exc:
    response={'message':str(exc)[:180]}
except Exception:
    response={'message':'파일과 요청을 확인한 뒤 다시 시도하세요.'}
print(json.dumps(response,ensure_ascii=False))
