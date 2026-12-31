"""No real network or user credentials in CI."""
import hashlib
import io
import json
from pathlib import Path
import runpy
import tempfile
import unittest
from unittest.mock import patch

module = runpy.run_path(str(Path(__file__).resolve().parents[1]/"runner/src/guard/resource.py"))
download = module["download"]
URL = "https://huggingface.co/sample/test/resolve/main/model.safetensors"


def model():
    header = json.dumps({"tensor":{"dtype":"I8","shape":[3],"data_offsets":[0,3]}}).encode()
    return len(header).to_bytes(8,"little") + header + b"123"


class Reply(io.BytesIO):
    def __init__(self, body, status=200, **headers):
        super().__init__(body)
        self.status = status
        self.headers = {"Content-Length":str(len(body)), **headers}

    def getheader(self, name, default=None):
        return self.headers.get(name, default)


class Resources(unittest.TestCase):
    def receive(self, replies, name="model.safetensors", pin="", limit=1024):
        def fetch(url):
            reply = replies.pop(0)
            return reply, reply
        with tempfile.TemporaryDirectory() as tmp, patch.dict(download.__globals__,fetch=fetch):
            return download(dict(name=name,url=URL,sha256=pin,limit=limit),Path(tmp)/"payload")

    def test_model(self):
        data = model()
        expected = hashlib.sha256(data).hexdigest()
        redirect = Reply(b"",302,**{"X-Linked-Etag":'"'+expected+'"',"Location":"https://us.aws.cdn.hf.co/file"})
        self.assertTrue(self.receive([redirect,Reply(data)])["matched"])
        for body, pin in [(data,""), (data,"f"*64), (data[:-1],hashlib.sha256(data[:-1]).hexdigest())]:
            with self.assertRaises(ValueError):
                self.receive([Reply(body)],pin=pin)

    def test_reject_network(self):
        for host in ["127.0.0.1","192.168.1.5","169.254.169.254","0.0.0.0","100.64.0.1","224.1.1.1"]:
            with patch("socket.getaddrinfo", return_value=[(2,1,6,"",(host,443))]):
                with self.assertRaises(ValueError):
                    module["public_ipv4"]("example.org")
        for location in ["https://127.0.0.1/data","https://example.org/x","https://us.aws.cdn.hf.co.example.org/x"]:
            with self.assertRaises(ValueError):
                self.receive([Reply(b"",302,Location=location)])

    def test_small_hub_file(self):
        def redirect():
            return Reply(b"",307,**{"X-Linked-Etag":'"'+"a"*40+'"',"Location":"/api/resolve-cache/models/data.json"})
        self.assertFalse(self.receive([redirect(),Reply(b"{}")],"data.json")["matched"])
        with self.assertRaises(ValueError):
            self.receive([redirect(),Reply(b"{}")],"data.json","c"*64)

    def test_text(self):
        self.assertFalse(self.receive([Reply(b"x,y\n1,2")],"table.csv")["matched"])
        for reply in [Reply(b"x"*1025),Reply(b"[]",**{"Content-Length":"3"}),Reply(b"<html>"),
                      Reply(b"abc\0"),Reply(b"#!/bin/sh"),Reply(b"not json"),Reply(b"{}",403)]:
            with self.assertRaises(ValueError):
                self.receive([reply],"data.json")


if __name__ == "__main__":
    unittest.main()
