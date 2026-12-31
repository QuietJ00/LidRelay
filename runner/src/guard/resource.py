"""One approved public file. Embedded in the runner, never loaded from the workspace."""
import hashlib
import http.client
import ipaddress
import json
import math
import os
from pathlib import Path
import re
import socket
import ssl
import sys
from urllib.parse import urljoin, urlsplit

MIB = 1024 * 1024
TEXT = {"txt", "md", "csv", "tsv", "json", "jsonl"}
HF_CDN = {"cdn-lfs.huggingface.co", "cdn-lfs.hf.co", "cas-bridge.xethub.hf.co", "us.aws.cdn.hf.co"}


def require(condition):
    if not condition:
        raise ValueError("verification failed")


def public_ipv4(host):
    # Use a single verified IPv4 literal for the connection; retain host for TLS.
    addresses = socket.getaddrinfo(host, 443, socket.AF_INET, socket.SOCK_STREAM)
    require(addresses)
    for row in addresses:
        ip = ipaddress.ip_address(row[4][0])
        require(ip.version == 4 and ip.is_global and not ip.is_multicast and not ip.is_reserved
                and not ip.is_loopback and not ip.is_link_local and not ip.is_private)
    return addresses[0][4][0]


def fetch(url):
    target = urlsplit(url)
    require(target.scheme == "https" and target.hostname and target.netloc == target.hostname
            and not target.fragment and not re.search(r"[\s\\]", url))
    host = target.hostname
    address = public_ipv4(host)
    conn = http.client.HTTPSConnection(host, timeout=20, context=ssl.create_default_context())
    conn._create_connection = lambda *args, **kw: socket.create_connection((address, 443), 20)
    try:
        conn.request("GET", target.path + ("?" + target.query if target.query else ""),
                     headers={"User-Agent": "LidRelay/17.7", "Accept-Encoding": "identity"})
        return conn, conn.getresponse()
    except BaseException:
        conn.close()
        raise


def tensors(f, size):
    length = int.from_bytes(f.read(8), "little")
    require(2 <= length <= min(4*MIB, size-8))
    def unique(pairs):
        require(len(pairs) == len(dict(pairs)))
        return dict(pairs)
    header = json.loads(f.read(length).decode("utf8"), object_pairs_hook=unique)
    require(isinstance(header, dict))
    meta = header.pop("__metadata__", {})
    require(isinstance(meta, dict) and all(isinstance(v, str) for v in meta.values()))
    widths = dict(F64=8, F32=4, F16=2, BF16=2, I64=8, I32=4, I16=2, I8=1,
                  U64=8, U32=4, U16=2, U8=1, BOOL=1, F8_E4M3=1, F8_E5M2=1)
    spans = []
    for item in header.values():
        start, end = item["data_offsets"]
        shape = item["shape"]
        require(type(start) is int and type(end) is int and 0 <= start <= end <= size)
        require(isinstance(shape, list) and len(shape) <= 32 and
                all(type(n) is int and 0 <= n <= 2**32 for n in shape))
        require(end - start == math.prod(shape) * widths[item["dtype"]])
        spans.append((start, end))
    cursor = 0
    for start, end in sorted(spans):
        require(cursor == start)
        cursor = end
    require(cursor > 0 and cursor + 8 + length == size)


def validate(f, ext, size):
    f.seek(0)
    if ext == "safetensors":
        tensors(f, size)
    elif ext in TEXT:
        text = f.read().decode("utf-8-sig")
        require(text.strip() and "\0" not in text and not text.lstrip().startswith(("#!", "<", "version https://git-lfs")))
        if ext == "json":
            json.loads(text)
        if ext == "jsonl":
            for line in text.splitlines():
                if line.strip():
                    json.loads(line)
    elif ext == "pdf":
        require(f.read(5) == b"%PDF-")
        f.seek(max(0, size - 1024))
        require(b"%%EOF" in f.read())
    elif ext == "png":
        require(f.read(8) == b"\x89PNG\r\n\x1a\n")
    elif ext in ("jpg", "jpeg"):
        require(f.read(3) == b"\xff\xd8\xff")
    else:
        raise ValueError("unsupported file")


def download(request, dest):
    url, expected = request["url"], request["sha256"]
    ext = request["name"].rsplit(".", 1)[1].lower()
    limit = request["limit"]
    require(0 < limit <= 512*MIB)
    origin = urlsplit(url).hostname
    advertised = None
    for _ in range(4):
        conn, response = fetch(url)
        try:
            if urlsplit(url).hostname == "huggingface.co":
                pin = response.getheader("X-Linked-Etag", "").strip('"')
                # Small Git blobs have a 40-digit object ID, not a SHA-256.
                # Never treat that ID as a digest pin or replace a supplied pin.
                if pin and not (ext in TEXT and re.fullmatch("[0-9a-f]{40}", pin)):
                    require(re.fullmatch("[0-9a-f]{64}", pin) and (not expected or pin == expected))
                    expected = pin
                if response.getheader("X-Linked-Size"):
                    advertised = int(response.getheader("X-Linked-Size"))
                    require(0 < advertised <= limit)
            if response.status in (301, 302, 303, 307, 308):
                location = response.getheader("Location")
                require(location and origin == "huggingface.co" and urlsplit(url).hostname == origin)
                url = urljoin(url, location)
                target = urlsplit(url)
                require((target.hostname == origin and target.path.startswith("/api/resolve-cache/"))
                        or (target.hostname in HF_CDN and expected))
                continue
            require(response.status == 200 and response.getheader("Content-Encoding", "identity") == "identity")
            require(ext in TEXT or expected)
            length = response.getheader("Content-Length")
            if length is not None:
                require(0 < int(length) <= limit)
            else:
                require(response.chunked)
            digest = hashlib.sha256()
            size = 0
            with dest.open("xb+") as f:
                while True:
                    chunk = response.read(128 * 1024)
                    if not chunk:
                        break
                    size += len(chunk)
                    require(size <= limit)
                    digest.update(chunk)
                    f.write(chunk)
                require(size and (not length or int(length) == size) and (not advertised or advertised == size))
                actual = digest.hexdigest()
                require(not expected or actual == expected)
                validate(f, ext, size)
                f.flush()
                os.fsync(f.fileno())
            return {"sha256": actual, "bytes": size, "matched": bool(expected)}
        finally:
            conn.close()
    raise ValueError("redirect limit")


if __name__ == "__main__":
    os.umask(0o077)
    try:
        print(json.dumps(download(json.loads(sys.argv[1]), Path("payload"))))
    except Exception:
        sys.exit(1)
