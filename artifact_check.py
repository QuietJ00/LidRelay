"""Offline artifact contract. Never run the submitted page during parsing."""
from html.parser import HTMLParser
import json
import re
import sys


class Artifact(HTMLParser):
    def __init__(self):
        super().__init__()
        self.parts = set()
        self.remote = False
        self.script = False
        self.inline = False

    def handle_starttag(self, tag, attrs):
        self.parts.add(tag)
        self.script = tag == "script"
        for key, value in attrs:
            if not value:
                continue
            if key in ("src", "srcset", "action", "poster") or (key == "href" and tag != "a"):
                self.remote |= not value.strip().lower().startswith(("data:", "#"))
            if key.startswith("on"):
                self.inline = True

    def handle_endtag(self, tag):
        if tag == "script":
            self.script = False

    def handle_data(self, text):
        if self.script and text.strip():
            self.inline = True

    def check(self, text):
        self.feed(text)
        self.close()
        if self.remote or self.parts & {"iframe", "object", "embed", "base"}:
            raise ValueError("Inline all assets. External dependencies are unavailable.")
        if not self.parts & {"button", "input", "select", "textarea", "canvas", "svg", "details"}:
            raise ValueError("Missing interactive controls.")
        if not self.inline and "details" not in self.parts:
            raise ValueError("No interactive behavior found.")
        if re.search(r"@import\s|url\(\s*['\"]?(?:https?:|//)", text, re.I):
            raise ValueError("Remote CSS resources are unavailable.")
        return sorted(self.parts & {"button", "input", "select", "textarea", "canvas", "svg", "details"})


if __name__ == "__main__":
    try:
        print(json.dumps(Artifact().check(sys.stdin.buffer.read(2097153).decode("utf-8"))))
    except (ValueError, AssertionError) as error:
        sys.exit(str(error))
