import http.client
import ipaddress
import json
import re
import socket
import ssl
import subprocess
import sys
from pathlib import Path
from urllib.parse import urljoin, urlsplit, quote
from html.parser import HTMLParser

def public_page(url, limit):
    parsed = urlsplit(url)
    if parsed.scheme != 'https' or parsed.username or parsed.port:
        raise ValueError('HTTPS only')
    host = parsed.hostname
    addresses = socket.getaddrinfo(host,443,type=socket.SOCK_STREAM)
    for address in addresses:
        ip = ipaddress.ip_address(address[4][0])
        if not ip.is_global or ip.is_multicast or ip.version==6 and (ip.ipv4_mapped or ip.sixtofour or ip.teredo):
            raise ValueError('Only public IP addresses are allowed')
    conn = http.client.HTTPSConnection(host,timeout=15,context=ssl.create_default_context())
    pinned = addresses[0][4][0]
    conn._create_connection = lambda address,timeout,source: socket.create_connection((pinned,443),timeout)
    target=quote(parsed.path or '/', safe="/%:@!$&'()*+,;=-._~")
    if parsed.query:
        target+='?'+quote(parsed.query, safe="/%:@!$&'()*+,;=?-._~")
    conn.request('GET',target,headers={'User-Agent':'LidRelay/2.0'})
    response=conn.getresponse()
    if 300 <= response.status < 400 and response.getheader('Location'):
        # Never follow it here. A new address needs its own check.
        target=urljoin(url,response.getheader('Location'))
        raise ValueError(f'HTTP {response.status} · 이동한 주소: {target[:180]}')
    if not 200 <= response.status < 300:
        raise ValueError(f'HTTP {response.status}')
    return decode(response.read(limit),response.getheader('Content-Type') or '')

def decode(data,kind):
    """Text of a page in its own encoding. Files that are not text are named, not garbled."""
    name=kind.partition(';')[0].strip().lower()
    if data[:5]==b'%PDF-' or (name and not re.match(r'text/|application/(?:[\w.+-]*(?:json|xml|javascript|yaml)|x-ndjson)',name)):
        raise ValueError(f'텍스트가 아닌 형식입니다: {name or "PDF"}')
    if b'\0' in data[:1000] and data[:2] not in (b'\xff\xfe',b'\xfe\xff'):
        raise ValueError('텍스트가 아닌 형식입니다')
    found=re.search(r'charset\s*=\s*["\']?([\w-]+)',kind,re.I) or re.search(
        r'<meta[^>]{0,200}charset\s*=\s*["\']?([\w-]+)',data[:4096].decode('latin-1'),re.I)
    label=found[1].lower() if found else 'utf-8'
    if label in ('euc-kr','ks_c_5601-1987','korean','x-windows-949'): label='cp949'
    if data[:2] in (b'\xff\xfe',b'\xfe\xff'): label='utf-16'
    try:
        return data.decode(label,'replace')
    except LookupError:
        return data.decode('utf-8','replace')

class PageText(HTMLParser):
    def __init__(self):
        super().__init__()
        self.skip=None
        self.parts=[]

    def handle_starttag(self,tag,attrs):
        if not self.skip and tag in ('script','style','template','svg','noscript'):
            self.skip=tag

    def handle_endtag(self,tag):
        if self.skip==tag:
            self.skip=None

    def handle_data(self,data):
        if not self.skip:
            self.parts.append(data)

def extract(url,body):
    try:
        return extract_document(url,body)
    except (ValueError,KeyError,TypeError,AttributeError,RecursionError):
        return body[:5500]

def extract_document(url,body):
    host=urlsplit(url).hostname
    if host=='developer.mozilla.org' and urlsplit(url).path=='/api/v1/search':
        return json.dumps([{'url':'https://developer.mozilla.org'+r['mdn_url'],
                            'title':r['title'],'snippet':r.get('summary','')[:280]}
                           for r in json.loads(body)['documents'][:6] if isinstance(r,dict) and str(r.get('mdn_url','')).startswith('/')],ensure_ascii=False)
    if host=='api.openalex.org' and urlsplit(url).path=='/works':
        return json.dumps([{k:r.get(k) for k in ('title','doi','publication_year')}
                           for r in json.loads(body)['results'][:6]],ensure_ascii=False)
    if re.match(r'(?is)\ufeff?\s*(?:<\?xml[^>]*>\s*|<!--.*?-->\s*)*<(?:!doctype html|html|head|body)\b',body):
        parser=PageText()
        parser.feed(body)
        return ' '.join(' '.join(parser.parts).split())
    return body

def web(url):
    print(extract(url,public_page(url,256*1024))[:5500])

def github(a):
    paths = [Path.home()/'.local/bin/gh', Path('/opt/homebrew/bin/gh'), Path('/usr/local/bin/gh')]
    binary = next((path for path in paths if path.is_file()), None)
    if not binary:
        raise ValueError('Install GitHub CLI and run gh auth login')
    args=[str(binary),'api','--hostname','github.com','--method',a['method'],a['path']]
    payload=None
    if a['method']!='GET':
        args+=['--input','-']
        payload=json.dumps(a['body']).encode()
    with subprocess.Popen(args,stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.DEVNULL,
                          env={'HOME':str(Path.home()),'PATH':'/usr/bin:/bin','GH_PROMPT_DISABLED':'1','GH_NO_UPDATE_NOTIFIER':'1'}) as proc:
        if payload:
            proc.stdin.write(payload)
        proc.stdin.close()
        data=proc.stdout.read(32000)
        while proc.stdout.read(65536):
            pass
        if proc.wait()!=0:
            raise ValueError('GitHub request failed')
        print(data.decode('utf8','replace')[:5500] or 'OK')

if __name__ == '__main__':
    try:
        action=json.loads(Path(sys.argv[1]).read_text())
        if action['tool']=='web':
            web(action['url'])
        else:
            github(action)
    except Exception as exc:
        sys.exit(str(exc)[:240])
