import http.client
import ipaddress
import json
import socket
import ssl
import subprocess
import sys
from pathlib import Path
from urllib.parse import urlsplit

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
    target=parsed.path or '/'
    if parsed.query:
        target+='?'+parsed.query
    conn.request('GET',target,headers={'User-Agent':'LidRelay/2.0'})
    response=conn.getresponse()
    if not 200 <= response.status < 300:
        raise ValueError(f'HTTP {response.status}')
    return response.read(limit).decode('utf-8','replace')

def web(url):
    print(public_page(url,16000)[:5500])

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
