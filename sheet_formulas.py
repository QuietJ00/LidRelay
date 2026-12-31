"""Calculate the limited formulas in a generated workbook.

Every accepted formula is computed here, so circular references, division by zero and
text in arithmetic are found before delivery, and viewers that do not recalculate
still show the right numbers. Nothing is ever evaluated as code.
"""
import math
import re

TOKEN = re.compile(r"""\s*(?:
    (?P<ref>(?:(?:'(?:[^']|'')+'|[^\W\d]\w*)!)?(?:\$?[A-Za-z]{1,2}\$?[1-9]\d{0,3}(?::\$?[A-Za-z]{1,2}\$?[1-9]\d{0,3})?|\$?[A-Za-z]{1,2}:\$?[A-Za-z]{1,2}|\$?[1-9]\d{0,3}:\$?[1-9]\d{0,3})(?![\w(!:.]))
  | (?P<number>\d+(?:\.\d+)?(?:[eE][+-]?\d+)?|\.\d+)
  | (?P<text>"(?:[^"]|"")*")
  | (?P<bool>(?:TRUE|FALSE)\b(?!\())
  | (?P<name>[A-Za-z]+)(?=\()
  | (?P<op><=|>=|<>|[-+*/^&=<>(),%])
)""", re.X | re.I)
REFERENCE = re.compile(r"(?<![A-Za-z0-9_])\$?[A-Za-z]{1,2}\$?[1-9]\d{0,3}(?![A-Za-z0-9_(])")
FUNCTIONS = {"SUM", "AVERAGE", "MIN", "MAX", "COUNT", "COUNTA", "MEDIAN", "ROUND", "ABS", "INT", "SQRT",
             "IF", "IFERROR", "AND", "OR", "NOT", "SUMIF", "COUNTIF", "AVERAGEIF",
             "SUMIFS", "COUNTIFS", "AVERAGEIFS"}
# SUM(B:B) or SUM(2:2). Only inside a known function, so that a text such as "=A:B" stays a text.
WHOLE = re.compile(r"(?<![\w.])(?:" + "|".join(sorted(FUNCTIONS)) + r")\([^\"]*?(?<![\w:.])"
                   r"(?:\$?[A-Z]{1,2}:\$?[A-Z]{1,2}|\$?[1-9]\d{0,3}:\$?[1-9]\d{0,3})(?![\w(:.])", re.I)
ALL_ROWS, ALL_COLUMNS = 1_048_576, 16_384


class CellError(Exception):
    """An error value such as #DIV/0!, which IFERROR may handle."""


class Unsupported(ValueError):
    pass


def tokens(source):
    result, at = [], 0
    source = source.rstrip()
    while at < len(source):
        match = TOKEN.match(source, at)
        if not match:
            raise Unsupported(source[at:at+20])
        kind = match.lastgroup
        result.append((kind, match[kind]))
        at = match.end()
    return result


def looks_like_formula(value):
    """Text that starts with = and names a cell. Other such text stays literal."""
    if re.fullmatch(r"={3,}.*|==.*=\s*", value, re.S):
        return False  # A divider such as === Q1 ===. No formula starts like this.
    source = re.sub(r'"[^"]*"', "", value)
    return value.startswith("=") and bool(REFERENCE.search(source) or WHOLE.search(source))


class Parser:
    """Precedence climbing. Produces nested tuples."""
    LEVELS = [("=", "<>", "<", ">", "<=", ">="), ("&",), ("+", "-"), ("*", "/"), ("^",)]

    def __init__(self, source):
        self.items, self.at, self.depth = tokens(source), 0, 0

    def peek(self):
        return self.items[self.at] if self.at < len(self.items) else (None, None)

    def take(self, value=None):
        item = self.peek()
        if item[0] is None or (value is not None and item != ("op", value)):
            raise Unsupported(f"{value or '값'} 필요")
        self.at += 1
        return item

    def parse(self):
        tree = self.binary(0)
        if self.peek()[0] is not None:
            raise Unsupported(self.peek()[1])
        return tree

    def binary(self, level):
        if level == len(self.LEVELS):
            return self.unary()
        left = self.binary(level + 1)
        while self.peek()[0] == "op" and self.peek()[1] in self.LEVELS[level]:
            op = self.take()[1]
            left = (op, left, self.binary(level + 1))
        return left

    def unary(self):
        self.depth += 1
        if self.depth > 40:
            raise Unsupported("중첩이 너무 깊음")
        kind, value = self.take()
        if kind == "op" and value in "+-":
            inner = self.unary()
            tree = ("neg", inner) if value == "-" else inner
        elif kind == "op" and value == "(":
            tree = self.binary(0)
            self.take(")")
        elif kind == "number":
            tree = ("value", float(value) if re.search(r"[.eE]", value) else int(value))
        elif kind == "text":
            tree = ("value", value[1:-1].replace('""', '"'))
        elif kind == "bool":
            tree = ("value", value.upper() == "TRUE")
        elif kind == "ref":
            tree = ("ref", value)
        elif kind == "name":
            name, args = value.upper(), []
            if name not in FUNCTIONS:
                raise Unsupported(name)
            self.take("(")
            while True:
                args.append(self.binary(0))
                if self.take()[1] == ")":
                    break
                if self.items[self.at-1] != ("op", ","):
                    raise Unsupported(", 필요")
            tree = ("call", name, args)
        else:
            raise Unsupported(value)
        while self.peek() == ("op", "%"):
            self.take()
            tree = ("/", tree, ("value", 100))
        self.depth -= 1
        return tree


def column(name):
    number = 0
    for c in name.upper():
        number = number * 26 + ord(c) - 64
    return number


def numeric(value):
    return isinstance(value, (int, float)) and not isinstance(value, bool)


def text_number(value):
    """The number that Excel reads in a text such as "7", "1,000" or "5%", or None."""
    found = re.fullmatch(r"\s*([+-]?(?:\d{1,3}(?:,\d{3})+|\d+)(?:\.\d*)?(?:[eE][+-]?\d+)?|[+-]?\.\d+)\s*(%?)\s*", value, re.A)
    if not found:
        return None
    number = float(found[1].replace(",", "")) / (100 if found[2] else 1)
    return int(number) if number.is_integer() and abs(number) < 1e15 else number


class Book:
    """sheets: {name: rows}. A cell holds a value, or a formula when formulas has its key."""

    def __init__(self, sheets, formulas):
        self.sheets = {name.casefold(): rows for name, rows in sheets.items()}
        self.trees = {}
        for (name, row, col), source in formulas.items():
            try:
                self.trees[name.casefold(), row, col] = Parser(source[1:]).parse()
            except Unsupported as error:
                raise ValueError(f"{name}!{letters(col)}{row}: 지원하지 않는 수식 {source[:60]} ({error}). "
                                 "값으로 쓰거나 지원 함수로 바꾸세요.") from None
        # A reference to whole columns or rows ends where the last cell of any sheet is used.
        # One limit for all sheets keeps such ranges equally long.
        rows = [row for sheet in self.sheets.values() for row in sheet]
        self.last_row = max([len(sheet) for sheet in self.sheets.values()] + [key[1] for key in self.trees] + [1])
        self.last_column = max([len(row) for row in rows] + [key[2] for key in self.trees] + [1])
        self.done, self.active, self.budget = {}, set(), 20_000_000

    def cell(self, key):
        if key in self.done:
            value = self.done[key]
            if isinstance(value, CellError):
                raise value
            return value
        if key not in self.trees:
            rows = self.sheets[key[0]]
            row = rows[key[1]-1] if key[1] <= len(rows) else []
            return row[key[2]-1] if key[2] <= len(row) else None
        if key in self.active:
            raise ValueError("순환 참조")
        self.active.add(key)
        try:
            value = self.scalar(self.trees[key], key[0])
            if value is None:
                value = 0
            if isinstance(value, float) and not math.isfinite(value):
                raise CellError("#NUM!")
        except CellError as error:
            self.done[key] = error
            raise
        except OverflowError:
            self.done[key] = CellError("#NUM!")
            raise self.done[key] from None
        finally:
            self.active.discard(key)
        self.done[key] = value
        return value

    def prepare(self, key):
        """Calculate what key depends on first, so that a long chain needs no deep recursion."""
        self.active.clear()
        stack, seen = [(key, False)], set()
        while stack:
            key, ready = stack.pop()
            if ready:
                try:
                    self.cell(key)
                except (CellError, ValueError):
                    pass  # Reported where the value is used, if it is used at all.
                continue
            if key in seen or key in self.done:
                continue
            seen.add(key)
            stack.append((key, True))
            trees = [self.trees[key]]
            while trees:
                tree = trees.pop()
                if tree[0] == "ref":
                    try:
                        found = self.area(tree[1], key[0])
                    except ValueError:
                        continue
                    stack.extend((k, False) for k in found if k in self.trees and k not in seen)
                elif tree[0] == "call":
                    trees.extend(tree[2])
                elif tree[0] != "value":
                    trees.extend(tree[1:])

    def area(self, text, sheet):
        name, _, ref = text.rpartition("!")
        if name:
            sheet = name.strip("'").replace("''", "'").casefold()
            if sheet not in self.sheets:
                raise ValueError(f"없는 시트 {name}")
        points = [re.fullmatch(r"([A-Z]*)(\d*)", p.upper()) for p in ref.replace("$", "").split(":")]
        cols = sorted(column(p[1]) for p in points) if points[0][1] else [1, self.last_column]
        rows = sorted(int(p[2]) for p in points) if points[0][2] else [1, self.last_row]
        count = (cols[-1]-cols[0]+1) * (rows[-1]-rows[0]+1)
        self.budget -= count
        if self.budget < 0:
            raise ValueError("수식이 참조하는 범위가 너무 큽니다")
        return [(sheet, r, c) for r in range(rows[0], rows[-1]+1) for c in range(cols[0], cols[-1]+1)]

    def unused(self, tree):
        """How many empty cells of whole columns or rows lie behind the last used cell."""
        ref = tree[1].rpartition("!")[2].replace("$", "").upper() if tree[0] == "ref" else ""
        first, _, last = ref.partition(":")
        if first.isalpha():
            return (abs(column(last) - column(first)) + 1) * (ALL_ROWS - self.last_row)
        if first.isdigit() and last:
            return (abs(int(last) - int(first)) + 1) * (ALL_COLUMNS - self.last_column)
        return 0

    def values(self, tree, sheet):
        """The cells of a range, or one computed value."""
        if tree[0] == "ref":
            return [self.cell(key) for key in self.area(tree[1], sheet)]
        return [self.scalar(tree, sheet)]

    def number(self, tree, sheet):
        value = self.scalar(tree, sheet)
        if value is None:
            return 0
        if isinstance(value, str):
            value = text_number(value)
            if value is None:
                raise CellError("#VALUE!")
        return value

    def scalar(self, tree, sheet):
        kind = tree[0]
        if kind == "value":
            return tree[1]
        if kind == "ref":
            keys = self.area(tree[1], sheet)
            if len(keys) != 1 or self.unused(tree):
                raise ValueError("범위는 함수 안에서만 쓸 수 있습니다")
            return self.cell(keys[0])
        if kind == "neg":
            return -self.number(tree[1], sheet)
        if kind == "call":
            return self.call(tree[1], tree[2], sheet)
        if kind == "&":
            return "".join(display(self.scalar(t, sheet)) for t in tree[1:])
        if kind in ("=", "<>", "<", ">", "<=", ">="):
            return compare(kind, self.scalar(tree[1], sheet), self.scalar(tree[2], sheet))
        a, b = self.number(tree[1], sheet), self.number(tree[2], sheet)
        if kind == "+":
            return a + b
        if kind == "-":
            return a - b
        if kind == "*":
            return a * b
        if kind == "/":
            if b == 0:
                raise CellError("#DIV/0!")
            result = a / b
            return int(result) if result.is_integer() and abs(result) < 1e15 else result
        try:
            result = float(a) ** b
        except ZeroDivisionError:
            raise CellError("#DIV/0!") from None
        if isinstance(result, complex):
            raise CellError("#NUM!")
        return int(result) if result.is_integer() and abs(result) < 1e15 else result

    def call(self, name, args, sheet):
        limits = {"ROUND": (2, 2), "ABS": (1, 1), "INT": (1, 1), "SQRT": (1, 1), "IF": (2, 3), "IFERROR": (2, 2),
                  "NOT": (1, 1), "SUMIF": (2, 3), "AVERAGEIF": (2, 3), "COUNTIF": (2, 2)}
        low, high = limits.get(name, (1, 30))
        if not low <= len(args) <= high:
            raise ValueError(f"{name} 인수 개수")
        if name == "IF":
            test = self.number(args[0], sheet)
            if test:
                return self.scalar(args[1], sheet)
            return self.scalar(args[2], sheet) if len(args) == 3 else False
        if name == "IFERROR":
            try:
                return self.scalar(args[0], sheet)
            except CellError:
                return self.scalar(args[1], sheet)
        if name in ("SUMIFS", "AVERAGEIFS", "COUNTIFS"):
            tests = args if name == "COUNTIFS" else args[1:]
            if len(tests) < 2 or len(tests) % 2:
                raise ValueError(f"{name} 인수 개수")
            picked = self.values(args[0], sheet)
            kept, rest = [True] * len(picked), self.unused(args[0])
            for area, condition in zip(tests[::2], tests[1::2]):
                tested, wanted = self.values(area, sheet), self.scalar(condition, sheet)
                if len(tested) != len(picked) or self.unused(area) != self.unused(args[0]):
                    raise ValueError(f"{name} 범위 크기가 다릅니다")
                kept = [k and matches(t, wanted) for k, t in zip(kept, tested)]
                rest = rest if matches(None, wanted) else 0
            if name == "COUNTIFS":
                return sum(kept) + rest
            name = name[:-3]
            values = [v for k, v in zip(kept, picked) if k and numeric(v)]
        elif name in ("SUMIF", "AVERAGEIF", "COUNTIF"):
            tested = self.values(args[0], sheet)
            wanted = self.scalar(args[1], sheet)
            picked = self.values(args[2], sheet) if len(args) == 3 else tested
            if len(picked) != len(tested) or len(args) == 3 and self.unused(args[0]) != self.unused(args[2]):
                raise ValueError(f"{name} 범위 크기가 다릅니다")
            hits = [v for t, v in zip(tested, picked) if matches(t, wanted)]
            if name == "COUNTIF":
                return len(hits) + (self.unused(args[0]) if matches(None, wanted) else 0)
            name = name[:-2]
            values = [v for v in hits if numeric(v)]
        elif name in ("ROUND", "ABS", "INT", "SQRT", "NOT"):
            value = self.number(args[0], sheet)
            if name == "ABS":
                return abs(value)
            if name == "INT":
                return math.floor(value)
            if name == "NOT":
                return not value
            if name == "SQRT":
                if value < 0:
                    raise CellError("#NUM!")
                return math.sqrt(value)
            # Excel rounds halves away from zero.
            from decimal import Decimal, ROUND_HALF_UP
            digits = int(self.number(args[1], sheet))
            if abs(digits) > 15:
                raise ValueError("ROUND 자릿수")
            result = Decimal(repr(value) if not isinstance(value, bool) else int(value))
            result = result.scaleb(digits).to_integral_value(ROUND_HALF_UP).scaleb(-digits)
            return int(result) if result == result.to_integral_value() else float(result)
        else:
            values = [v for tree in args for v in self.values(tree, sheet)]
            if name == "COUNTA":
                return sum(v is not None for v in values)
            if name in ("AND", "OR"):
                flags = [bool(v) for v in values if isinstance(v, (bool, int, float))]
                if not flags:
                    raise CellError("#VALUE!")
                return all(flags) if name == "AND" else any(flags)
            values = []
            for tree in args:
                if tree[0] == "ref":
                    # In a range only real numbers count.
                    values.extend(v for v in self.values(tree, sheet) if numeric(v))
                    continue
                # A value written as an argument is converted: SUM("3",TRUE) is 4.
                value = self.scalar(tree, sheet)
                value = text_number(value) if isinstance(value, str) else int(value or 0) if not numeric(value) else value
                if value is not None:
                    values.append(value)
                elif name != "COUNT":
                    raise CellError("#VALUE!")
            if name == "COUNT":
                return len(values)
        if name == "SUM":
            total = math.fsum(values)
            return sum(values) if all(isinstance(v, int) for v in values) else total
        if name in ("MIN", "MAX"):
            return (min if name == "MIN" else max)(values, default=0)
        if not values:
            raise CellError("#DIV/0!" if name == "AVERAGE" else "#NUM!")
        if name == "MEDIAN":
            values.sort()
            half = len(values) // 2
            return values[half] if len(values) % 2 else (values[half-1] + values[half]) / 2
        return math.fsum(values) / len(values)


def display(value):
    if value is None:
        return ""
    if isinstance(value, bool):
        return str(value).upper()
    if isinstance(value, float):
        return format(value, ".15g")
    return str(value)


def compare(op, a, b):
    def blank(value, other):
        if value is None:
            return "" if isinstance(other, str) else 0
        return value.casefold() if isinstance(value, str) else value

    a, b = blank(a, b), blank(b, a)
    # Excel orders numbers before text, and text before logical values.
    rank = lambda v: 2 if isinstance(v, bool) else 1 if isinstance(v, str) else 0
    if rank(a) != rank(b):
        a, b = rank(a), rank(b)
    elif rank(a) == 0:
        # Excel compares numbers at 15 significant digits, so 0.1+0.2 equals 0.3.
        a, b = (float(format(v, ".15g")) if isinstance(v, float) else v for v in (a, b))
    return {"=": a == b, "<>": a != b, "<": a < b, ">": a > b, "<=": a <= b, ">=": a >= b}[op]


def matches(value, wanted):
    op, target = "=", wanted
    if isinstance(wanted, str):
        found = re.fullmatch(r"(<=|>=|<>|=|<|>)?(.*)", wanted, re.S)
        op, target = found[1] or "=", found[2]
        if re.search(r"[*?~]", target) and op in ("=", "<>"):
            pattern = "".join(
                re.escape(part[1]) if len(part) == 2 else {"*": ".*", "?": "."}.get(part, re.escape(part))
                for part in re.findall(r"~[*?~]|.", target, re.S))
            hit = isinstance(value, str) and re.fullmatch(pattern, value, re.S | re.I) is not None
            return hit != (op == "<>")
        if target.upper() in ("TRUE", "FALSE"):
            target = target.upper() == "TRUE"
        elif text_number(target) is not None:
            target = text_number(target)
    if target == "" and isinstance(wanted, str):
        # An empty condition asks for blank cells, "<>" for filled ones.
        return (value is None or value == "" and wanted == "") != (op == "<>")
    if isinstance(value, str) and numeric(target) and op in ("=", "<>"):
        # A number stored as text meets an equal condition, but it is never larger or smaller.
        value = value if text_number(value) is None else text_number(value)
    if isinstance(value, bool) != isinstance(target, bool):
        return op == "<>"
    if value is None or isinstance(value, str) != isinstance(target, str):
        return op == "<>"
    return compare(op, value, target)


def letters(number):
    name = ""
    while number:
        number, rest = divmod(number - 1, 26)
        name = chr(65 + rest) + name
    return name


def calculate(sheets, formulas):
    """Return {(sheet, row, column): value}. Raises ValueError naming the first bad cell."""
    book, result = Book(sheets, formulas), {}
    for key in formulas:
        name, row, col = key
        where = f"{name}!{letters(col)}{row}"
        try:
            try:
                result[key] = book.cell((name.casefold(), row, col))
            except RecursionError:
                book.prepare((name.casefold(), row, col))
                result[key] = book.cell((name.casefold(), row, col))
        except CellError as error:
            raise ValueError(f"{where}: 수식 결과 오류 {error}. 참조 값을 확인하거나 IFERROR로 처리하세요.") from None
        except RecursionError:
            raise ValueError(f"{where}: 수식 연결이 너무 깁니다") from None
        except ValueError as error:
            raise ValueError(f"{where}: {error} · {formulas[key][:60]}") from None
    return result


def store(path, order, values):
    """Write the results next to their formulas. openpyxl can only save the formulas."""
    import os
    from xml.sax.saxutils import escape
    from zipfile import ZIP_DEFLATED, ZipFile
    found = {}
    for (name, row, col), value in values.items():
        found.setdefault(f"xl/worksheets/sheet{order.index(name)+1}.xml", {})[f"{letters(col)}{row}"] = value
    cell = re.compile(r'<c r="([A-Z]+\d+)"([^>]*)>(<f>.*?</f>)<v\s*(?:/>|></v>)</c>', re.S)
    staged, count = str(path) + ".part", 0

    def fill(rows):
        def one(match):
            nonlocal count
            value = rows[match[1]]
            count += 1
            attrs = re.sub(r'\s+t="[^"]*"', "", match[2])
            if isinstance(value, bool):
                attrs, text = attrs + ' t="b"', str(int(value))
            elif isinstance(value, str):
                attrs, text = attrs + ' t="str"', escape(value)
            else:
                text = repr(value)
            return f'<c r="{match[1]}"{attrs}>{match[3]}<v>{text}</v></c>'
        return one

    with ZipFile(path) as old, ZipFile(staged, "w", ZIP_DEFLATED) as new:
        for item in old.infolist():
            data = old.read(item)
            if item.filename in found:
                data = cell.sub(fill(found[item.filename]), data.decode()).encode()
            new.writestr(item, data)
    if count != len(values):
        os.unlink(staged)
        raise ValueError("Formula results could not be stored")
    os.replace(staged, path)


def fill(path):
    """Store the results in a finished workbook that has none, as a library that only writes formulas leaves it.

    Programs that show a file without calculating would present empty cells. Returns the
    number of results. Anything outside the supported formulas raises and changes nothing.
    """
    import mimetypes
    mimetypes.knownfiles = []  # openpyxl reads these system files, which the sandbox denies.
    import datetime
    from openpyxl import load_workbook
    from openpyxl.utils.datetime import to_excel
    dated = (datetime.date, datetime.time, datetime.timedelta)
    book, stored = load_workbook(path), load_workbook(path, data_only=True)
    if book.chartsheets:
        raise ValueError("chart sheet")
    sheets, formulas, size = {}, {}, 0
    for sheet in book.worksheets:
        size += sheet.max_row * sheet.max_column
        if size > 300_000:
            raise ValueError("too large")
        rows = sheets[sheet.title] = []
        for cells in sheet.iter_rows():
            # Excel calculates with the day number behind a date.
            rows.append([to_excel(cell.value, book.epoch) if isinstance(cell.value, dated) else cell.value
                         for cell in cells])
            for cell in cells:
                if cell.data_type == "f" and isinstance(cell.value, str):
                    if stored[sheet.title][cell.coordinate].value is not None:
                        raise ValueError("already calculated")
                    formulas[sheet.title, cell.row, cell.column] = cell.value
                elif cell.data_type == "e" or not isinstance(cell.value, (str, int, float, type(None), *dated)):
                    raise ValueError("unsupported value")
    results = calculate(sheets, formulas)
    if results:
        store(path, book.sheetnames, results)
    return len(results)


if __name__ == "__main__":
    import sys
    try:
        print(fill(sys.argv[1]))
    except Exception as error:
        sys.exit(str(error)[:300])
