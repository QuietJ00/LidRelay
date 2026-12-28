"""Receive a single LidRelay submission over SSH stdin."""
import base64
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time

os.umask(0o077)
BASE = Path(__file__).resolve().parent
sys.path.insert(0,str(BASE))
import studio_library, receipts, hashlib, zipfile, zlib
MAX_BYTES = 512 * 1024 * 1024


SOURCES = set("""rb py js jsx ts tsx mjs cjs go rs swift java kt kts c cc cpp h hpp cs html css scss vue svelte sh sql
md txt json yaml yml toml xml proto dart gradle pbxproj xcscheme storyboard xib csproj sln php r m mm graphql prisma
cmake csv tsv geojson sha256 command svg""".split())
ASSETS = set('wasm tflite onnx mp4 webm mp3 wav png jpg jpeg gif webp woff woff2 zip'.split())
MODELS = {'wasm', 'tflite', 'onnx'}
NAMED = {'Makefile', 'Dockerfile', 'Gemfile', 'Info.plist', 'go.mod', 'go.sum'}
SKIPPED = re.compile(r'(?i)secret|credential|password|private[_-]?key|token|^(?:google-services\.json|vendor|node_modules|dist|build|coverage|'
                     r'fixtures_private|package-lock\.json|pnpm-lock\.yaml|yarn\.lock|__MACOSX|\.DS_Store|\._.*|\.git(?:ignore|attributes|keep)|'
                     r'\.editorconfig|\.prettierrc|\.eslintrc(?:\.json)?|\.nojekyll|\.nvmrc)$')
PART = re.compile(r'[\w@(\[][\w .@+()\[\]-]*')
CHANGE = re.compile(r'(?i)수정|고쳐|고치|추가|변경|바꿔|바꾸|개선|구현|완성|리팩|만들|삭제|제거|적용|업데이트|최적화|버그|오류|'
                    r'\b(?:fix|add|change|edit|modify|update|improve|implement|refactor|remove|build|repair|redesign)\b')


def web_project_bundle(path, request=''):
    """Turn a website archive into a project that can be edited and operated in the browser.

    Paths are never unpacked. Unsafe names still reject the archive. Files that a
    project cannot carry are listed in the job instead of failing the submission.
    """
    import zipfile, unicodedata
    if not zipfile.is_zipfile(path):
        return None
    def suffix(name):
        return Path(name).suffix.lower()[1:]
    with zipfile.ZipFile(path) as z:
        members = [(unicodedata.normalize('NFC',studio_library.zip_name(m)),m) for m in z.infolist() if not m.is_dir()]
        members = [(n,m) for n,m in members if '__MACOSX' not in n.split('/') and n.rpartition('/')[2]!='.DS_Store']
        if not any(n.rpartition('/')[2]=='index.html' for n,_ in members):
            return None
        code = sum(suffix(n) in ('html','css','js','mjs','jsx','ts','tsx','vue','svelte') for n,_ in members)
        if not any(suffix(n) in MODELS for n,_ in members) and not (code>1 and CHANGE.search(request)):
            return None
        if len(members)>2000 or sum(m.file_size for _,m in members)>MAX_BYTES:
            raise ValueError('프로젝트 ZIP이 너무 큽니다. 파일 2,000개, 압축 해제 512MiB까지 첨부할 수 있습니다.')
        top = members[0][0].partition('/')[0]+'/'
        if not all(n.startswith(top) for n,_ in members):
            top=''
        sources, assets, excluded, seen = {}, [], [], set()
        size = 0
        for name,m in members:
            shown = ''.join(c if c.isprintable() else '?' for c in name)[-80:]
            parts = name.split('/')
            hidden = [p for p in parts if p.startswith('.') and not SKIPPED.search(p)]
            if (not all(parts) or hidden or '..' in parts or '\\' in name or re.search(r'[\x00-\x1f\x7f]',name)
                    or (m.external_attr>>16)&0o170000==0o120000):
                raise ValueError(f'프로젝트 ZIP에 보호된 경로가 있습니다 · {shown}')
            if m.flag_bits&1:
                raise ValueError('암호화된 ZIP은 지원하지 않습니다. 암호를 해제한 뒤 첨부하세요.')
            key=name[len(top):]
            if key.casefold() in seen or not key:
                raise ValueError(f'프로젝트 ZIP에 같은 이름의 파일이 있습니다 · {shown}')
            seen.add(key.casefold())
            kind = suffix(key)
            if (len(key.encode())>180 or any(SKIPPED.search(p) or not PART.fullmatch(p) for p in key.split('/'))
                    or not (kind in SOURCES or kind in ASSETS or key.rpartition('/')[2] in NAMED)):
                excluded.append(key)
                continue
            if kind in ASSETS:
                assets.append((key,m))
                continue
            size+=m.file_size
            if size>12*1024*1024:
                raise ValueError('프로젝트 ZIP의 소스 텍스트는 합계 12MiB까지 첨부할 수 있습니다.')
            raw=z.read(m)
            for encoding in ('utf-8','cp949'):
                try:
                    body=raw.decode(encoding)
                    break
                except UnicodeDecodeError:
                    body=None
            if body is None or '\0' in body:
                excluded.append(key)
            else:
                sources[key]=body
        if not any(k.rpartition('/')[2]=='index.html' for k in sources):
            return None
        header=json.dumps(dict(sources=sources,assets=[[k,m.file_size] for k,m in assets],
                               excluded=[x[-160:] for x in excluded]),ensure_ascii=False).encode()
        if len(header)>32*1024*1024 or len(header)+sum(m.file_size for _,m in assets)+5>MAX_BYTES:
            raise ValueError('프로젝트 ZIP이 너무 큽니다. 필요한 폴더만 압축해 첨부하세요.')
        dest=path.parent/'project.mp-source.txt'
        with dest.open('xb') as f:
            f.write(b'LR2\n'+header+b'\n')
            for _,m in assets:
                with z.open(m) as src:
                    while block:=src.read(1024*1024):
                        f.write(block)
        return dest


def sweep():
    """Remove private staging folders left by a bridge that was killed."""
    limit=time.time()-86400
    for pattern in ('input-*','extract-*'):
        for folder in BASE.glob(pattern):
            try:
                if re.fullmatch(r'(?:input|extract)-[a-z0-9_]{8}',folder.name) and not folder.is_symlink() and folder.is_dir() and folder.stat().st_mtime<limit:
                    shutil.rmtree(folder,ignore_errors=True)
            except OSError:
                continue


def submit(data, stream=None):
    if data.get('format')=='library':
        return studio_library.library(data,stream)
    key = data.get("requestID")
    if data.get("format") == "receipt":
        with receipts.journal(key) as path:
            return receipts.cancel(path) if data.get("cancel") is True else receipts.previous(path)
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
    if not request or len(request.encode()) > 30000:
        raise ValueError('요청을 1자 이상, 최대 30KB로 입력하세요.')
    # A list item is not a command option.
    argument = ' '+request if request.startswith('-') else request
    if profile not in ('economy', 'balanced', 'deep') or kind not in (
            'agent','auto','pdf','pptx','xlsx','docx','md','txt','code','edit'):
        raise ValueError('형식 또는 프로필을 확인하세요.')
    shared=studio_library.shared(data['folderID']) if data.get('folderID') and not data.get('parentID') else []
    if len(files)+len(shared)>64 and shared:
        raise ValueError('직접 첨부와 프로젝트 자동 첨부는 합계 64개까지입니다.')
    if len(files)>64:
        raise ValueError('파일은 최대 64개입니다.')
    direct = [str(BASE/'doc-runtime/bin/python'),'-I','-B',str(BASE/'ref-process.py'),'agent','Agent',argument,'--automatic','--profile',profile]
    command = [str(BASE/'lidrelay-runner'),'ask',argument,'--profile',profile]
    permission=data.get('permission','manual')
    if permission not in ('manual','auto','turbo'): raise ValueError('권한 설정을 확인하세요.')
    bundle=None
    if kind=='auto' and (permission!='manual' or data.get('folderID') or data.get('parentID') or any(f['name'].endswith('.mp-source.txt') for f in files)):
        command=direct
    elif kind == 'agent':
        command[1]='agent'
    elif kind == 'edit':
        command.append('--keep-layout')
    elif kind != 'auto':
        command.extend(['--format',kind])
        if kind == 'pptx':
            command.append('--new-layout')
    refs=[]
    sweep()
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
            # A presentation, a branch or a follow-up reads the archive as reference material.
            project = (kind=='auto' and not data.get('parentID') and not data.get('reference') and not options.get('fork')
                       and not any(f['name'].lower().endswith('.pptx') for f in files))
            if project and name.lower().endswith('.zip'):
                try:
                    converted=web_project_bundle(path,request)
                except (zipfile.BadZipFile,NotImplementedError,EOFError,zlib.error):
                    raise ValueError(f'압축 파일이 손상되어 열 수 없습니다 · {name[-80:]}')
                if converted:
                    if bundle:
                        raise ValueError('소스 폴더 또는 프로젝트 ZIP 하나만 첨부하세요.')
                    bundle=converted
                    command=direct
                    continue
            if name.endswith('.mp-source.txt'):
                if bundle or kind!='auto' or path.stat().st_size>MAX_BYTES:
                    raise ValueError('소스 폴더 하나만 첨부하세요.')
                bundle=path
            else:
                refs.append(path)
        if stream is not None and stream.read(1):
            raise ValueError('첨부 파일 크기가 일치하지 않습니다.')
        if data.get('folderID') and not data.get('parentID'):
            for path in shared:
                total+=path.stat().st_size
                if total>MAX_BYTES:
                    raise ValueError('프로젝트 자료와 첨부 합계는 512 MiB까지입니다.')
                refs.append(path)
        if data.get('autoResume') is True:
            command.append('--auto-resume')
        for path in refs:
            command.extend(['--ref',str(path)])
        command.append('--preview'  if data.get('preview') else '--yes')
        env=os.environ.copy()
        if len(json.dumps(options).encode())>90000: raise ValueError('작업 설정이 너무 큽니다.')
        env['LR_WORK_OPTIONS']=json.dumps(options,ensure_ascii=False)
        env['LIDRELAY_PERMISSION']=permission
        # A stored project file that intake protects is left out and reported, never sent.
        env['LIDRELAY_OPTIONAL_REFS']=json.dumps([str(path) for path in shared])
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
