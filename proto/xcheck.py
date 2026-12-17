#!/usr/bin/env python3
"""Prototype of `x check` for X v0.1 (the language in docs/SPEC.md).

Usage: python xcheck.py <app folder | src folder | file.x ...> [--json]

Reads every .x file of one program, parses it and prints one line per problem:

    src/app.x:12: E203 Order has no field 'stauts' (did you mean 'status'?)

It does what a compiler front end does before code generation: syntax, names,
field and relation types, members used in queries and `out` shapes, endpoint
calls made by the apps, admin fields and options. Where the program leaves a
type open (extern models, JSON values) it stays quiet: a missed error is better
than a wrong one.

Codes: E100 lexing  E101 indentation  E102 unknown block  E104 syntax
E105 unknown setting  E201 unknown type  E202 duplicate  E203 unknown member
E204 has-many without a back reference  E205 not a value of the enum
E206 unknown name  E207 unknown config key  E208 bad arguments  E209 enum columns
E210 unknown out shape  E301 no such endpoint  E302 endpoint has no such param
E304 duplicate endpoint  E305 unknown rate  E310 unknown element  E311 unknown
modifier  E401 admin: unknown model  E402 admin: no such field  E403 admin:
unknown option  E404 admin: not a has-many relation  E502 queue: not a job
"""
import sys, os, re, json, difflib

# ---------------------------------------------------------------- report
class Report:
    def __init__(self):
        self.items, self.seen = [], set()

    def add(self, file, line, code, msg, hint=None):
        key = (file, line, code, msg)
        if key in self.seen:
            return
        self.seen.add(key)
        self.items.append({'file': file, 'line': line, 'code': code, 'message': msg, 'hint': hint})

REP = Report()

def near(word, choices):
    m = difflib.get_close_matches(word, list(choices), n=1, cutoff=0.75)
    return f"did you mean '{m[0]}'?" if m else None

# ---------------------------------------------------------------- lexer
class Tok:
    __slots__ = ('k', 'v', 'line', 'sp', 'parts')

    def __init__(self, k, v, line, sp, parts=None):
        self.k, self.v, self.line, self.sp, self.parts = k, v, line, sp, parts

    def __repr__(self):
        return f'{self.k}:{self.v!r}'

OPS = ['...', '..', '?.', '??', '=>', '->', '==', '!=', '<=', '>=', '+=', '-=',
       '+', '-', '*', '/', '%', '<', '>', '=', '!', '?', ':', ',', '.', '(', ')', '[', ']', '{', '}', '|']
UNITS = {'ms': 'dur', 's': 'dur', 'm': 'dur', 'h': 'dur', 'd': 'dur',
         'KB': 'size', 'MB': 'size', 'GB': 'size', '%': 'pct'}
NAME_RE = re.compile(r'[A-Za-z_][A-Za-z0-9_]*')
NUM_RE = re.compile(r'\d+(?:\.\d+)?')
UNIT_RE = re.compile(r'(ms|KB|MB|GB|s|m|h|d|%)(?![A-Za-z0-9_])')
HEX_RE = re.compile(r'#[0-9A-Fa-f]{3,8}(?![A-Za-z0-9_])')

class LexError(Exception):
    def __init__(self, line, msg):
        self.line, self.msg = line, msg

def regex_ok(toks):
    if not toks:
        return True
    t = toks[-1]
    if t.k == 'nl':
        return True
    if t.k == 'op':
        return t.v not in (')', ']', '}')
    return t.k == 'name' and t.v in ('return', 'and', 'or', 'not', 'in', 'if', 'else')

def lex_string(src, i, line):
    n = len(src)
    q = '"""' if src.startswith('"""', i) else '"'
    j, start = i + len(q), line
    parts, buf = [], []
    while True:
        if j >= n:
            raise LexError(start, 'unterminated string')
        ch = src[j]
        if src.startswith(q, j):
            j += len(q)
            break
        if ch == '\n':
            if q == '"':
                raise LexError(line, 'unterminated string')
            line += 1
            buf.append(ch)
            j += 1
            continue
        if ch == '\\' and j + 1 < n:
            buf.append(src[j + 1])
            j += 2
            continue
        if ch == '{':
            k, depth, eline = j + 1, 1, line
            while k < n and depth:
                c2 = src[k]
                if c2 == '"':
                    _, k, line = lex_string(src, k, line)
                    continue
                if c2 == '{':
                    depth += 1
                elif c2 == '}':
                    depth -= 1
                elif c2 == '\n':
                    line += 1
                k += 1
            if depth:
                raise LexError(eline, 'unclosed { in a string')
            if buf:
                parts.append(''.join(buf))
                buf = []
            parts.append(('e', src[j + 1:k - 1], eline))
            j = k
            continue
        buf.append(ch)
        j += 1
    if buf:
        parts.append(''.join(buf))
    return Tok('str', None, start, True, parts), j, line

def lex(src, line=1):
    toks, i, n = [], 0, len(src)
    at_start, sp = True, True
    while i < n:
        c = src[i]
        if at_start:
            j = i
            while j < n and src[j] == ' ':
                j += 1
            if j < n and src[j] == '\t':
                raise LexError(line, 'tab in indentation: indent with 2 spaces')
            if j >= n:
                break
            if src[j] in '\r\n':
                i = j + (2 if src.startswith('\r\n', j) else 1)
                line += 1
                continue
            if src[j] == '#' and (j + 1 >= n or src[j + 1] in ' \r\n'):
                while j < n and src[j] != '\n':
                    j += 1
                i = j
                continue
            toks.append(Tok('nl', j - i, line, True))
            i, at_start, sp = j, False, True
            continue
        if c == '\n':
            line += 1
            i += 1
            at_start = True
            continue
        if c in ' \r':
            i += 1
            sp = True
            continue
        if c == '#':
            m = HEX_RE.match(src, i)
            if m and not (i + 1 < n and src[i + 1] == ' '):
                toks.append(Tok('color', m.group(0), line, sp))
                i, sp = m.end(), False
                continue
            while i < n and src[i] != '\n':
                i += 1
            continue
        if c == '"':
            t, i, line2 = lex_string(src, i, line)
            t.sp = sp
            toks.append(t)
            line, sp = line2, False
            continue
        if c == '/' and regex_ok(toks):
            j, esc, cls = i + 1, False, False
            while j < n:
                ch = src[j]
                if ch == '\n':
                    raise LexError(line, 'unterminated regex')
                if esc:
                    esc = False
                elif ch == '\\':
                    esc = True
                elif ch == '[':
                    cls = True
                elif ch == ']':
                    cls = False
                elif ch == '/' and not cls:
                    break
                j += 1
            else:
                raise LexError(line, 'unterminated regex')
            j += 1
            while j < n and src[j].isalpha():
                j += 1
            toks.append(Tok('regex', src[i:j], line, sp))
            i, sp = j, False
            continue
        m = NAME_RE.match(src, i)
        if m:
            toks.append(Tok('name', m.group(0), line, sp))
            i, sp = m.end(), False
            continue
        m = NUM_RE.match(src, i)
        if m:
            j, kind, v = m.end(), 'num', m.group(0)
            u = UNIT_RE.match(src, j)
            if u:
                kind, v, j = UNITS[u.group(1)], v + u.group(1), u.end()
            toks.append(Tok(kind, v, line, sp))
            i, sp = j, False
            continue
        for op in OPS:
            if src.startswith(op, i):
                toks.append(Tok('op', op, line, sp))
                i += len(op)
                sp = False
                break
        else:
            raise LexError(line, f'unexpected character {c!r}')
    return toks

# ---------------------------------------------------------------- lines and blocks
OPEN, CLOSE = {'(': ')', '[': ']', '{': '}'}, {')', ']', '}'}
CONT_END_OPS = {'(', '[', '{', ',', '=>', ':', '?', '??', '+', '-', '*', '/', '%', '==', '!=', '<', '>',
                '<=', '>=', '=', '..', '+=', '-=', '->', '.', '?.', '|'}
CONT_END_NAMES = {'and', 'or', 'not', 'in', 'if', 'else'}
CONT_START_OPS = {')', ']', '}', ',', '.', '?.', '??', '+', '*', '/', '%', '==', '!=', '<', '>', '<=', '>=',
                  '?', ':', '..', '=>', '|'}
CONT_START_NAMES = {'and', 'or', 'in', 'if', 'else'}

def needs_comma(last, first):
    if last.k == 'op' and last.v in CONT_END_OPS:
        return False
    if last.k == 'name' and last.v in CONT_END_NAMES:
        return False
    if first.k == 'op' and first.v in CONT_START_OPS:
        return False
    if first.k == 'name' and first.v in CONT_START_NAMES:
        return False
    return True

class Node:
    __slots__ = ('indent', 'toks', 'line', 'file', 'kids')

    def __init__(self, indent, toks, line, file):
        self.indent, self.toks, self.line, self.file, self.kids = indent, toks, line, file, []

def read_file(path, rel):
    try:
        src = open(path, encoding='utf-8').read()
    except UnicodeDecodeError:
        REP.add(rel, 1, 'E100', 'the file is not UTF-8')
        return []
    try:
        toks = lex(src)
    except LexError as e:
        REP.add(rel, e.line, 'E100', e.msg)
        return []
    raw, cur = [], None
    for t in toks:
        if t.k == 'nl':
            cur = [t.v, [], t.line]
            raw.append(cur)
        else:
            cur[1].append(t)
    lines, depth = [], 0
    for indent, ts, ln in raw:
        if not ts:
            continue
        cont_dot = ts[0].k == 'op' and ts[0].v == '.' and len(ts) > 1 and ts[1].k == 'name'
        if lines and (depth > 0 or cont_dot):
            prev = lines[-1][1]
            if depth > 0 and needs_comma(prev[-1], ts[0]):
                prev.append(Tok('op', ',', ts[0].line, False))
            prev.extend(ts)
        else:
            lines.append([indent, list(ts), ln])
        for t in ts:
            if t.k == 'op' and t.v in OPEN:
                depth += 1
            elif t.k == 'op' and t.v in CLOSE:
                depth = max(0, depth - 1)
    if depth:
        REP.add(rel, lines[-1][2] if lines else 1, 'E104', 'a bracket is not closed')
    root = Node(-2, [], 0, rel)
    stack = [root]
    for indent, ts, ln in lines:
        if indent % 2:
            REP.add(rel, ln, 'E101', 'indent with 2 spaces per level')
        while stack[-1].indent >= indent:
            stack.pop()
        parent = stack[-1]
        if indent > parent.indent + 2:
            REP.add(rel, ln, 'E101', 'indented more than one level (2 spaces) deeper than the line above')
        node = Node(indent, ts, ln, rel)
        parent.kids.append(node)
        stack.append(node)
    return root.kids

# ---------------------------------------------------------------- expression parser
class PErr(Exception):
    def __init__(self, tok, msg, line=None):
        self.tok, self.msg = tok, msg
        self.line = tok.line if tok is not None else line

API_METHODS = ('get', 'post', 'put', 'delete')
BIN = {'??': 3, 'or': 4, 'and': 5, '==': 7, '!=': 7, '<': 7, '<=': 7, '>': 7, '>=': 7,
       'in': 7, 'not in': 7, '..': 8, '+': 9, '-': 9, '*': 10, '/': 10, '%': 10}
VALUE_KINDS = ('name', 'num', 'dur', 'size', 'pct', 'str', 'regex', 'color')

class P:
    def __init__(self, toks, line):
        self.t, self.i, self.line = toks, 0, line

    def peek(self, k=0):
        j = self.i + k
        return self.t[j] if j < len(self.t) else None

    def eof(self):
        return self.i >= len(self.t)

    def next(self):
        t = self.peek()
        if t is None:
            raise PErr(None, 'the line ends too early', self.line)
        self.i += 1
        return t

    def is_op(self, v, k=0):
        t = self.peek(k)
        return t is not None and t.k == 'op' and t.v == v

    def is_name(self, v=None, k=0):
        t = self.peek(k)
        return t is not None and t.k == 'name' and (v is None or t.v == v)

    def expect_op(self, v):
        if not self.is_op(v):
            self.err(f"expected '{v}'")
        return self.next()

    def expect_name(self):
        if not self.is_name():
            self.err('expected a name')
        return self.next()

    def err(self, msg):
        raise PErr(self.peek(), msg, self.line)

    def rest(self):
        r = self.t[self.i:]
        self.i = len(self.t)
        return r

def can_start(t):
    if t is None:
        return False
    if t.k in VALUE_KINDS:
        return not (t.k == 'name' and t.v in ('if', 'else', 'and', 'or', 'desc', 'asc'))
    return t.k == 'op' and t.v in ('(', '[', '{', '-', '..', '...')

def parse_expr(p, bp=0):
    left = parse_unary(p)
    while True:
        t = p.peek()
        if t is None:
            break
        if t.k == 'op' and t.v == '?' and bp <= 2:
            p.next()
            a = parse_expr(p, 0)
            p.expect_op(':')
            b = parse_expr(p, 2)
            left = ('tern', t.line, left, a, b)
            continue
        if t.k == 'name' and t.v == 'if' and bp <= 1:
            p.next()
            left = ('iff', t.line, left, parse_expr(p, 2))
            continue
        op = None
        if t.k == 'op' and t.v in BIN:
            op = t.v
        elif t.k == 'name' and t.v in ('and', 'or', 'in'):
            op = t.v
        elif t.k == 'name' and t.v == 'not' and p.is_name('in', 1):
            op = 'not in'
        if op is None or BIN[op] < bp:
            break
        p.next()
        if op == 'not in':
            p.next()
        if op == '..' and not can_start(p.peek()):
            left = ('range', t.line, left, None)
            continue
        right = parse_expr(p, BIN[op] + 1)
        left = ('range', t.line, left, right) if op == '..' else ('bin', t.line, op, left, right)
    return left

def parse_unary(p):
    t = p.peek()
    if t is None:
        p.err('expected a value')
    if t.k == 'op' and t.v == '-':
        p.next()
        return ('neg', t.line, parse_expr(p, 11))
    if t.k == 'name' and t.v == 'not':
        p.next()
        return ('not', t.line, parse_expr(p, 6))
    if t.k == 'op' and t.v == '...':
        p.next()
        return ('spread', t.line, parse_expr(p, 9))
    if t.k == 'op' and t.v == '..':
        p.next()
        return ('range', t.line, None, parse_expr(p, 9))
    return parse_postfix(p, parse_primary(p))

def find_close(toks, i):
    depth = 0
    for j in range(i, len(toks)):
        t = toks[j]
        if t.k == 'op' and t.v in OPEN:
            depth += 1
        elif t.k == 'op' and t.v in CLOSE:
            depth -= 1
            if depth == 0:
                return j
    return None

def parse_str(t):
    out = []
    for part in t.parts:
        if isinstance(part, str):
            out.append(part)
            continue
        _, text, ln = part
        try:
            toks = lex(text, ln)
        except LexError as e:
            raise PErr(None, e.msg, ln)
        toks = [x for x in toks if x.k != 'nl']
        if not toks:
            raise PErr(None, 'empty {} in a string', ln)
        p = P(toks, ln)
        e = parse_expr(p, 0)
        if not p.eof():
            p.err('unexpected text in {}')
        out.append(e)
    return out

def parse_primary(p):
    t = p.next()
    ln = t.line
    if t.k == 'name':
        v = t.v
        if p.is_op('=>'):
            p.next()
            return ('lambda', ln, [v], parse_lambda_body(p))
        nxt = p.peek()
        if v in API_METHODS and nxt is not None and nxt.k == 'name' and nxt.sp:
            return parse_api(p, v, ln, False)
        if v == 'paged' and p.is_name() and p.peek().v in API_METHODS:
            return parse_api(p, p.next().v, ln, True)
        if v == 'match':
            subj = parse_expr(p, 0) if can_start(p.peek()) else None
            return ('match', ln, subj)
        if v in ('true', 'false'):
            return ('lit', ln, 'bool', v)
        if v == 'null':
            return ('lit', ln, 'null', v)
        return ('name', ln, v)
    if t.k in ('num', 'dur', 'size', 'pct', 'regex', 'color'):
        return ('lit', ln, t.k, t.v)
    if t.k == 'str':
        return ('str', ln, parse_str(t))
    if t.k == 'op':
        if t.v == '(':
            j = find_close(p.t, p.i - 1)
            if j is not None and j + 1 < len(p.t) and p.t[j + 1].k == 'op' and p.t[j + 1].v == '=>':
                params = [x.v for x in p.t[p.i:j] if x.k == 'name']
                p.i = j + 2
                return ('lambda', ln, params, parse_lambda_body(p))
            if p.is_op(')'):
                p.next()
                return ('tuple', ln, [])
            items = [parse_expr(p, 0)]
            while p.is_op(','):
                p.next()
                items.append(parse_expr(p, 0))
            p.expect_op(')')
            return items[0] if len(items) == 1 else ('tuple', ln, items)
        if t.v == '[':
            items = []
            while not p.is_op(']'):
                items.append(parse_expr(p, 0))
                if p.is_op(','):
                    p.next()
                elif not p.is_op(']'):
                    p.err("expected ',' or ']'")
            p.next()
            return ('list', ln, items)
        if t.v == '{':
            entries = []
            while not p.is_op('}'):
                if p.is_op('...'):
                    p.next()
                    entries.append((None, parse_expr(p, 0)))
                elif p.peek() is not None and p.peek().k in ('name', 'str') and p.is_op(':', 1):
                    k = p.next()
                    p.next()
                    entries.append((k.v or 'text', parse_expr(p, 0)))
                elif p.is_name():
                    k = p.next()
                    entries.append((k.v, ('name', k.line, k.v)))
                else:
                    p.err('expected a key')
                if p.is_op(','):
                    p.next()
                elif not p.is_op('}'):
                    p.err("expected ',' or '}'")
            p.next()
            return ('map', ln, entries)
    raise PErr(t, f"unexpected '{t.v if t.v is not None else 'text'}'")

def parse_lambda_body(p):
    e = parse_expr(p, 0)
    if p.is_op('='):
        p.next()
        return ('assign', e[1], [e], '=', parse_expr(p, 0))
    return e

def parse_postfix(p, e):
    while True:
        t = p.peek()
        if t is None or t.k != 'op':
            break
        if t.v in ('.', '?.') and p.is_name(None, 1):
            p.next()
            name = p.next()
            e = ('member', name.line, e, name.v, t.v == '?.')
            continue
        if t.v == '(' and not t.sp:
            p.next()
            args, kwargs = parse_args(p, ')')
            e = ('call', t.line, e, args, kwargs)
            continue
        if t.v == '[' and not t.sp:
            p.next()
            idx = parse_expr(p, 0)
            p.expect_op(']')
            e = ('index', t.line, e, idx)
            continue
        if t.v == '{' and not t.sp:
            p.next()
            items = parse_out_items(p, '}')
            p.expect_op('}')
            e = ('pick', t.line, e, items)
            continue
        break
    return e

ORDER_WORDS = ('desc', 'asc', 'nulls', 'first', 'last')

def parse_args(p, close):
    args, kwargs = [], []
    while not p.is_op(close):
        if p.is_name() and p.is_op(':', 1):
            k = p.next()
            p.next()
            kwargs.append((k.v, parse_expr(p, 0), k.line))
        else:
            args.append(parse_expr(p, 0))
            while p.is_name() and p.peek().v in ORDER_WORDS:
                p.next()
        if p.is_op(','):
            p.next()
        elif not p.is_op(close):
            p.err(f"expected ',' or '{close}'")
    p.next()
    return args, kwargs

def parse_api(p, method, ln, paged):
    segs, buf, first = [], '', True
    while True:
        t = p.peek()
        if t is None or (not first and t.sp) or (t.k == 'op' and t.v == '('):
            break
        first = False
        if t.k == 'op' and t.v == '/':
            segs.append(buf)
            buf = ''
            p.next()
            continue
        if t.k == 'op' and t.v == '{':
            p.next()
            buf = ('param', parse_expr(p, 0))
            p.expect_op('}')
            continue
        if t.k in ('name', 'num') or (t.k == 'op' and t.v in ('-', ':')):
            if isinstance(buf, str):
                buf += t.v
            p.next()
            continue
        break
    segs.append(buf)
    args, kwargs = [], []
    if p.is_op('(') and not p.peek().sp:
        p.next()
        args, kwargs = parse_args(p, ')')
    opts = []
    if paged and p.is_name('on_first') and p.is_op('(', 1):
        p.next()
        p.next()
        opts, _ = parse_args(p, ')')
    return ('api', ln, method, segs, args, kwargs, paged, opts)

def parse_out_items(p, close=None):
    items = []
    while not p.eof() and not (close and p.is_op(close)):
        t = p.peek()
        if t.k == 'op' and t.v == ',':
            p.next()
            continue
        if t.k == 'op' and t.v == '...':
            p.next()
            items.append(('oi_default', t.line))
            continue
        if t.k == 'name' and p.is_op(':', 1):
            p.next()
            p.next()
            items.append(('oi_key', t.line, t.v, parse_expr(p, 0), False))
            continue
        if t.k == 'name' and p.is_op('?', 1) and p.is_op(':', 2):
            p.next()
            p.next()
            p.next()
            items.append(('oi_key', t.line, t.v, parse_expr(p, 0), True))
            continue
        items.append(('oi_expr', t.line, parse_unary(p)))
    return items

def out_key(e):
    """The JSON key an `out` path item gets."""
    if e[0] == 'name':
        return e[2]
    if e[0] == 'member':
        base = out_key(e[2])
        return f'{base}_{e[3]}' if base else e[3]
    if e[0] == 'pick':
        return out_key(e[2])
    if e[0] == 'call' and e[2][0] == 'member':
        return out_key(e[2][2])
    return None

# ---------------------------------------------------------------- types
UNK = ('?',)
T_TEXT, T_INT, T_NUM, T_BOOL = ('s', 'text'), ('s', 'int'), ('s', 'num'), ('s', 'bool')
T_TIME, T_DATE, T_DUR, T_MAP, T_ERR = ('s', 'time'), ('s', 'date'), ('s', 'dur'), ('map',), ('error',)
SCALARS = {'int', 'num', 'bool', 'text', 'date', 'time', 'json', 'email', 'phone', 'url', 'color',
           'password', 'image', 'file'}
FILE_EXTS = {'jpg', 'jpeg', 'png', 'webp', 'gif', 'heic', 'svg', 'pdf', 'mp4', 'mov', 'webm', 'mp3', 'wav',
             'm4a', 'txt', 'csv', 'json', 'doc', 'docx', 'xls', 'xlsx', 'zip'}
LIT_T = {'num': T_NUM, 'dur': T_DUR, 'size': T_INT, 'pct': T_NUM, 'regex': ('s', 'regex'),
         'color': ('s', 'color'), 'bool': T_BOOL, 'null': UNK}
COLOR_WORDS = {'gray', 'grey', 'primary', 'success', 'warning', 'danger', 'info', 'indigo', 'blue', 'green',
               'red', 'amber', 'orange', 'purple', 'pink', 'teal', 'cyan', 'black', 'white'}
UI_COLORS = {'muted', 'brand', 'error', 'surface', 'surface_high'}

def parse_type(p):
    t = p.peek()
    if t is None:
        p.err('expected a type')
    if t.k == 'op' and t.v == '[':
        p.next()
        inner = parse_type(p)
        while not p.is_op(']'):
            if p.eof():
                p.err("expected ']'")
            p.next()
        p.next()
        return ('list', inner)
    if t.k == 'op' and t.v == '{':
        j = find_close(p.t, p.i)
        if j is None:
            p.err("expected '}'")
        p.i = j + 1
        return T_MAP
    if t.k == 'name' and t.v == 'fn' and p.is_op('(', 1):
        p.next()
        j = find_close(p.t, p.i)
        if j is None:
            p.err("expected ')'")
        p.i = j + 1
        return ('fnt',)
    if t.k == 'name' and p.is_op('|', 1):
        vals = [p.next().v]
        while p.is_op('|'):
            p.next()
            vals.append(p.expect_name().v)
        return ('inline', tuple(vals))
    if t.k == 'name':
        p.next()
        return ('ref', t.v, t.line)
    p.err('expected a type')

def parse_atom(p):
    t = p.peek()
    if t is None:
        return None
    if t.k == 'num':
        p.next()
        return ('lit', t.line, 'num', t.v)
    if t.k == 'op' and t.v == '-' and p.peek(1) is not None and p.peek(1).k == 'num':
        p.next()
        p.next()
        return ('lit', t.line, 'num', '-')
    if t.k == 'name' and t.v not in ('unique', 'index', 'hidden', 'link', 'on', 'order', 'where', 'confirmed',
                                     'current', 'distinct', 'different', 'mobile'):
        e = ('name', t.line, t.v)
        j = p.i + 1
        while j + 1 < len(p.t) and p.t[j].k == 'op' and p.t[j].v == '.' and p.t[j + 1].k == 'name':
            e = ('member', p.t[j + 1].line, e, p.t[j + 1].v, False)
            j += 2
        p.i = j
        return e
    return None

def parse_limits(p, base):
    """Type modifiers, range limits and `?` after a type."""
    while True:
        t = p.peek()
        if t is None:
            break
        if t.k == 'name' and t.v == 'mobile':
            p.next()
            continue
        if base[0] == 'ref' and base[1] in ('file', 'image'):
            if t.k == 'size' or (t.k == 'name' and t.v in FILE_EXTS):
                p.next()
                continue
            if t.k == 'name' and t.v == 'config' and p.is_op('.', 1):
                p.next()
                p.next()
                p.expect_name()
                continue
        break
    rng, save = None, p.i
    lo = parse_atom(p)
    if p.is_op('..'):
        p.next()
        hi = parse_atom(p)
        rng = (lo, hi)
    else:
        p.i = save
    nullable = False
    if p.is_op('?'):
        p.next()
        nullable = True
    return rng, nullable

class Field:
    def __init__(self, name, t, line, file):
        self.name, self.t, self.line, self.file = name, t, line, file
        self.nullable, self.rng, self.default, self.label = False, None, None, None
        self.mods, self.order, self.where, self.rules = set(), [], None, []

def parse_field(toks, line, file, param=False):
    """`name Type [limits][?] [= default] [mods] ["Label"]` (also params with rules)."""
    p = P(toks, line)
    name = p.expect_name()
    if p.is_op('=') and not param:
        p.next()
        f = Field(name.v, None, line, file)
        f.computed = parse_expr(p, 0)
        if not p.eof():
            p.err('unexpected text after the value')
        return f
    base = parse_type(p)
    f = Field(name.v, base, line, file)
    f.computed = None
    f.rng, f.nullable = parse_limits(p, base)
    if p.is_op('='):
        p.next()
        f.default = parse_expr(p, 2)
    while not p.eof():
        t = p.peek()
        if t.k == 'str':
            f.label = t
            p.next()
            continue
        if t.k == 'op' and t.v == '?':
            p.next()
            f.nullable = True
            continue
        if t.k == 'op' and t.v == '=' and f.default is None:
            p.next()
            f.default = parse_expr(p, 2)
            continue
        if t.k != 'name':
            p.err(f"unexpected '{t.v}'")
        v = t.v
        p.next()
        if v in ('unique', 'distinct', 'different') and p.is_op('(') and not p.peek().sp:
            p.next()
            arg = p.expect_name()
            p.expect_op(')')
            f.rules.append((v, arg.v, arg.line))
        elif v in ('unique', 'index', 'hidden', 'link', 'confirmed', 'current', 'distinct'):
            f.mods.add(v)
        elif v == 'on' and p.is_name('delete'):
            p.next()
            act = p.expect_name()
            if act.v not in ('cascade', 'null', 'restrict'):
                raise PErr(act, "on delete takes cascade, null or restrict")
            f.mods.add('on_delete')
        elif v == 'order':
            while True:
                n = p.expect_name()
                f.order.append((n.v, n.line))
                while p.is_name() and p.peek().v in ORDER_WORDS:
                    p.next()
                if p.is_op(','):
                    p.next()
                    continue
                break
        elif v == 'where' and param:
            f.where = parse_expr(p, 0)
        else:
            raise PErr(t, f"unknown field option '{v}'")
    return f

def split_top(toks, sep=','):
    parts, cur, depth = [], [], 0
    for t in toks:
        if t.k == 'op' and t.v in OPEN:
            depth += 1
        elif t.k == 'op' and t.v in CLOSE:
            depth -= 1
        if depth == 0 and t.k == 'op' and t.v == sep:
            parts.append(cur)
            cur = []
        else:
            cur.append(t)
    if cur:
        parts.append(cur)
    return parts

def parse_params(p, file):
    """`(a Type, b = default, ...)` at p (on the '('). Returns a list of Field."""
    if not p.is_op('('):
        return []
    j = find_close(p.t, p.i)
    if j is None:
        p.err("expected ')'")
    inner = p.t[p.i + 1:j]
    p.i = j + 1
    out = []
    for part in split_top(inner):
        if not part:
            continue
        if len(part) >= 2 and part[0].k == 'name' and part[1].k == 'op' and part[1].v == '=':
            f = Field(part[0].v, None, part[0].line, file)
            pp = P(part[2:], part[0].line)
            f.default = parse_expr(pp, 0)
            f.computed = None
            out.append(f)
            continue
        if len(part) == 1 and part[0].k == 'name':
            f = Field(part[0].v, None, part[0].line, file)
            f.computed = None
            out.append(f)
            continue
        out.append(parse_field(part, part[0].line, file, param=True))
    return out

# ---------------------------------------------------------------- statements
STMT_WORDS = {'if', 'else', 'for', 'match', 'return', 'check', 'fail', 'invalid', 'try', 'catch', 'transaction',
              'lock', 'queue', 'report', 'continue', 'break', 'debounce', 'toast', 'go', 'back', 'open', 'menu',
              'item', 'copy', 'haptic', 'error', 'expect', 'on'}

def top_assign(toks):
    depth = 0
    for i, t in enumerate(toks):
        if t.k == 'op' and t.v in OPEN:
            depth += 1
        elif t.k == 'op' and t.v in CLOSE:
            depth -= 1
        elif depth == 0 and t.k == 'op' and t.v in ('=', '+=', '-='):
            return i
    return None

def parse_stmt(toks, line, locals_=()):
    p = P(toks, line)
    t = p.peek()
    if t is None:
        p.err('empty statement')
    v = t.v if t.k == 'name' else None
    if v == 'if':
        p.next()
        c = parse_expr(p, 0)
        return ('if', line, c, inline_rest(p, locals_))
    if v == 'else':
        p.next()
        if p.is_name('if'):
            p.next()
            c = parse_expr(p, 0)
            return ('if', line, c, inline_rest(p, locals_))
        return ('else', line, inline_rest(p, locals_))
    if v == 'for':
        p.next()
        names = [p.expect_name().v]
        if p.is_op(','):
            p.next()
            names.append(p.expect_name().v)
        if not p.is_name('in'):
            p.err("expected 'in'")
        p.next()
        it = parse_expr(p, 0)
        return ('for', line, names, it, inline_rest(p, locals_))
    if v == 'return':
        p.next()
        exprs = []
        if not p.eof() and not (p.is_name('status') or p.is_name('msg') or p.is_name('meta')):
            exprs.append(parse_expr(p, 0))
            while p.is_op(','):
                p.next()
                exprs.append(parse_expr(p, 0))
        return ('return', line, exprs, parse_clauses(p))
    if v == 'check':
        p.next()
        c = parse_expr(p, 0)
        if not p.is_name('else'):
            p.err("expected 'else fail ...' or 'else invalid ...'")
        p.next()
        return ('check', line, c, parse_stmt(p.rest(), line, locals_))
    if v == 'fail':
        p.next()
        return parse_fail(p, line, locals_)
    if v == 'invalid':
        p.next()
        f = p.expect_name()
        p.expect_op(':')
        c = p.expect_name()
        if not p.eof():
            p.err('unexpected text after the code')
        return ('invalid', line, f.v, c.v)
    if v in ('try', 'back', 'continue', 'break', 'transaction', 'menu') and len(toks) == 1:
        return (v, line)
    if v == 'catch':
        p.next()
        typ = var = None
        if p.is_name() and p.peek().v[0].isupper():
            typ = p.next().v
        if p.is_name():
            var = p.next().v
        if not p.eof():
            p.err('unexpected text after catch')
        return ('catch', line, typ, var)
    if v == 'lock':
        p.next()
        key = parse_expr(p, 0)
        while not p.eof():
            p.next()
        return ('lock', line, key)
    if v == 'queue':
        p.next()
        e = parse_expr(p, 0)
        return ('queue', line, e)
    if v in ('report', 'toast', 'error', 'copy', 'open', 'expect') and len(toks) > 1:
        p.next()
        e = parse_expr(p, 0)
        if not p.eof():
            p.err('unexpected text after the value')
        return (v, line, e)
    if v == 'go' and len(toks) > 1:
        p.next()
        e = parse_expr(p, 0)
        w = None
        if p.is_name('with'):
            p.next()
            w = parse_expr(p, 0)
        return ('go', line, e, w)
    if v == 'haptic':
        p.next()
        p.expect_name()
        return ('haptic', line)
    if v == 'debounce':
        p.next()
        if p.peek() is None or p.peek().k != 'dur':
            p.err('debounce takes a duration such as 250ms')
        return ('debounce', line)
    if v == 'item':
        return parse_item(p, line, locals_)
    if v == 'on' and p.is_name(None, 1):
        p.next()
        ev = p.next().v
        act = None
        if p.is_op('->'):
            p.next()
            act = parse_stmt(p.rest(), line, locals_)
        elif not p.eof():
            p.err("expected '->'")
        return ('on', line, ev, act)
    k = top_assign(toks)
    if k is not None:
        targets = []
        for part in split_top(toks[:k]):
            tp = P(part, line)
            targets.append(parse_expr(tp, 0))
            if not tp.eof():
                tp.err('unexpected text before =')
        rp = P(toks[k + 1:], line)
        if rp.eof():
            rp.err('expected a value after =')
        val = parse_expr(rp, 0)
        if not rp.eof():
            rp.err('unexpected text after the value')
        return ('assign', line, targets, toks[k].v, val)
    e = parse_expr(p, 0)
    if not p.eof():
        p.err(f"unexpected '{p.peek().v if p.peek().v is not None else 'text'}'")
    return ('expr', line, e)

def inline_rest(p, locals_):
    if p.eof():
        return None
    if not p.is_op(':'):
        p.err("expected ':' or the end of the line")
    p.next()
    return parse_stmt(p.rest(), p.line, locals_)

def parse_clauses(p):
    cl = {}
    while not p.eof():
        w = p.expect_name()
        if w.v == 'status':
            n = p.next()
            if n.k != 'num':
                raise PErr(n, 'status takes a number')
            cl['status'] = int(n.v)
        elif w.v == 'msg':
            cl['msg'] = parse_msg(p)
        elif w.v == 'meta':
            cl['meta'] = parse_expr(p, 0)
        elif w.v == 'with':
            cl['with'] = parse_expr(p, 0)
        else:
            raise PErr(w, f"expected status, msg or meta, not '{w.v}'")
    return cl

def parse_msg(p):
    t = p.peek()
    if t is None:
        p.err('msg takes a key, "text" or (expr)')
    if t.k == 'name':
        p.next()
        return ('key', t.v)
    if t.k == 'str':
        return ('expr', parse_primary(p))
    if t.k == 'op' and t.v == '(':
        return ('expr', parse_primary(p))
    p.err('msg takes a key, "text" or (expr)')

def parse_fail(p, line, locals_):
    t = p.peek()
    if t is None:
        p.err('fail takes a code or an error value')
    nxt = p.peek(1)
    code_form = (t.k == 'name' and t.v not in locals_ and
                 (nxt is None or nxt.k == 'num' or (nxt.k == 'op' and nxt.v in ('{', '(') and nxt.sp)
                  or (nxt.k == 'name' and nxt.v in ('msg', 'with'))))
    if not code_form:
        e = parse_expr(p, 0)
        if not p.eof():
            p.err('unexpected text after the error value')
        return ('fail', line, None, e, {})
    p.next()
    cl = {}
    if p.peek() is not None and p.peek().k == 'num':
        cl['status'] = int(p.next().v)
    if p.is_op('{') or p.is_op('('):
        cl['data'] = parse_primary(p)
    cl.update(parse_clauses(p))
    return ('fail', line, t.v, None, cl)

def parse_item(p, line, locals_):
    p.next()
    icon = None
    if p.is_op('('):
        icon = parse_primary(p)
    else:
        parse_word(p)
    label = parse_primary(p) if (p.peek() is not None and (p.peek().k == 'str' or p.is_op('('))) else None
    if label is None:
        p.err('item takes an icon and a "Label"')
    cond = None
    while not p.eof() and not p.is_op('->'):
        if p.is_name('error'):
            p.next()
        elif p.is_name('if'):
            p.next()
            cond = parse_expr(p, 0)
        else:
            p.err(f"unexpected '{p.peek().v}' in a menu item")
    if not p.is_op('->'):
        p.err("a menu item needs '-> action'")
    p.next()
    act = parse_stmt(p.rest(), line, locals_)
    return ('item', line, icon, label, cond, act)

def parse_word(p):
    """A bare word such as an icon name; joins dashed words (book-open)."""
    w = p.expect_name().v
    while p.is_op('-') and not p.peek().sp and p.is_name(None, 1) and not p.peek(1).sp:
        p.next()
        w += '-' + p.next().v
    return w

# ---------------------------------------------------------------- program model
class Model:
    def __init__(self, name, file, line, extern=False):
        self.name, self.file, self.line, self.extern = name, file, line, extern
        self.flags, self.fields, self.computed, self.fns = set(), {}, {}, {}
        self.outs, self.client, self.indexes, self.hooks, self.prunes = {}, {}, [], [], []
        self.out_params = {}

class Enum:
    def __init__(self, name, file, line):
        self.name, self.file, self.line = name, file, line
        self.cols, self.values, self.fns = [], {}, {}

class Fn:
    def __init__(self, name, params, ret, body_expr, kids, file, line, owner=None):
        self.name, self.params, self.ret, self.body_expr, self.kids = name, params, ret, body_expr, kids
        self.file, self.line, self.owner = file, line, owner
        self.inferring = False
        self.inferred = None

class Endpoint:
    def __init__(self, method, base, segs, params, flags, node, plain, extern=False):
        self.method, self.base, self.segs, self.params, self.flags = method, base, segs, params, flags
        self.node, self.plain, self.extern = node, plain, extern
        self.result, self.implicit = UNK, set()

class UI:
    def __init__(self, kind, name, params, node, parent=None):
        self.kind, self.name, self.params, self.node, self.parent = kind, name, params, node, parent
        self.states, self.derived, self.fns, self.comps, self.views = {}, {}, {}, {}, []

class Prog:
    def __init__(self):
        self.models, self.enums, self.types, self.fns, self.consts = {}, {}, {}, {}, {}
        self.jobs, self.config, self.endpoints, self.xfns, self.xcomps = {}, {}, [], {}, {}
        self.xtypes, self.uis, self.messages = set(), {}, set()
        self.app, self.auth, self.admins = None, None, []
        self.rates, self.colors, self.tests, self.everys = set(), set(), [], []
        self.enum_values = set()

PROG = Prog()
TOP = ['app', 'auth', 'config', 'const', 'enum', 'type', 'model', 'extern', 'fn', 'api', 'job', 'every',
       'admin', 'screen', 'sheet', 'component', 'messages', 'test', 'native']

def err_at(node, code, msg, hint=None, line=None):
    REP.add(node.file, line or node.line, code, msg, hint)

def perr(node, e):
    msg = e.msg
    if e.tok is not None and e.tok.k == 'name' and 'unexpected' not in msg:
        msg += f" (at '{e.tok.v}')"
    REP.add(node.file, e.line or node.line, 'E104', msg)

def declare(kind, name, node, table):
    if name in table:
        err_at(node, 'E202', f"{kind} '{name}' is declared twice")
        return False
    return True

def collect(nodes):
    for n in nodes:
        try:
            collect_top(n)
        except PErr as e:
            perr(n, e)

def collect_top(n):
    t0 = n.toks[0]
    if t0.k != 'name' or t0.v not in TOP:
        err_at(n, 'E102', f"'{t0.v}' does not start a block", near(str(t0.v), TOP) or
               'top-level blocks: ' + ' '.join(TOP))
        return
    p = P(n.toks, n.line)
    kw = p.next().v
    if kw == 'app':
        PROG.app = n
        for k in n.kids:
            w = k.toks[0].v
            if w == 'rate' and len(k.toks) > 1:
                PROG.rates.add(k.toks[1].v)
            if w == 'colors':
                for i, t in enumerate(k.toks[1:]):
                    if t.k == 'name':
                        PROG.colors.add(t.v)
    elif kw == 'auth':
        PROG.auth = n
    elif kw == 'config':
        for k in n.kids:
            if k.toks[0].k == 'name':
                PROG.config[k.toks[0].v] = k
    elif kw == 'const':
        name = p.expect_name()
        PROG.consts[name.v] = n
    elif kw == 'enum':
        collect_enum(n, p)
    elif kw == 'type':
        name = p.expect_name().v
        if declare('type', name, n, PROG.types):
            m = Model(name, n.file, n.line)
            m.is_type = True
            PROG.types[name] = m
            for k in n.kids:
                try:
                    f = parse_field(k.toks, k.line, k.file)
                    m.fields[f.name] = f
                except PErr as e:
                    perr(k, e)
    elif kw == 'model':
        collect_model(n, p)
    elif kw == 'extern':
        collect_extern(n, p)
    elif kw == 'fn':
        f = parse_fn_head(n, p, None)
        if declare('fn', f.name, n, PROG.fns):
            PROG.fns[f.name] = f
    elif kw == 'api':
        collect_api(n, p, False)
    elif kw == 'job':
        name = p.expect_name().v
        params = parse_params(p, n.file)
        if declare('job', name, n, PROG.jobs):
            PROG.jobs[name] = Fn(name, params, None, None, n.kids, n.file, n.line)
    elif kw == 'every':
        PROG.everys.append(n)
    elif kw == 'admin':
        PROG.admins.append(n)
    elif kw in ('screen', 'sheet', 'component'):
        ui = collect_ui(n, p, kw, None)
        if ui and declare(kw, ui.name, n, PROG.uis):
            PROG.uis[ui.name] = ui
    elif kw == 'messages':
        for k in n.kids:
            if k.toks[0].k == 'name':
                PROG.messages.add(k.toks[0].v)
    elif kw == 'test':
        PROG.tests.append(n)
    elif kw == 'native':
        p.expect_name()
        if p.is_name('fn'):
            p.next()
            f = parse_fn_head(n, p, None, native=True)
            PROG.xfns[f.name] = f

def collect_enum(n, p):
    name = p.expect_name().v
    e = Enum(name, n.file, n.line)
    if p.is_op('('):
        j = find_close(p.t, p.i)
        for part in split_top(p.t[p.i + 1:j]):
            if part and part[0].k == 'name':
                e.cols.append((part[0].v, part[1].v if len(part) > 1 and part[1].k == 'name' else 'text'))
        p.i = j + 1
    if not declare('enum', name, n, PROG.enums):
        return
    PROG.enums[name] = e
    for k in n.kids:
        t = k.toks
        if t[0].k == 'name' and t[0].v == 'fn':
            try:
                kp = P(t, k.line)
                kp.next()
                f = parse_fn_head(k, kp, ('enum', name))
                e.fns[f.name] = f
            except PErr as ex:
                perr(k, ex)
            continue
        if t[0].k != 'name':
            err_at(k, 'E104', 'an enum line starts with a value name')
            continue
        vals = t[1:]
        if vals and vals[0].k == 'str':
            vals = vals[1:]
        if len(vals) != len(e.cols):
            err_at(k, 'E209', f"'{t[0].v}' has {len(vals)} column values; {name} has {len(e.cols)} columns",
                   ('columns: ' + ', '.join(c for c, _ in e.cols)) if e.cols else 'remove the extra words')
        if t[0].v in e.values:
            err_at(k, 'E202', f"value '{t[0].v}' appears twice in {name}")
        e.values[t[0].v] = k
        PROG.enum_values.add(t[0].v)

MODEL_FLAGS = {'ulid', 'soft', 'owner'}

def collect_model(n, p, extern=False):
    name = p.expect_name().v
    m = Model(name, n.file, n.line, extern)
    while not p.eof():
        w = p.expect_name().v
        if w == 'owner':
            m.owner = p.expect_name().v
            m.flags.add('owner')
        elif w in MODEL_FLAGS:
            m.flags.add(w)
        else:
            err_at(n, 'E105', f"unknown model flag '{w}'", near(w, MODEL_FLAGS) or 'flags: ulid soft owner <field>')
    if not declare('model', name, n, PROG.models) or name in PROG.types:
        return
    PROG.models[name] = m
    for k in n.kids:
        try:
            collect_member(m, k)
        except PErr as e:
            perr(k, e)

def collect_member(m, k):
    t0 = k.toks[0]
    w = t0.v if t0.k == 'name' else None
    if w == 'fn':
        kp = P(k.toks, k.line)
        kp.next()
        f = parse_fn_head(k, kp, ('model', m.name))
        if f.name in m.fns or f.name in m.fields:
            err_at(k, 'E202', f"'{f.name}' is declared twice in {m.name}")
        m.fns[f.name] = f
        return
    if w in ('index', 'unique') and len(k.toks) > 1 and k.toks[1].k == 'op' and k.toks[1].v == '(':
        m.indexes.append(k)
        return
    if w == 'out':
        m.outs_nodes = getattr(m, 'outs_nodes', [])
        m.outs_nodes.append(k)
        kp = P(k.toks, k.line)
        kp.next()
        shape, params = '', []
        if kp.is_op('(') and not kp.peek().sp:
            params = parse_params(kp, k.file)
        elif kp.is_name() and not (kp.is_op(':', 1) or (kp.is_op('?', 1) and kp.is_op(':', 2))) \
                and kp.is_op('...', 1):
            shape = kp.next().v
            if kp.is_op('(') and not kp.peek().sp:
                params = parse_params(kp, k.file)
        elif kp.is_name() and kp.is_op('(', 1) and not kp.peek(1).sp and False:
            pass
        if shape in m.outs:
            err_at(k, 'E202', f"out shape '{shape or 'default'}' is declared twice")
        m.outs[shape] = (k, kp.i, params)
        return
    if w == 'prune':
        m.prunes.append(k)
        return
    if w == 'on' and len(k.toks) == 2:
        if k.toks[1].v not in ('create', 'update', 'save', 'delete'):
            err_at(k, 'E105', f"unknown hook 'on {k.toks[1].v}'", 'hooks: on create | update | save | delete')
        m.hooks.append(k)
        return
    if w == 'client':
        f = parse_field(k.toks[1:], k.line, k.file)
        m.client[f.name] = f
        return
    f = parse_field(k.toks, k.line, k.file)
    if f.name in m.fields or f.name in m.computed:
        err_at(k, 'E202', f"'{f.name}' is declared twice in {m.name}")
    if f.computed is not None:
        m.computed[f.name] = f
    else:
        m.fields[f.name] = f

def parse_fn_head(n, p, owner, native=False):
    name = p.expect_name().v
    params = parse_params(p, n.file) if p.is_op('(') and not p.peek().sp else []
    ret = None
    if not p.eof() and not p.is_op('='):
        ret = parse_type(p)
        rng, nullable = parse_limits(p, ret)
    body = None
    if p.is_op('='):
        p.next()
        body = parse_expr(p, 0)
        if not p.eof():
            p.err('unexpected text after the value')
    elif not p.eof():
        p.err("expected '=' or the end of the line")
    f = Fn(name, params, ret, body, n.kids, n.file, n.line, owner)
    if body is None and not n.kids and not native and owner != 'extern':
        err_at(n, 'E104', f"fn '{name}' has no body", "add '= expr' or an indented block")
    return f

def collect_extern(n, p):
    kind = p.expect_name().v
    if kind == 'model':
        collect_model(n, p, extern=True)
    elif kind == 'type':
        PROG.xtypes.add(p.expect_name().v)
    elif kind == 'fn':
        f = parse_fn_head(n, p, 'extern')
        PROG.xfns[f.name] = f
    elif kind == 'component':
        name = p.expect_name().v
        PROG.xcomps[name] = parse_params(p, n.file)
    elif kind == 'api':
        collect_api(n, p, True)
    else:
        err_at(n, 'E105', f"extern takes model, type, fn, component or api, not '{kind}'")

def collect_api(n, p, extern):
    base = ''
    while not p.eof() and not p.is_name('plain'):
        base += p.next().v
    plain = p.is_name('plain')
    for k in n.kids:
        try:
            ep = parse_endpoint(k, base, plain, extern)
            PROG.endpoints.append(ep)
        except PErr as e:
            perr(k, e)

def parse_endpoint(k, base, plain, extern):
    p = P(k.toks, k.line)
    m = p.expect_name()
    if m.v not in API_METHODS:
        raise PErr(m, f"an endpoint starts with get, post, put or delete, not '{m.v}'")
    segs, buf, first = [], '', True
    while not p.eof():
        t = p.peek()
        if (not first and t.sp) or (t.k == 'op' and t.v == '(' and not t.sp):
            break
        first = False
        if t.k == 'op' and t.v == '/':
            segs.append(buf)
            buf = ''
        elif t.k in ('name', 'num') or (t.k == 'op' and t.v in ('-', ':')):
            buf += t.v
        else:
            p.err(f"unexpected '{t.v}' in the path")
        p.next()
    segs.append(buf)
    params = []
    if p.is_op('(') and not p.peek().sp:
        params = parse_params(p, k.file)
    flags = {}
    while not p.eof():
        w = p.expect_name()
        if w.v in ('public', 'admin'):
            flags[w.v] = True
        elif w.v == 'rate':
            r = p.expect_name()
            flags['rate'] = (r.v, r.line)
        else:
            raise PErr(w, f"unknown endpoint flag '{w.v}'", None)
    return Endpoint(m.v, base, segs, params, flags, k, plain, extern)

def collect_ui(n, p, kind, parent):
    name = p.expect_name().v
    params = parse_params(p, n.file) if p.is_op('(') and not p.peek().sp else []
    while not p.eof():
        w = p.expect_name().v
        if w == 'route':
            if p.peek() is None or p.peek().k != 'str':
                p.err('route takes "/path"')
            p.next()
        elif w == 'height':
            if p.peek() is None or p.peek().k not in ('pct', 'num'):
                p.err('height takes a size such as 74%')
            p.next()
        else:
            raise PErr(None, f"unknown {kind} option '{w}'", n.line)
    ui = UI(kind, name, params, n, parent)
    for k in n.kids:
        t0 = k.toks[0]
        try:
            if t0.k == 'name' and t0.v == 'state':
                kp = P(k.toks, k.line)
                kp.next()
                sname = kp.expect_name()
                st = None
                if not kp.is_op('='):
                    st = parse_type(kp)
                    parse_limits(kp, st)
                kp.expect_op('=')
                init = parse_expr(kp, 0)
                if not kp.eof():
                    kp.err('unexpected text after the value')
                ui.states[sname.v] = (st, init, k)
            elif t0.k == 'name' and t0.v == 'fn':
                kp = P(k.toks, k.line)
                kp.next()
                f = parse_fn_head(k, kp, ('ui', name))
                ui.fns[f.name] = f
            elif t0.k == 'name' and t0.v == 'component':
                kp = P(k.toks, k.line)
                kp.next()
                c = collect_ui(k, kp, 'component', ui)
                if c:
                    ui.comps[c.name] = c
            elif t0.k == 'name' and len(k.toks) > 1 and k.toks[1].k == 'op' and k.toks[1].v == '=':
                kp = P(k.toks[2:], k.line)
                ui.derived[t0.v] = (parse_expr(kp, 0), k)
                if not kp.eof():
                    kp.err('unexpected text after the value')
            else:
                ui.views.append(k)
        except PErr as e:
            perr(k, e)
    return ui

# ---------------------------------------------------------------- type resolution
def rtype(t, node=None, line=None, ui=False):
    """Turn a declared type into a checker type; report unknown names."""
    if t is None:
        return UNK
    k = t[0]
    if k == 'list':
        return ('list', rtype(t[1], node, line, ui))
    if k == 'ref':
        n = t[1]
        if n in PROG.models:
            if PROG.models[n].extern:
                return ('xmodel', n)
            return ('client', n) if ui else ('model', n)
        if n in PROG.enums:
            return ('enum', n)
        if n in PROG.types:
            return ('type', n)
        if n in SCALARS:
            return ('s', n)
        if n in PROG.xtypes:
            return UNK
        if node is not None:
            choices = list(PROG.models) + list(PROG.enums) + list(PROG.types) + list(SCALARS) + list(PROG.xtypes)
            REP.add(node.file, t[2] if len(t) > 2 else (line or node.line), 'E201', f"unknown type '{n}'",
                    near(n, choices))
        return UNK
    return t

def strip_opt(t):
    return t

def enum_vals(t):
    if t is None:
        return None
    if t[0] == 'enum' and t[1] in PROG.enums:
        return set(PROG.enums[t[1]].values)
    if t[0] == 'inline':
        return set(t[1])
    if t[0] == 'list':
        return None
    return None

# ---------------------------------------------------------------- scopes
class Scope:
    def __init__(self, parent=None, row=None, self_t=None, it=None, ui=None, ctx=None):
        self.parent, self.row, self.self_t, self.it, self.vars = parent, row, self_t, it, {}
        self.ui = ui if ui is not None else (parent.ui if parent else None)
        self.ctx = ctx if ctx is not None else (parent.ctx if parent else {})

    def define(self, name, t):
        self.vars[name] = t

    def set(self, name, t):
        s = self
        while s:
            if name in s.vars:
                if s.vars[name] is UNK or s.vars[name] is None:
                    s.vars[name] = t
                return
            s = s.parent
        self.vars[name] = t

    def all_names(self):
        out, s = set(), self
        while s:
            out |= set(s.vars)
            if s.row and s.row[0] in ('model', 'client', 'type', 'enum', 'rec'):
                out |= set(row_names(s.row))
            s = s.parent
        return out

AUTO = {'id', 'created_at', 'updated_at'}
ROW_METHODS = {'save', 'update', 'refresh', 'delete', 'inc', 'dec', 'out'}
QUERY_METHODS = {'where', 'filter', 'order', 'find', 'first', 'last', 'count', 'exists', 'any', 'none', 'all',
                 'sum', 'take', 'shuffle', 'order_as', 'map', 'cursor', 'page', 'group', 'update', 'delete', 'inc',
                 'dec', 'add', 'remove', 'has', 'empty', 'create', 'out', 'to_map', 'max', 'min'}
LIST_METHODS = {'map', 'filter', 'find', 'any', 'all', 'none', 'count', 'sum', 'first', 'last', 'sort', 'unique',
                'take', 'shuffle', 'group', 'to_map', 'join', 'add', 'empty', 'images', 'len', 'max', 'min',
                'remove', 'contains', 'reverse', 'out'}
ROW_ARG_METHODS = {'where', 'filter', 'order', 'count', 'any', 'none', 'all', 'sum', 'map', 'group', 'sort',
                   'to_map', 'remove', 'unique', 'max', 'min'}
TEXT_METHODS = {'trim', 'lower', 'upper', 'len', 'contains', 'starts', 'ends', 'cut', 'split', 'digits', 'as_int',
                'as_num', 'as_phone', 'matches', 'match', 'replace', 'local', 'url', 'mime', 'size', 'name',
                'seconds', 'minutes', 'hours', 'days', 'start', 'end', 'date', 'label', 'value', 'empty', 'trim'}
EDITOR = {'text', 'before_cursor', 'replace_before_cursor', 'clear', 'focus', 'unfocus'}
PAGED = {'items', 'refresh', 'insert_first', 'remove', 'meta', 'loading'}
PAGE = {'data', 'meta', 'next_cursor'}

def model_of(t):
    return PROG.models.get(t[1]) if t and t[0] in ('model', 'client', 'query', 'modeltype') else None

def field_t(f, ui=False):
    if f.t is None:
        return UNK
    t = rtype(f.t, ui=ui)
    if t[0] == 'list' and t[1][0] == 'model' and not ui:
        return ('query', t[1][1])
    if t[0] == 'list' and t[1][0] == 'xmodel':
        return ('list', UNK) if ui else ('xquery', t[1][1])
    if t[0] == 'list' and t[1][0] == 'client':
        return t
    return t

def out_keys(m):
    if not hasattr(m, '_keys'):
        keys = set()
        for shape, (node, start, params) in m.outs.items():
            p = P(node.toks[start:], node.line)
            try:
                items = parse_out_items(p)
                for k in node.kids:
                    items += parse_out_items(P(k.toks, k.line))
            except PErr:
                continue
            for it in items:
                if it[0] == 'oi_key':
                    keys.add(it[2])
                elif it[0] == 'oi_expr':
                    key = out_key(it[2])
                    if key:
                        keys.add(key)
                elif it[0] == 'oi_default':
                    pass
        m._keys = keys
    return m._keys

def row_names(row):
    m = model_of(row) if row[0] in ('model', 'client') else None
    if row[0] == 'model' and m:
        names = set(m.fields) | set(m.computed) | set(m.fns) | AUTO | {f'{n}_id' for n, f in m.fields.items()
                                                                      if is_rel(f)}
        if 'soft' in m.flags:
            names.add('deleted_at')
        return names
    if row[0] == 'client' and m:
        return out_keys(m) | set(m.client)
    if row[0] == 'type' and row[1] in PROG.types:
        return set(PROG.types[row[1]].fields)
    if row[0] == 'enum' and row[1] in PROG.enums:
        e = PROG.enums[row[1]]
        return {'label', 'value'} | {c for c, _ in e.cols} | set(e.fns)
    if row[0] == 'rec':
        return set(row[1])
    return set()

def is_rel(f):
    return f.t is not None and f.t[0] == 'ref' and f.t[1] in PROG.models

def row_member(row, name, ln=None):
    """Type of a bare/member name on a row type, or None if it has no such member."""
    k = row[0]
    if k == 'model':
        m = PROG.models.get(row[1])
        if not m:
            return UNK
        if name in m.fields:
            return field_t(m.fields[name])
        if name in m.computed:
            return computed_t(m, name)
        if name in m.fns:
            f = m.fns[name]
            return ('method', f) if f.params else fn_ret(f)
        if name in AUTO or (name == 'deleted_at' and 'soft' in m.flags):
            return T_INT if name == 'id' else T_TIME
        if name.endswith('_id') and name[:-3] in m.fields and is_rel(m.fields[name[:-3]]):
            return T_INT
        return None
    if k == 'client':
        m = PROG.models.get(row[1])
        if not m:
            return UNK
        if name in m.client:
            return field_t(m.client[name], ui=True)
        if name in out_keys(m):
            if name in m.fields:
                return field_t(m.fields[name], ui=True)
            return UNK
        return None
    if k == 'type':
        r = PROG.types.get(row[1])
        if r and name in r.fields:
            return rtype(r.fields[name].t)
        return None if r else UNK
    if k == 'enum':
        e = PROG.enums.get(row[1])
        if not e:
            return UNK
        if name == 'label' or name == 'value':
            return T_TEXT
        for c, ct in e.cols:
            if c == name:
                return T_NUM if ct in ('num', 'int') else T_TEXT
        if name in e.fns:
            return fn_ret(e.fns[name]) if not e.fns[name].params else ('method', e.fns[name])
        return None
    if k == 'rec':
        return UNK if name in row[1] else None
    return UNK

def computed_t(m, name):
    f = m.computed[name]
    if getattr(f, '_t', None) is None:
        f._t = UNK
        sc = Scope(None, row=('model', m.name), self_t=('model', m.name))
        f._t = ty(f.computed, sc, quiet=True)
    return f._t

def fn_ret(f):
    if f.ret is not None:
        return rtype(f.ret, ui=bool(f.owner and f.owner[0] == 'ui'))
    if f.inferred is not None:
        return f.inferred
    if f.body_expr is None or f.inferring:
        return UNK
    f.inferring = True
    sc = fn_scope(f)
    f.inferred = ty(f.body_expr, sc, quiet=True)
    f.inferring = False
    return f.inferred

def fn_scope(f, parent=None):
    owner = f.owner
    sc = Scope(parent)
    if owner and owner[0] == 'model':
        sc = Scope(parent, row=('model', owner[1]), self_t=('model', owner[1]))
    elif owner and owner[0] == 'enum':
        sc = Scope(parent, row=('enum', owner[1]), self_t=('enum', owner[1]))
    ui = bool(owner and owner[0] == 'ui')
    for prm in f.params:
        sc.define(prm.name, param_t(prm, ui))
    return sc

def param_t(prm, ui=False):
    if prm.t is None:
        if prm.default is not None:
            return lit_guess(prm.default)
        return UNK
    t = rtype(prm.t, ui=ui)
    return t

def lit_guess(e):
    if e[0] == 'lit':
        return LIT_T.get(e[2], UNK)
    if e[0] == 'str':
        return T_TEXT
    if e[0] == 'list':
        return ('list', UNK)
    return UNK

# ---------------------------------------------------------------- expression checking
GLOBALS = {'me', 'now', 'today', 'app', 'config', 'ai', 'signed_in', 'record', 'records', 'creating', 'editing',
           'created', 'link'}
BUILTINS = {'max': T_NUM, 'min': T_NUM, 'round': T_NUM, 'floor': T_INT, 'ceil': T_INT, 'abs': T_NUM,
            'clamp': T_NUM, 'given': T_BOOL, 'login': T_MAP, 'logout': UNK, 'logout_others': UNK,
            'revoke_tokens': UNK, 'Error': T_ERR, 't': T_TEXT, 'compact': T_TEXT, 'time_ago': T_TEXT,
            'need_login': T_BOOL, 'editor': ('editor',), 'changed': T_BOOL}

class Quiet:
    depth = 0

def report(line, file, code, msg, hint=None):
    if Quiet.depth == 0:
        REP.add(file, line, code, msg, hint)

CUR = {'file': None}

def ty(e, sc, expect=None, quiet=False):
    if quiet:
        Quiet.depth += 1
        try:
            return _ty(e, sc, expect)
        finally:
            Quiet.depth -= 1
    return _ty(e, sc, expect)

def unwrap_list(t):
    if t[0] == 'list':
        return t[1]
    if t[0] == 'query':
        return ('model', t[1])
    if t[0] == 'page':
        return t[1]
    if t[0] == 'paged':
        return t[1]
    return UNK

def _ty(e, sc, expect=None):
    k = e[0]
    ln = e[1]
    if k == 'name':
        return resolve_name(e[2], ln, sc, expect)
    if k == 'lit':
        return LIT_T.get(e[2], UNK)
    if k == 'str':
        for part in e[2]:
            if not isinstance(part, str):
                _ty(part, sc)
        return T_TEXT
    if k == 'list':
        inner = expect[1] if expect and expect[0] == 'list' else None
        el = UNK
        for it in e[2]:
            t = _ty(it, sc, inner)
            if el is UNK:
                el = t
        return ('list', el)
    if k == 'map':
        for key, v in e[2]:
            _ty(v, sc)
        return T_MAP
    if k == 'tuple':
        return ('tuple', [_ty(x, sc) for x in e[2]])
    if k == 'spread':
        return _ty(e[2], sc)
    if k == 'member':
        return member_t(_ty(e[2], sc), e[3], ln, sc)
    if k == 'call':
        return call_t(e, sc, expect)
    if k == 'index':
        t = _ty(e[2], sc)
        _ty(e[3], sc)
        if t[0] == 'list':
            return t[1]
        return UNK
    if k == 'pick':
        t = _ty(e[2], sc)
        check_out_items(e[3], row_scope(sc, row_of(t)), None)
        return T_MAP
    if k == 'bin':
        op = e[2]
        if op in ('==', '!='):
            a = _ty(e[3], sc)
            b = _ty(e[4], sc, a if enum_vals(a) else None)
            if enum_vals(b) and e[3][0] == 'name':
                pass
            return T_BOOL
        if op in ('in', 'not in'):
            a = _ty(e[3], sc)
            _ty(e[4], sc, ('list', a) if enum_vals(a) else None)
            return T_BOOL
        if op in ('and', 'or'):
            _ty(e[3], sc)
            _ty(e[4], sc)
            return T_BOOL
        if op == '??':
            a = _ty(e[3], sc, expect)
            b = _ty(e[4], sc, expect)
            return a if a is not UNK else b
        a = _ty(e[3], sc)
        b = _ty(e[4], sc)
        if op in ('<', '<=', '>', '>='):
            return T_BOOL
        if op == '+' and a[0] == 'list':
            return a
        if op == '+' and (a == T_TEXT or b == T_TEXT):
            return T_TEXT
        if a in (T_TIME, T_DATE):
            return a if b == T_DUR else T_DUR
        return T_NUM
    if k == 'not':
        _ty(e[2], sc)
        return T_BOOL
    if k == 'neg':
        return _ty(e[2], sc)
    if k == 'tern':
        _ty(e[2], sc)
        a = _ty(e[3], sc, expect)
        b = _ty(e[4], sc, expect)
        return a if a is not UNK else b
    if k == 'iff':
        _ty(e[3], sc)
        return _ty(e[2], sc, expect)
    if k == 'range':
        if e[2] is not None:
            _ty(e[2], sc)
        if e[3] is not None:
            _ty(e[3], sc)
        return ('range',)
    if k == 'lambda':
        lsc = Scope(sc)
        el = expect if expect is not None else UNK
        if el[0] == 'group' and len(e[2]) == 2:
            lsc.define(e[2][0], el[1])
            lsc.define(e[2][1], el[2])
        else:
            for i, prm in enumerate(e[2]):
                lsc.define(prm, el if i == 0 else UNK)
        body = e[3]
        if body[0] == 'assign':
            check_assign(body, lsc)
            return UNK
        return _ty(body, lsc)
    if k == 'api':
        return api_t(e, sc)
    if k == 'match':
        if e[2] is not None:
            _ty(e[2], sc)
        return UNK
    if k == 'assign':
        check_assign(e, sc)
        return UNK
    return UNK

def row_of(t):
    if t[0] in ('model', 'client', 'type', 'enum', 'rec'):
        return t
    if t[0] in ('query', 'modeltype'):
        return ('model', t[1])
    if t[0] in ('list', 'page', 'paged'):
        return row_of(t[1]) if t[1][0] != '?' else UNK
    return UNK

def row_scope(sc, row):
    it = row if row is not UNK else UNK
    return Scope(sc, row=row, it=it)

def resolve_name(name, ln, sc, expect=None):
    ev = enum_vals(expect)
    if ev is not None and name in ev:
        return expect if expect[0] in ('enum', 'inline') else UNK
    s, suppress = sc, False
    while s:
        if s.row is not None:
            if s.row is UNK:
                suppress = True
            else:
                mt = row_member(s.row, name)
                if mt is not None:
                    return mt
        if name in s.vars:
            return s.vars[name]
        if name == 'self' and s.self_t is not None:
            return s.self_t
        if name == 'it' and s.it is not None:
            return s.it
        s = s.parent
    if sc.ui is not None:
        t = ui_name(sc.ui, name)
        if t is not None:
            return t
    if name == 'me':
        return ('model', auth_user()) if auth_user() else UNK
    if name == 'config':
        return ('config',)
    if name == 'app':
        return ('appv',)
    if name == 'ai':
        return ('ai',)
    if name == 'records':
        return ('query', sc.ctx.get('model')) if sc.ctx.get('model') else UNK
    if name == 'record':
        return ('model', sc.ctx.get('model')) if sc.ctx.get('model') else UNK
    if name in GLOBALS:
        return UNK
    if name in PROG.fns:
        f = PROG.fns[name]
        return fn_ret(f) if not f.params else ('fn', f)
    if name in PROG.xfns:
        return ('xfn', PROG.xfns[name])
    if name in PROG.consts:
        return UNK
    if name in PROG.models:
        return ('modeltype', name) if not PROG.models[name].extern else ('xmodeltype', name)
    if name in PROG.enums:
        return ('enumtype', name)
    if name in PROG.types or name in PROG.xtypes:
        return ('typetype', name)
    if name in PROG.jobs:
        return ('job', name)
    if name in BUILTINS:
        return ('builtin', name)
    if name in PROG.xcomps or name in PROG.uis:
        return ('comp', name)
    if ev is not None and not suppress:
        report(ln, CUR['file'], 'E205', f"'{name}' is not a value of {type_name(expect)}",
               near(name, ev) or 'values: ' + ' '.join(sorted(ev)))
        return UNK
    if name in PROG.enum_values or name in COLOR_WORDS or name in PROG.colors or name in UI_COLORS:
        return UNK
    if not suppress:
        cands = sc.all_names() | set(PROG.fns) | GLOBALS | set(PROG.models) | set(PROG.enums) | set(BUILTINS)
        if sc.ui is not None:
            cands |= ui_all_names(sc.ui)
        hint = near(name, cands) or near(name, PROG.enum_values | COLOR_WORDS | UI_COLORS | PROG.colors)
        report(ln, CUR['file'], 'E206', f"unknown name '{name}'", hint)
    return UNK

def type_name(t):
    if t[0] == 'inline':
        return '|'.join(t[1])
    return t[1] if len(t) > 1 else t[0]

def auth_user():
    a = PROG.auth
    if not a:
        return None
    for k in a.kids:
        if k.toks[0].v == 'user' and len(k.toks) > 1:
            return k.toks[1].v if k.toks[1].v in PROG.models else None
    return None

def ui_name(ui, name):
    u = ui
    while u:
        for prm in u.params:
            if prm.name == name:
                return param_t(prm, ui=True)
        if name in u.states:
            st, init, node = u.states[name]
            if st is not None:
                return rtype(st, ui=True)
            return ui_value_t(u, init)
        if name in u.derived:
            d = u.derived[name]
            if len(d) == 2:
                u.derived[name] = (d[0], d[1], UNK)
                t = ty(d[0], Scope(None, ui=u), quiet=True)
                u.derived[name] = (d[0], d[1], t)
                return t
            return d[2]
        if name in u.fns:
            return ('fn', u.fns[name])
        if name in u.comps:
            return ('comp', name)
        u = u.parent
    if name == 'signed_in':
        return T_BOOL
    return None

def ui_value_t(u, init):
    return ty(init, Scope(None, ui=u), quiet=True)

def member_t(t, name, ln, sc):
    k = t[0]
    file = CUR['file']
    if k in ('?', 'xmodel', 'xmodeltype', 'tuple', 'fnt'):
        return UNK
    if k == 'model':
        m = PROG.models.get(t[1])
        mt = row_member(t, name)
        if mt is not None:
            return mt
        if name in ROW_METHODS:
            return UNK
        if m:
            report(ln, file, 'E203', f"{m.name} has no field '{name}'", near(name, row_names(t) | ROW_METHODS))
        return UNK
    if k == 'client':
        m = PROG.models.get(t[1])
        mt = row_member(t, name)
        if mt is not None:
            return mt
        if m:
            report(ln, file, 'E203', f"{m.name} rows in the apps have no '{name}'",
                   near(name, row_names(t)) or "apps see the model's out keys and client fields")
        return UNK
    if k == 'type':
        mt = row_member(t, name)
        if mt is None:
            report(ln, file, 'E203', f"type {t[1]} has no field '{name}'", near(name, row_names(t)))
            return UNK
        return mt
    if k == 'enum':
        mt = row_member(t, name)
        if mt is None:
            report(ln, file, 'E203', f"{t[1]} values have no '{name}'", near(name, row_names(t)))
            return UNK
        return mt
    if k == 'query':
        if sc is not None and sc.ctx.get('table') and name not in QUERY_METHODS:
            mt = row_member(('model', t[1]), name)
            if mt is not None:
                return ('list', mt)
        return query_member(t, name, ln, None, None, sc)
    if k == 'grouped':
        if name in ('count',):
            return ('list', ('rec', t[2] + (name,)))
        report(ln, file, 'E203', f"a grouped query has no '{name}'", 'use .count, .sum(f), .max(f) or .min(f)')
        return UNK
    if k == 'rec':
        if name in t[1]:
            return UNK
        report(ln, file, 'E203', f"the row has no '{name}'", near(name, t[1]) or 'keys: ' + ', '.join(t[1]))
        return UNK
    if k == 'modeltype':
        if name in ('all',):
            return ('query', t[1])
        return query_member(('query', t[1]), name, ln, None, None, sc)
    if k == 'enumtype':
        if name == 'all':
            return ('list', ('enum', t[1]))
        if name == 'parse':
            return ('method', None)
        report(ln, file, 'E203', f"enum {t[1]} has no '{name}'", 'use .all or .parse(text)')
        return UNK
    if k == 'list':
        if name in ('count', 'len'):
            return T_INT
        if name in ('first', 'last'):
            return t[1]
        if name in ('empty',):
            return T_BOOL
        if name in ('shuffle', 'unique', 'reverse'):
            return t
        if name in LIST_METHODS:
            return UNK
        report(ln, file, 'E203', f"a list has no '{name}'", near(name, LIST_METHODS))
        return UNK
    if k == 'config':
        if PROG.config and name not in PROG.config:
            report(ln, file, 'E207', f"config has no key '{name}'", near(name, PROG.config))
        return UNK
    if k == 'appv':
        if name not in ('name', 'timezone', 'locale', 'region', 'url'):
            report(ln, file, 'E203', f"app has no '{name}'", 'app.name, app.timezone')
        return T_TEXT
    if k == 'ai':
        if name not in ('text', 'json'):
            report(ln, file, 'E203', f"ai has no '{name}'", 'ai.text(...) or ai.json(...)')
        return UNK
    if k == 'editor':
        if name not in EDITOR:
            report(ln, file, 'E203', f"an editor has no '{name}'", near(name, EDITOR))
        return T_TEXT if name in ('text', 'before_cursor') else UNK
    if k == 'paged':
        if name not in PAGED:
            report(ln, file, 'E203', f"a paged source has no '{name}'", near(name, PAGED))
            return UNK
        if name == 'items':
            return ('list', t[1])
        return UNK
    if k == 'page':
        if name not in PAGE:
            report(ln, file, 'E203', f"a page reply has no '{name}'", near(name, PAGE))
            return UNK
        if name == 'data':
            return ('list', t[1])
        return UNK
    if k == 's':
        s = t[1]
        if s in ('text', 'email', 'url', 'phone', 'color'):
            if name in ('len',):
                return T_INT
            if name in ('matches', 'contains', 'starts', 'ends', 'empty'):
                return ('method', None)
            if name == 'local':
                return T_TEXT
            if name == 'as_phone':
                return ('s', 'phone')
            return T_TEXT
        if s in ('image', 'file'):
            if name not in ('url', 'mime', 'size', 'name'):
                report(ln, file, 'E203', f"a {s} has no '{name}'", 'url, mime, size, name')
            return T_INT if name == 'size' else T_TEXT
        if s in ('time', 'date'):
            return T_TIME if name in ('start', 'end') else UNK
        if s == 'dur':
            return T_NUM
        if s in ('int', 'num'):
            if name in ('minutes', 'seconds', 'hours', 'days'):
                return T_DUR
        return UNK
    if k == 'error':
        return UNK
    return UNK

def query_member(t, name, ln, args, kwargs, sc):
    m = PROG.models.get(t[1])
    if name in ('first', 'last', 'find'):
        return ('model', t[1])
    if name in ('count', 'sum', 'max', 'min'):
        return T_NUM
    if name in ('exists', 'any', 'none', 'all', 'empty', 'add', 'remove', 'has'):
        return T_BOOL
    if name in ('page', 'cursor'):
        return ('page', ('model', t[1]))
    if name in ('map', 'group', 'to_map', 'out'):
        return ('list', UNK)
    if name in ('update', 'delete', 'inc', 'dec'):
        return T_INT
    if name == 'create':
        return ('model', t[1])
    if name in QUERY_METHODS:
        return t
    if m:
        hint = near(name, QUERY_METHODS)
        if name in m.fields or name in m.computed:
            hint = f"use .map({name}) to read one column"
        report(ln, CUR['file'], 'E203', f"a query of {m.name} has no method '{name}'", hint)
    return UNK

def check_fields_named(m, kwargs, args, sc, ln, what):
    if not m or m.extern:
        for _, v, _ in kwargs:
            _ty(v, sc)
        for a in args:
            _ty(a, sc)
        return
    names = set(m.fields) | {f'{n}_id' for n, f in m.fields.items() if is_rel(f)}
    for key, v, kl in kwargs:
        if key not in names:
            report(kl, CUR['file'], 'E203', f"{m.name} has no field '{key}'", near(key, names))
            _ty(v, sc)
        else:
            f = m.fields.get(key)
            _ty(v, sc, field_t(f) if f else None)
    for a in args:
        if a[0] == 'name':
            if a[2] not in names:
                report(a[1], CUR['file'], 'E203', f"{m.name} has no field '{a[2]}' ({what} uses the name as the field)",
                       near(a[2], names))
            _ty(a, sc)
        else:
            _ty(a, sc)

def call_t(e, sc, expect):
    ln, fn, args, kwargs = e[1], e[2], e[3], e[4]
    file = CUR['file']
    if fn[0] == 'member':
        obj = _ty(fn[2], sc)
        return method_call(obj, fn[3], args, kwargs, sc, ln)
    if fn[0] == 'name':
        n = fn[2]
        local = None
        s = sc
        while s:
            if n in s.vars:
                local = s.vars[n]
                break
            s = s.parent
        if local is None and sc.ui is not None:
            local = ui_name(sc.ui, n)
        if local is not None and local[0] not in ('fn', 'comp'):
            for a in args:
                _ty(a, sc)
            for _, v, _ in kwargs:
                _ty(v, sc)
            return UNK
        if local is not None and local[0] == 'fn':
            return check_call_args(local[1], args, kwargs, sc, ln)
        if local is not None and local[0] == 'comp':
            return check_comp_call(n, args, kwargs, sc, ln)
        # model methods called bare inside a row scope (visible_to(me))
        s = sc
        while s:
            if s.row is not None and s.row[0] == 'model':
                m = PROG.models.get(s.row[1])
                if m and n in m.fns:
                    return check_call_args(m.fns[n], args, kwargs, sc, ln)
            if s.row is not None and s.row[0] == 'enum':
                en = PROG.enums.get(s.row[1])
                if en and n in en.fns:
                    return check_call_args(en.fns[n], args, kwargs, sc, ln)
            s = s.parent
        if n in PROG.fns:
            return check_call_args(PROG.fns[n], args, kwargs, sc, ln)
        if n in PROG.xfns:
            for a in args:
                _ty(a, sc)
            for _, v, _ in kwargs:
                _ty(v, sc)
            f = PROG.xfns[n]
            return rtype(f.ret) if f.ret else UNK
        if n in BUILTINS:
            if n == 'Error':
                for i, a in enumerate(args):
                    if not (i == 0 and a[0] == 'name'):
                        _ty(a, sc)
                for key, v, _ in kwargs:
                    if not (key == 'msg' and v[0] == 'name'):
                        _ty(v, sc)
                return T_ERR
            if n == 't':
                for a in args[1:]:
                    _ty(a, sc)
                return T_TEXT
            if n == 'given':
                return T_BOOL
            if n == 'changed':
                return T_BOOL
            for a in args:
                _ty(a, sc)
            for _, v, _ in kwargs:
                _ty(v, sc)
            return BUILTINS[n]
        if n in PROG.uis or n in PROG.xcomps:
            return check_comp_call(n, args, kwargs, sc, ln)
        if n in PROG.jobs:
            return check_call_args(PROG.jobs[n], args, kwargs, sc, ln)
        resolve_name(n, ln, sc)
        for a in args:
            _ty(a, sc)
        for _, v, _ in kwargs:
            _ty(v, sc)
        return UNK
    _ty(fn, sc)
    for a in args:
        _ty(a, sc)
    return UNK

def check_call_args(f, args, kwargs, sc, ln):
    params = f.params
    ui = bool(f.owner and f.owner[0] == 'ui')
    if len(args) > len(params):
        report(ln, CUR['file'], 'E208', f"{f.name} takes {len(params)} argument(s), got {len(args)}",
               'params: ' + ', '.join(p.name for p in params) if params else None)
    for i, a in enumerate(args):
        pt = param_t(params[i], ui) if i < len(params) else None
        _ty(a, sc, pt)
    names = {p.name: p for p in params}
    for key, v, kl in kwargs:
        if key not in names:
            report(kl, CUR['file'], 'E208', f"{f.name} has no param '{key}'", near(key, names))
            _ty(v, sc)
        else:
            _ty(v, sc, param_t(names[key], ui))
    return fn_ret(f)

def check_comp_call(n, args, kwargs, sc, ln):
    params = None
    u = sc.ui
    while u:
        if n in u.comps:
            params = u.comps[n].params
            break
        u = u.parent
    if params is None:
        params = PROG.uis[n].params if n in PROG.uis else PROG.xcomps.get(n, [])
    for i, a in enumerate(args):
        _ty(a, sc, param_t(params[i], True) if i < len(params) else None)
    if len(args) > len(params):
        report(ln, CUR['file'], 'E208', f"{n} takes {len(params)} argument(s), got {len(args)}")
    names = {p.name: p for p in params}
    for key, v, kl in kwargs:
        if key not in names:
            report(kl, CUR['file'], 'E208', f"{n} has no param '{key}'", near(key, names))
        _ty(v, sc)
    return UNK

def lambda_or_row(a, sc, el):
    """A function argument: a lambda gets the element type, a bare expression gets the item's fields."""
    if a[0] == 'lambda':
        return _ty(a, sc, el)
    return _ty(a, row_scope(sc, row_of(el) if el is not UNK else UNK) if el[0] != 's' else Scope(sc, it=el))

FIELD_ARG_METHODS = ROW_ARG_METHODS | {'find', 'update', 'inc', 'dec', 'order_as', 'create', 'add', 'filter',
                                       'where', 'order', 'count', 'sum', 'any', 'none', 'all', 'first', 'last'}

def method_call(obj, name, args, kwargs, sc, ln):
    k = obj[0]
    file = CUR['file']
    if k in ('?', 'xmodel', 'xmodeltype', 'xquery'):
        # The type is open (extern model, JSON): bare names in the args may be its fields.
        rsc = Scope(sc, row=UNK) if name in FIELD_ARG_METHODS else sc
        for a in args:
            _ty(a, rsc)
        for _, v, _ in kwargs:
            _ty(v, sc)
        if k in ('xquery', 'xmodeltype') and name in ('first', 'last', 'find', 'create'):
            return ('xmodel', obj[1])
        if k in ('xquery', 'xmodeltype') and name in ('where', 'order', 'filter', 'take', 'shuffle'):
            return ('xquery', obj[1])
        return UNK
    if k == 'grouped':
        m = PROG.models.get(obj[1])
        rsc = row_scope(sc, ('model', obj[1]) if m else UNK)
        for a in args:
            _ty(a, rsc)
        if name in ('count', 'sum', 'max', 'min', 'avg'):
            return ('list', ('rec', obj[2] + (name,)))
        report(ln, file, 'E203', f"a grouped query has no '{name}'", 'use .count, .sum(f), .max(f) or .min(f)')
        return UNK
    if k in ('modeltype', 'query'):
        m = PROG.models.get(obj[1])
        q = ('query', obj[1])
        el = ('model', obj[1])
        if name in ('create', 'add') and k == 'modeltype':
            check_fields_named(m, kwargs, args, sc, ln, name)
            return el if name == 'create' else T_BOOL
        if name in ('add', 'remove', 'has') and k == 'query':
            for a in args:
                _ty(a, sc)
            return T_BOOL
        if name == 'find':
            for a in args:
                _ty(a, sc)
            check_fields_named(m, kwargs, [], sc, ln, 'find')
            return el
        if name == 'update':
            check_fields_named(m, kwargs, args, sc, ln, 'update')
            return T_INT
        if name in ('inc', 'dec'):
            check_field_arg(m, args, sc, ln)
            return T_INT
        if name == 'filter':
            # filter(a, b): bare names of params, compared with the fields of the same name, only when given.
            # filter(cond) with any other expression is where(cond).
            rsc = row_scope(sc, el if (m and not m.extern) else UNK)
            for a in args:
                if a[0] == 'name' and has_var(sc, a[2]):
                    if m and not m.extern and row_member(el, a[2]) is None:
                        report(a[1], file, 'E203', f"{m.name} has no field '{a[2]}' (filter compares a field "
                                                   f"with the param of the same name)", near(a[2], row_names(el)))
                    _ty(a, sc)
                else:
                    _ty(a, rsc)
            return q
        if name == 'group':
            rsc = row_scope(sc, el if (m and not m.extern) else UNK)
            keys = []
            for a in args:
                _ty(a, rsc)
                key = out_key(a)
                if key:
                    keys.append(key)
            return ('grouped', obj[1], tuple(keys))
        if name in ('where', 'order', 'count', 'any', 'none', 'all', 'sum', 'max', 'min'):
            rsc = row_scope(sc, el if (m and not m.extern) else UNK)
            for a in args:
                _ty(a, rsc)
            if name in ('count', 'sum', 'max', 'min'):
                return T_NUM
            if name in ('any', 'none', 'all'):
                return T_BOOL
            return q
        if name == 'map':
            rsc = row_scope(sc, el if (m and not m.extern) else UNK)
            for a in args:
                if a[0] == 'lambda':
                    _ty(a, sc, el)
                else:
                    _ty(a, rsc)
            return ('list', UNK)
        if name == 'order_as':
            rsc = row_scope(sc, el if (m and not m.extern) else UNK)
            if args:
                _ty(args[0], rsc)
            for a in args[1:]:
                _ty(a, sc)
            return q
        if name in ('take', 'cursor', 'page'):
            for a in args:
                _ty(a, sc)
            return ('page', el) if name in ('cursor', 'page') else q
        if name == 'out':
            check_out_call(m, args, kwargs, sc, ln)
            return ('list', UNK)
        r = query_member(q, name, ln, args, kwargs, sc)
        for a in args:
            _ty(a, sc)
        return r
    if k == 'model':
        m = PROG.models.get(obj[1])
        if name == 'update':
            check_fields_named(m, kwargs, args, sc, ln, 'update')
            return obj
        if name in ('inc', 'dec'):
            check_field_arg(m, args, sc, ln)
            return obj
        if name == 'out':
            check_out_call(m, args, kwargs, sc, ln)
            return T_MAP
        if name in ('save', 'refresh', 'delete'):
            return obj
        if m and name in m.fns:
            return check_call_args(m.fns[name], args, kwargs, sc, ln)
        mt = member_t(obj, name, ln, sc)
        if mt[0] == 'query':
            return method_call(mt, 'where', args, kwargs, sc, ln) if False else mt
        for a in args:
            _ty(a, sc)
        return UNK
    if k == 'list':
        el = obj[1]
        if name not in LIST_METHODS:
            report(ln, file, 'E203', f"a list has no '{name}'", near(name, LIST_METHODS))
        if name in ROW_ARG_METHODS or name in ('find',):
            for a in args:
                lambda_or_row(a, sc, el)
        elif name == 'to_map':
            for a in args:
                lambda_or_row(a, sc, el)
        else:
            for a in args:
                _ty(a, sc)
        for _, v, _ in kwargs:
            _ty(v, sc)
        if name in ('filter', 'sort', 'take', 'shuffle', 'unique'):
            return obj
        if name == 'group':
            return ('list', ('group', UNK, obj))
        if name in ('find', 'first', 'last'):
            return el
        if name in ('count', 'sum', 'len'):
            return T_NUM
        if name in ('any', 'all', 'none', 'empty', 'contains'):
            return T_BOOL
        if name == 'join':
            return T_TEXT
        if name == 'map':
            return ('list', UNK)
        return UNK
    if k == 'enumtype':
        for a in args:
            _ty(a, sc)
        if name == 'parse':
            return ('enum', obj[1])
        return member_t(obj, name, ln, sc)
    if k == 'enum':
        e = PROG.enums.get(obj[1])
        if e and name in e.fns:
            return check_call_args(e.fns[name], args, kwargs, sc, ln)
        member_t(obj, name, ln, sc)
        for a in args:
            _ty(a, sc)
        return UNK
    if k == 'paged':
        if name not in PAGED:
            report(ln, file, 'E203', f"a paged source has no '{name}'", near(name, PAGED))
        for a in args:
            if name == 'remove':
                lambda_or_row(a, sc, obj[1])
            else:
                _ty(a, sc)
        return UNK
    if k == 'ai':
        member_t(obj, name, ln, sc)
        res = UNK
        for i, a in enumerate(args):
            t = _ty(a, sc)
            if i == 1 and name == 'json':
                if t[0] == 'typetype':
                    res = ('type', t[1]) if t[1] in PROG.types else UNK
        for key, v, kl in kwargs:
            if key == 'tag':
                continue
            if key not in ('model', 'max', 'temp', 'timeout', 'images', 'user', 'meta', 'system'):
                report(kl, file, 'E208', f"ai.{name} has no option '{key}'",
                       'options: model max temp timeout images user meta tag')
            _ty(v, sc)
        return T_TEXT if name == 'text' else res
    if k in ('editor', 'config', 'appv', 'page'):
        member_t(obj, name, ln, sc)
        for a in args:
            _ty(a, sc)
        return UNK
    mt = member_t(obj, name, ln, sc)
    for a in args:
        _ty(a, sc)
    for _, v, _ in kwargs:
        _ty(v, sc)
    if mt and mt[0] == 'method':
        return T_BOOL if name in ('matches', 'contains', 'starts', 'ends') else UNK
    if k == 's' and obj[1] in ('text', 'phone', 'email', 'url'):
        if name == 'match':
            return ('list', T_TEXT)
        if name == 'split':
            return ('list', T_TEXT)
        if name in ('matches', 'contains', 'starts', 'ends'):
            return T_BOOL
        return T_TEXT
    if k == 'list' or (k == 's' and obj[1] == 'file'):
        return ('list', UNK)
    return UNK

def check_field_arg(m, args, sc, ln):
    if args and args[0][0] == 'name' and m and not m.extern:
        if args[0][2] not in m.fields:
            report(args[0][1], CUR['file'], 'E203', f"{m.name} has no field '{args[0][2]}'", near(args[0][2], m.fields))
    for a in args[1:]:
        _ty(a, sc)

def check_out_call(m, args, kwargs, sc, ln):
    if not m or m.extern:
        return
    for a in args:
        if a[0] == 'name':
            if a[2] not in m.outs:
                report(a[1], CUR['file'], 'E210', f"{m.name} has no out shape '{a[2]}'",
                       near(a[2], [s for s in m.outs if s]) or 'shapes: ' + ', '.join(s or 'default' for s in m.outs))
        else:
            _ty(a, sc)
    allowed = set()
    for shape, (node, start, params) in m.outs.items():
        allowed |= {p.name for p in params}
    for key, v, kl in kwargs:
        if key not in allowed:
            report(kl, CUR['file'], 'E208', f"{m.name}'s out shapes have no param '{key}'", near(key, allowed))
        _ty(v, sc)

# ---------------------------------------------------------------- endpoints and app calls
def ep_path(ep):
    return [s for s in (ep.base.strip('/').split('/') if ep.base.strip('/') else []) if s] + ep.segs

def api_t(e, sc):
    _, ln, method, segs, args, kwargs, paged, opts = e
    file = CUR['file']
    for s in segs:
        if isinstance(s, tuple):
            _ty(s[1], sc)
    found, same_path = None, []
    for ep in PROG.endpoints:
        if len(ep.segs) != len(segs):
            continue
        ok = True
        for a, b in zip(ep.segs, segs):
            if a.startswith(':'):
                continue
            if isinstance(b, tuple) or a != b:
                ok = False
                break
        if ok:
            same_path.append(ep)
            if ep.method == method:
                found = ep
    shown = '/'.join(s if isinstance(s, str) else '{…}' for s in segs)
    if found is None:
        if same_path:
            report(ln, file, 'E301', f"no {method.upper()} endpoint at {shown}",
                   'it has ' + ', '.join(sorted({x.method.upper() for x in same_path})))
        else:
            paths = ['/'.join(x.segs) for x in PROG.endpoints]
            report(ln, file, 'E301', f"no endpoint matches {method.upper()} {shown}",
                   near('/'.join(s if isinstance(s, str) else ':x' for s in segs), paths))
        for a in args:
            _ty(a, sc)
        for _, v, _ in kwargs:
            _ty(v, sc)
        return UNK
    pnames = {p.name: p for p in found.params} if not found.extern or found.params else None
    implicit = found.implicit
    for a in args:
        t = _ty(a, sc)
        if a[0] == 'name' and pnames is not None and a[2] not in pnames and a[2] not in implicit:
            report(a[1], file, 'E302', f"{method.upper()} {'/'.join(found.segs)} has no param '{a[2]}'",
                   near(a[2], set(pnames) | implicit))
    for key, v, kl in kwargs:
        _ty(v, sc)
        if pnames is not None and key not in pnames and key not in implicit:
            report(kl, file, 'E302', f"{method.upper()} {'/'.join(found.segs)} has no param '{key}'",
                   near(key, set(pnames) | implicit))
    res = to_client(found.result)
    if paged:
        el = res[1] if res[0] in ('page', 'list') else UNK
        psc = Scope(sc)
        for o in opts:
            _ty(o, psc, ('page', el))
        return ('paged', el)
    return res

def to_client(t):
    k = t[0]
    if k == 'model':
        return ('client', t[1])
    if k == 'query':
        return ('list', ('client', t[1]))
    if k == 'page':
        return ('page', to_client(t[1]))
    if k == 'list':
        return ('list', to_client(t[1]))
    return UNK

# ---------------------------------------------------------------- statements and bodies
def collect_assigned(nodes, sc, locals_):
    for n in nodes:
        try:
            st = parse_stmt(n.toks, n.line, locals_)
        except PErr:
            continue
        def take(st):
            if st is None:
                return
            if st[0] == 'assign':
                for t in st[2]:
                    if t[0] == 'name' and not has_var(sc, t[2]) and not (sc.ui is not None and
                                                                          ui_name(sc.ui, t[2]) is not None):
                        sc.define(t[2], UNK)
                        locals_.add(t[2])
            elif st[0] == 'for':
                for v in st[2]:
                    if not has_var(sc, v):
                        sc.define(v, UNK)
                        locals_.add(v)
                take(st[4])
            elif st[0] == 'catch' and st[3]:
                sc.define(st[3], T_ERR)
                locals_.add(st[3])
            elif st[0] in ('if', 'else'):
                take(st[-1])
        take(st)
        collect_assigned(n.kids, sc, locals_)

def has_var(sc, name):
    s = sc
    while s:
        if name in s.vars:
            return True
        s = s.parent
    return False

BODY_DEPTH = [0]

def check_body(nodes, sc, ctx):
    top = BODY_DEPTH[0] == 0
    BODY_DEPTH[0] += 1
    try:
        pre = set(sc.all_names())
        locals_ = set(pre)
        collect_assigned(nodes, sc, locals_)
        last = UNK
        for n in nodes:
            last = check_node(n, sc, ctx, locals_)
    finally:
        BODY_DEPTH[0] -= 1
    if top:
        warn_unused(nodes, sc, pre)
    return last

def names_in(e, out):
    if isinstance(e, tuple):
        if len(e) >= 3 and e[0] == 'name' and isinstance(e[2], str):
            out.add(e[2])
            return
        if e and e[0] == 'lambda':
            names_in(e[3], out)
            return
        for x in e:
            names_in(x, out)
    elif isinstance(e, list):
        for x in e:
            names_in(x, out)
    elif isinstance(e, dict):
        for x in e.values():
            names_in(x, out)

def warn_unused(nodes, sc, pre):
    """W601: a local that is assigned and never read is usually a misspelled name."""
    assigned, reads = {}, set()

    def stmt(st):
        if st is None:
            return
        if st[0] == 'assign':
            for t in st[2]:
                if t[0] == 'name' and st[3] == '=':
                    assigned.setdefault(t[2], st[1])
                else:
                    names_in(t, reads)
            names_in(st[4], reads)
        elif st[0] in ('if', 'else', 'for', 'check', 'on', 'item'):
            names_in(st[:-1], reads)
            stmt(st[-1])
        else:
            names_in(st, reads)

    def walk(ns):
        for n in ns:
            try:
                stmt(parse_stmt(n.toks, n.line))
            except PErr:
                for t in n.toks:
                    if t.k == 'name':
                        reads.add(t.v)
                    elif t.k == 'str':
                        try:
                            names_in(parse_str(t), reads)
                        except PErr:
                            pass
            walk(n.kids)

    walk(nodes)
    for name, line in assigned.items():
        if name in reads or name in pre or name.startswith('_'):
            continue
        if sc.ui is not None and ui_name(sc.ui, name) is not None:
            continue
        cands = (sc.all_names() | (ui_all_names(sc.ui) if sc.ui is not None else set())) - {name}
        report(line, CUR['file'], 'W601', f"'{name}' is assigned but never read", near(name, cands))

def ui_all_names(ui):
    out, u = set(), ui
    while u:
        out |= set(u.states) | set(u.derived) | set(u.fns) | {p.name for p in u.params}
        u = u.parent
    return out

def check_node(n, sc, ctx, locals_):
    try:
        st = parse_stmt(n.toks, n.line, locals_)
    except PErr as e:
        perr(n, e)
        return UNK
    return check_stmt(st, n, sc, ctx, locals_)

def check_stmt(st, n, sc, ctx, locals_):
    k = st[0]
    kids = n.kids if n is not None else []
    if k == 'expr':
        e = st[2]
        if e[0] == 'match':
            return check_match(e, kids, sc, ctx, locals_)
        t = _ty(e, sc)
        if kids:
            check_body(kids, sc, ctx)
        return t
    if k == 'assign':
        val = st[4]
        if val[0] == 'name' and val[2] == 'transaction' and kids:
            t = check_body(kids, sc, ctx)
            set_targets(st[2], t, sc)
            return t
        if val[0] == 'match' and kids:
            t = check_match(val, kids, sc, ctx, locals_)
            set_targets(st[2], t, sc)
            return t
        check_assign(st, sc)
        if kids:
            check_body(kids, sc, ctx)
        return UNK
    if k == 'if':
        _ty(st[2], sc)
        if st[3] is not None:
            check_stmt(st[3], None, sc, ctx, locals_)
        check_body(kids, sc, ctx)
        return UNK
    if k == 'else':
        if st[2] is not None:
            check_stmt(st[2], None, sc, ctx, locals_)
        check_body(kids, sc, ctx)
        return UNK
    if k == 'for':
        it = _ty(st[3], sc)
        el = unwrap_list(it)
        if el[0] == 'group' and len(st[2]) > 1:
            sc.set(st[2][0], el[1])
            sc.set(st[2][1], el[2])
        else:
            sc.set(st[2][0], el)
            if len(st[2]) > 1:
                sc.set(st[2][1], T_INT)
        if st[4] is not None:
            check_stmt(st[4], None, sc, ctx, locals_)
        check_body(kids, sc, ctx)
        return UNK
    if k == 'return':
        exprs = st[2]
        expect = ctx.get('ret')
        ts = [_ty(x, sc, expect) for x in exprs]
        check_clauses(st[3], sc)
        if ts:
            ctx.setdefault('returns', []).append(ts[0] if len(ts) == 1 else ('tuple', ts))
        return UNK
    if k == 'check':
        _ty(st[2], sc)
        check_stmt(st[3], None, sc, ctx, locals_)
        return UNK
    if k == 'fail':
        if st[3] is not None:
            _ty(st[3], sc)
        check_clauses(st[4], sc)
        return UNK
    if k in ('try', 'transaction', 'catch', 'lock', 'debounce', 'menu'):
        if k == 'lock':
            _ty(st[2], sc)
        t = check_body(kids, sc, ctx)
        return t if k == 'transaction' else UNK
    if k == 'queue':
        e = st[2]
        if e[0] == 'call' and e[2][0] == 'name':
            if e[2][2] not in PROG.jobs:
                report(e[1], n.file if n else CUR['file'], 'E502', f"'{e[2][2]}' is not a job",
                       near(e[2][2], PROG.jobs))
                for a in e[3]:
                    _ty(a, sc)
            else:
                check_call_args(PROG.jobs[e[2][2]], e[3], e[4], sc, e[1])
        else:
            report(st[1], CUR['file'], 'E104', 'queue takes a job call: queue name(args)')
        return UNK
    if k in ('report', 'toast', 'error', 'copy', 'open', 'expect'):
        _ty(st[2], sc)
        return UNK
    if k == 'go':
        _ty(st[2], sc)
        if st[3] is not None:
            _ty(st[3], sc)
        return UNK
    if k == 'item':
        _, ln, icon, label, cond, act = st
        if icon is not None:
            _ty(icon, sc)
        _ty(label, sc)
        if cond is not None:
            _ty(cond, sc)
        check_stmt(act, None, sc, ctx, locals_)
        return UNK
    if k == 'on':
        if st[3] is not None:
            check_stmt(st[3], None, sc, ctx, locals_)
        if kids:
            check_body(kids, sc, ctx)
        return UNK
    if kids:
        check_body(kids, sc, ctx)
    return UNK

def check_assign(st, sc):
    targets, op, val = st[2], st[3], st[4]
    tt = None
    if len(targets) == 1 and targets[0][0] == 'member':
        tt = _ty(targets[0], sc)
    v = _ty(val, sc, tt if tt and enum_vals(tt) else None)
    if op == '=':
        set_targets(targets, v, sc)
    else:
        for t in targets:
            _ty(t, sc)

def set_targets(targets, v, sc):
    if len(targets) == 1:
        t = targets[0]
        if t[0] == 'name':
            sc.set(t[2], v)
        else:
            _ty(t, sc)
        return
    vs = v[1] if v[0] == 'tuple' else [UNK] * len(targets)
    for i, t in enumerate(targets):
        if t[0] == 'name':
            sc.set(t[2], vs[i] if i < len(vs) else UNK)

def check_clauses(cl, sc):
    for key, v in cl.items():
        if key == 'msg':
            if v[0] == 'expr':
                _ty(v[1], sc)
        elif key in ('meta', 'data', 'with'):
            _ty(v, sc)

def check_match(e, kids, sc, ctx, locals_):
    subj = _ty(e[2], sc) if e[2] is not None else None
    out = UNK
    expect_ret = ctx.get('ret')
    if not kids:
        report(e[1], CUR['file'], 'E104', 'match needs its arms on indented lines below')
    for k in kids:
        p = P(k.toks, k.line)
        try:
            if p.is_name('else') and p.is_op(':', 1):
                p.next()
                p.next()
            else:
                pat = parse_expr(p, 0)
                p.expect_op(':')
                if subj is not None:
                    _ty(pat, sc, subj if enum_vals(subj) else None)
                else:
                    _ty(pat, sc)
            rest = p.rest()
            if not rest:
                raise PErr(None, 'a match arm needs a result after ":"', k.line)
            st = parse_stmt(rest, k.line, locals_)
        except PErr as ex:
            perr(k, ex)
            continue
        if st[0] == 'expr':
            t = _ty(st[2], sc, expect_ret)
            if out is UNK:
                out = t
        else:
            check_stmt(st, None, sc, ctx, locals_)
        if k.kids:
            check_body(k.kids, sc, ctx)
    return out

# ---------------------------------------------------------------- declaration checks
def check_model(m):
    CUR['file'] = m.file
    for f in m.fields.values():
        CUR['file'] = f.file
        node = FakeNode(f.file, f.line)
        t = rtype(f.t, node, f.line)
        if f.t and f.t[0] == 'list' and f.t[1][0] == 'ref' and f.t[1][1] in PROG.models:
            target = PROG.models[f.t[1][1]]
            if 'link' not in f.mods and not target.extern:
                back = [x for x in target.fields.values() if x.t and x.t[0] == 'ref' and x.t[1] == m.name]
                if not back:
                    REP.add(f.file, f.line, 'E204', f"{target.name} has no field pointing back to {m.name}",
                            f"add '{snake(m.name)} {m.name}' to {target.name}, or write 'link' for many-to-many")
            for name, ln in f.order:
                if not target.extern and row_member(('model', target.name), name) is None:
                    REP.add(f.file, ln, 'E203', f"{target.name} has no field '{name}'",
                            near(name, row_names(('model', target.name))))
        elif f.order:
            REP.add(f.file, f.line, 'E104', 'order only applies to has-many fields ([Model])')
        if f.default is not None:
            ty(f.default, Scope(None), t if enum_vals(t) else None)
        if f.rng is not None:
            for a in f.rng:
                if a is not None:
                    ty(a, Scope(None))
    if 'owner' in m.flags:
        if getattr(m, 'owner', None) not in m.fields:
            REP.add(m.file, m.line, 'E203', f"owner names '{getattr(m, 'owner', '')}', which is not a field of {m.name}")
    base = Scope(None, row=('model', m.name), self_t=('model', m.name))
    for k in m.indexes:
        CUR['file'] = k.file
        for t in k.toks[2:]:
            if t.k == 'name' and row_member(('model', m.name), t.v) is None:
                REP.add(k.file, t.line, 'E203', f"{m.name} has no field '{t.v}'", near(t.v, row_names(('model', m.name))))
    for name, f in m.computed.items():
        CUR['file'] = f.file
        ty(f.computed, base)
    for f in m.client.values():
        rtype(f.t, FakeNode(f.file, f.line), f.line, ui=True)
    for name, f in m.fns.items():
        check_fn(f)
    for k in m.prunes:
        CUR['file'] = k.file
        try:
            p = P(k.toks[1:], k.line)
            ty(parse_expr(p, 0), base)
        except PErr as e:
            perr(k, e)
    for k in m.hooks:
        CUR['file'] = k.file
        sc = Scope(base)
        sc.define('created', T_BOOL)
        check_body(k.kids, sc, {})
    for shape, (node, start, params) in m.outs.items():
        CUR['file'] = node.file
        sc = Scope(base)
        for prm in params:
            sc.define(prm.name, param_t(prm))
        try:
            items = parse_out_items(P(node.toks[start:], node.line))
            for k in node.kids:
                items += parse_out_items(P(k.toks, k.line))
        except PErr as e:
            perr(node, e)
            continue
        check_out_items(items, sc, m, shape)

def check_out_items(items, sc, m, shape=None):
    for it in items:
        if it[0] == 'oi_default':
            if m is not None and shape == '':
                report(it[1], CUR['file'], 'E104', "'...' (the default shape) can't be used in the default shape")
            elif m is not None and '' not in m.outs:
                report(it[1], CUR['file'], 'E210', f"{m.name} has no default out shape for '...'")
        elif it[0] == 'oi_key':
            _ty(it[3], sc)
        else:
            e = it[2]
            if e[0] not in ('name', 'member', 'pick', 'call'):
                report(it[1], CUR['file'], 'E104', "an out item is a field path or 'key: expr'")
            _ty(e, sc)

class FakeNode:
    def __init__(self, file, line):
        self.file, self.line = file, line

def snake(name):
    return re.sub(r'(?<!^)(?=[A-Z])', '_', name).lower()

def check_fn(f, parent=None):
    CUR['file'] = f.file
    sc = fn_scope(f, parent)
    node = FakeNode(f.file, f.line)
    for prm in f.params:
        if prm.t is not None:
            rtype(prm.t, node, prm.line, ui=bool(f.owner and f.owner[0] == 'ui'))
        if prm.default is not None:
            ty(prm.default, Scope(None))
    ret = None
    if f.ret is not None:
        ret = rtype(f.ret, node, f.line, ui=bool(f.owner and f.owner[0] == 'ui'))
    ctx = {'ret': ret}
    if f.body_expr is not None:
        if f.body_expr[0] == 'match' and f.kids:
            check_match(f.body_expr, f.kids, sc, ctx, set(sc.all_names()))
        else:
            ty(f.body_expr, sc, ret if ret and (enum_vals(ret) or ret[0] == 'list') else None)
    else:
        check_body(f.kids, sc, ctx)

def check_enum(e):
    CUR['file'] = e.file
    for f in e.fns.values():
        check_fn(f)

def check_api():
    seen = {}
    for ep in PROG.endpoints:
        n = ep.node
        CUR['file'] = n.file
        key = (ep.method, ep.base.strip('/'), tuple(':' if s.startswith(':') else s for s in ep.segs))
        if key in seen and not ep.extern:
            REP.add(n.file, n.line, 'E304', f"{ep.method.upper()} {'/'.join(ep.segs)} is declared twice",
                    f"first at line {seen[key]}")
        seen.setdefault(key, n.line)
        if 'rate' in ep.flags and PROG.app is not None:
            r, rl = ep.flags['rate']
            if r not in PROG.rates:
                REP.add(n.file, rl, 'E305', f"unknown rate '{r}'", near(r, PROG.rates) or 'declare it in app: rate name N/min')
    for ep in PROG.endpoints:
        if ep.extern:
            continue
        n = ep.node
        CUR['file'] = n.file
        sc = Scope(None)
        pn = {p.name: p for p in ep.params}
        for s in ep.segs:
            if s.startswith(':'):
                name = s[1:]
                if name in pn:
                    continue
                model = next((mm for mm in PROG.models if snake(mm) == name), None)
                sc.define(name, ('model', model) if model else T_TEXT)
        for prm in ep.params:
            t = rtype(prm.t, n, prm.line) if prm.t is not None else lit_guess(prm.default) if prm.default else UNK
            sc.define(prm.name, t)
            for rule, arg, rl in prm.rules:
                if rule == 'unique' and arg not in PROG.models:
                    REP.add(n.file, rl, 'E201', f"unknown model '{arg}'", near(arg, PROG.models))
                if rule == 'different' and arg not in pn:
                    REP.add(n.file, rl, 'E206', f"no param '{arg}' to compare with", near(arg, pn))
            if prm.where is not None:
                ty(prm.where, row_scope(Scope(None), t if t[0] == 'model' else UNK))
            if prm.default is not None:
                ty(prm.default, Scope(None), t if enum_vals(t) else None)
            if prm.rng is not None:
                for a in prm.rng:
                    if a is not None:
                        ty(a, sc)
        body_text = ' '.join(str(t.v) for x in walk_nodes(n.kids) for t in x.toks)
        if re.search(r'\.\s*page\b', body_text):
            ep.implicit |= {'page', 'per_page'}
        ep.implicit |= {f'{prm.name}_confirmation' for prm in ep.params if 'confirmed' in prm.mods}
        if re.search(r'\.\s*cursor\b', body_text):
            ep.implicit.add('cursor')
        ctx = {}
        last = check_body(n.kids, sc, ctx)
        rets = [r for r in ctx.get('returns', []) if r is not UNK]
        ep.result = rets[0] if rets else last
        if not n.kids:
            REP.add(n.file, n.line, 'E104', 'the endpoint has no body')

def walk_nodes(nodes):
    for n in nodes:
        yield n
        yield from walk_nodes(n.kids)

def check_jobs():
    for name, j in PROG.jobs.items():
        CUR['file'] = j.file
        sc = fn_scope(j)
        for prm in j.params:
            rtype(prm.t, FakeNode(j.file, j.line), prm.line)
        check_body(j.kids, sc, {})
    for n in PROG.everys:
        CUR['file'] = n.file
        check_body(n.kids, Scope(None), {})

def check_app():
    a = PROG.app
    if a is None:
        return
    CUR['file'] = a.file
    keys = {'targets', 'db', 'locale', 'region', 'timezone', 'rate', 'colors', 'name', 'currency', 'domain'}
    targets = {'api', 'web', 'android', 'ios', 'windows', 'macos', 'linux', 'admin', 'desktop', 'mobile'}
    for k in a.kids:
        w = k.toks[0].v
        if w not in keys:
            err_at(k, 'E105', f"unknown app setting '{w}'", near(w, keys) or 'settings: ' + ' '.join(sorted(keys)))
        elif w == 'targets':
            for t in k.toks[1:]:
                if t.k == 'name' and t.v not in targets:
                    err_at(k, 'E105', f"unknown target '{t.v}'", near(t.v, targets), t.line)
        elif w == 'db' and len(k.toks) > 1 and k.toks[1].v not in ('sqlite', 'postgres', 'mysql'):
            err_at(k, 'E105', f"unknown db '{k.toks[1].v}'", 'db: sqlite | postgres | mysql')
        elif w == 'rate':
            text = ' '.join(str(t.v) for t in k.toks)
            if not re.search(r'\d+ / (min|sec|hour|day)', text):
                err_at(k, 'E104', 'rate takes a name and limits such as 10/min')

def check_auth():
    a = PROG.auth
    if a is None:
        return
    CUR['file'] = a.file
    user = auth_user()
    keys = {'user', 'login', 'token', 'active', 'admin'}
    for k in a.kids:
        w = k.toks[0].v
        if w not in keys:
            err_at(k, 'E105', f"unknown auth setting '{w}'", near(w, keys))
        elif w == 'user' and (len(k.toks) < 2 or k.toks[1].v not in PROG.models):
            err_at(k, 'E201', f"auth user must be a model", near(str(k.toks[1].v) if len(k.toks) > 1 else '', PROG.models))
        elif user and w in ('login', 'active'):
            for t in k.toks[1:]:
                if t.k == 'name' and t.v not in PROG.models[user].fields:
                    err_at(k, 'E203', f"{user} has no field '{t.v}'", near(t.v, PROG.models[user].fields), t.line)
        elif user and w == 'admin':
            try:
                ty(parse_expr(P(k.toks[1:], k.line), 0), row_scope(Scope(None), ('model', user)))
            except PErr as e:
                perr(k, e)
        elif w == 'token':
            try:
                ty(parse_expr(P(k.toks[1:], k.line), 0), Scope(None))
            except PErr as e:
                perr(k, e)

def check_config():
    for name, k in PROG.config.items():
        CUR['file'] = k.file
        if len(k.toks) < 3 or k.toks[1].v != '=':
            err_at(k, 'E104', "a config line is 'key = value'")
            continue
        try:
            p = P(k.toks[2:], k.line)
            ty(parse_expr(p, 0), Scope(None))
        except PErr as e:
            perr(k, e)

# ---------------------------------------------------------------- admin
FORM_FLAGS = {'preload', 'multiple', 'full', 'reveal', 'live', 'tel', 'required', 'disabled', 'hidden'}
FORM_ARGS = {'reset', 'options', 'placeholder', 'help', 'rows', 'cols', 'max', 'dir', 'default'}
TABLE_FLAGS = {'search', 'sort', 'badge', 'toggle', 'icon', 'circular', 'wrap', 'since', 'optional', 'hidden',
               'disabled', 'money', 'bold'}
TABLE_ARGS = {'color', 'date', 'empty', 'limit'}

def check_admin(n):
    CUR['file'] = n.file
    p = P(n.toks, n.line)
    p.next()
    if p.is_op('/'):
        p.next()
        while not p.eof() and not p.peek().sp:
            p.next()
    opts = {'brand', 'color', 'font', 'collapsible', 'login'}
    try:
        while not p.eof():
            w = p.expect_name()
            if w.v not in opts:
                err_at(n, 'E403', f"unknown admin option '{w.v}'", near(w.v, opts), w.line)
            elif w.v == 'brand':
                ty(parse_expr(p, 2), Scope(None))
            elif w.v in ('color', 'font', 'login'):
                p.expect_name()
    except PErr as e:
        perr(n, e)
    for g in n.kids:
        if g.toks[0].v != 'group':
            err_at(g, 'E403', "admin lines are 'group \"Name\"' blocks")
            continue
        for r in g.kids:
            check_resource(r)

def check_resource(r, parent=None, rel=None):
    p = P(r.toks, r.line)
    try:
        if rel is not None:
            m = rel
            p.next()
            p.next()
        else:
            mt = p.expect_name()
            if mt.v not in PROG.models or PROG.models[mt.v].extern:
                err_at(r, 'E401', f"unknown model '{mt.v}'", near(mt.v, PROG.models))
                return
            m = PROG.models[mt.v]
        strs = 0
        while p.peek() is not None and p.peek().k == 'str':
            p.next()
            strs += 1
        if strs != 2:
            err_at(r, 'E104', 'a resource line is: Model "singular" "plural" [options]')
        ropts = {'icon', 'title', 'order', 'reorder'}
        while not p.eof():
            w = p.expect_name()
            if w.v not in ropts:
                err_at(r, 'E403', f"unknown resource option '{w.v}'", near(w.v, ropts), w.line)
                continue
            if w.v == 'icon':
                parse_word(p)
            else:
                f = p.expect_name()
                if f.v not in m.fields and f.v not in AUTO and f.v not in m.computed:
                    err_at(r, 'E402', f"{m.name} has no field '{f.v}'", near(f.v, set(m.fields) | set(m.computed)), f.line)
                if w.v == 'order' and p.is_name() and p.peek().v in ('desc', 'asc'):
                    p.next()
    except PErr as e:
        perr(r, e)
        return
    for part in r.kids:
        w = part.toks[0].v
        if w == 'form':
            check_form(part, m)
        elif w == 'table':
            for line in part.kids:
                check_table_line(line, m)
        elif w == 'filters':
            for t in part.toks[1:]:
                if t.k == 'name' and t.v not in m.fields and t.v not in m.computed:
                    err_at(part, 'E402', f"{m.name} has no field '{t.v}' to filter by",
                           near(t.v, set(m.fields) | set(m.computed)), t.line)
        elif w == 'delete':
            check_opts_line(part, m, {'bulk'}, {'warn'}, conds={'hidden'})
        elif w == 'bulk':
            sc = admin_scope(m)
            bp = P(part.toks, part.line)
            try:
                bp.next()
                bp.expect_name()
                if bp.peek() is None or bp.peek().k != 'str':
                    bp.err('bulk takes a name and a "Label"')
                bp.next()
                while not bp.eof():
                    w2 = bp.expect_name()
                    if w2.v == 'icon':
                        parse_word(bp)
                    elif w2.v == 'confirm':
                        if bp.peek() is None or bp.peek().k != 'str':
                            bp.err('confirm takes "text"')
                        bp.next()
                    elif w2.v not in COLOR_WORDS:
                        err_at(part, 'E403', f"unknown bulk option '{w2.v}'", None, w2.line)
            except PErr as e:
                perr(part, e)
            check_body(part.kids, sc, {})
        elif w == 'relation':
            rp = P(part.toks, part.line)
            rp.next()
            name = rp.expect_name().v
            f = m.fields.get(name)
            if not f or not (f.t and f.t[0] == 'list' and f.t[1][0] == 'ref' and f.t[1][1] in PROG.models):
                err_at(part, 'E404', f"{m.name} has no has-many relation '{name}'",
                       near(name, [x for x, y in m.fields.items() if y.t and y.t[0] == 'list']))
                continue
            check_resource(part, m, PROG.models[f.t[1][1]])
        elif w == 'on':
            sc = admin_scope(m)
            check_body(part.kids, sc, {})
        else:
            err_at(part, 'E403', f"unknown resource part '{w}'",
                   near(str(w), ['form', 'table', 'filters', 'delete', 'bulk', 'relation', 'on']))

def admin_scope(m):
    sc = Scope(None, ctx={'model': m.name})
    sc.define('creating', T_BOOL)
    sc.define('editing', T_BOOL)
    return sc

def form_scope(m):
    sc = admin_scope(m)
    return Scope(sc, row=('model', m.name))

def check_form(part, m):
    p = P(part.toks, part.line)
    p.next()
    try:
        while not p.eof():
            w = p.expect_name()
            if w.v != 'cols':
                err_at(part, 'E403', f"unknown form option '{w.v}'", 'form cols N', w.line)
            else:
                p.next()
    except PErr as e:
        perr(part, e)
    for line in part.kids:
        if line.toks[0].v == 'section':
            sp = P(line.toks, line.line)
            sp.next()
            try:
                if sp.peek() is None or sp.peek().k != 'str':
                    sp.err('section takes a "Title"')
                sp.next()
                while not sp.eof():
                    w = sp.expect_name()
                    if w.v == 'cols':
                        sp.next()
                    elif w.v == 'if':
                        ty(parse_expr(sp, 0), form_scope(m))
                    else:
                        err_at(line, 'E403', f"unknown section option '{w.v}'", 'cols N, if cond', w.line)
            except PErr as e:
                perr(line, e)
            for fl in line.kids:
                check_form_line(fl, m)
        else:
            check_form_line(line, m)

def check_form_line(line, m):
    CUR['file'] = line.file
    p = P(line.toks, line.line)
    try:
        f = p.expect_name()
        if f.v not in m.fields:
            err_at(line, 'E402', f"{m.name} has no field '{f.v}'", near(f.v, m.fields), f.line)
        sc = form_scope(m)
        while not p.eof():
            t = p.peek()
            if t.k == 'str':
                p.next()
                continue
            w = p.expect_name()
            if w.v in ('required', 'disabled', 'hidden'):
                if p.is_name('if'):
                    p.next()
                    ty(parse_expr(p, 0), sc)
            elif w.v in FORM_FLAGS:
                pass
            elif w.v == 'reset':
                r = p.expect_name()
                if r.v not in m.fields:
                    err_at(line, 'E402', f"{m.name} has no field '{r.v}'", near(r.v, m.fields), r.line)
            elif w.v in ('options', 'help', 'default'):
                ty(parse_expr(p, 0), sc)
            elif w.v in ('placeholder',):
                if p.peek() is None or p.peek().k != 'str':
                    p.err('placeholder takes "text"')
                p.next()
            elif w.v in ('rows', 'cols'):
                p.next()
            elif w.v == 'max':
                p.next()
            elif w.v == 'dir':
                parse_word(p)
            else:
                err_at(line, 'E403', f"unknown form option '{w.v}'", near(w.v, FORM_FLAGS | FORM_ARGS), w.line)
    except PErr as e:
        perr(line, e)

def check_table_line(line, m):
    CUR['file'] = line.file
    p = P(line.toks, line.line)
    sc = Scope(form_scope(m), ctx={'model': m.name, 'table': True})  # a path through a has-many lists its values
    try:
        if p.is_name() and p.is_op(':', 1):
            p.next()
            p.next()
            ty(parse_expr(p, 0), sc)
        else:
            e = parse_unary(p)
            ty(e, sc)
        while not p.eof():
            t = p.peek()
            if t.k == 'str':
                p.next()
                continue
            w = p.expect_name()
            if w.v == 'disabled':
                if p.is_name('if'):
                    p.next()
                    ty(parse_expr(p, 0), sc)
            elif w.v in TABLE_FLAGS:
                pass
            elif w.v == 'color':
                if not p.is_op('('):
                    p.err('color takes (expr)')
                ty(parse_primary(p), sc)
            elif w.v in ('date', 'empty'):
                if p.peek() is None or p.peek().k != 'str':
                    p.err(f'{w.v} takes "text"')
                p.next()
            elif w.v == 'limit':
                p.next()
            else:
                err_at(line, 'E403', f"unknown table option '{w.v}'", near(w.v, TABLE_FLAGS | TABLE_ARGS), w.line)
    except PErr as e:
        perr(line, e)
        return
    for k in line.kids:
        if k.toks[0].v == 'on':
            check_body(k.kids, admin_scope(m), {})

def check_opts_line(line, m, flags, args, conds=()):
    p = P(line.toks, line.line)
    p.next()
    sc = form_scope(m)
    try:
        while not p.eof():
            w = p.expect_name()
            if w.v in flags:
                continue
            if w.v in args:
                if p.peek() is None or p.peek().k != 'str':
                    p.err(f'{w.v} takes "text"')
                p.next()
            elif w.v in conds:
                if not p.is_name('if'):
                    p.err(f"expected '{w.v} if cond'")
                p.next()
                ty(parse_expr(p, 0), sc)
            else:
                err_at(line, 'E403', f"unknown option '{w.v}'", near(w.v, set(flags) | set(args) | set(conds)), w.line)
    except PErr as e:
        perr(line, e)

# ---------------------------------------------------------------- UI
ELEMENTS = {'col': 'none', 'row': 'none', 'stack': 'none', 'divider': 'none', 'list': 'list', 'text': 'expr',
            'icon': 'word', 'image': 'expr', 'avatar': 'expr', 'button': 'expr', 'icon_button': 'word',
            'input': 'input', 'segmented': 'seg', 'chip': 'expr', 'tag': 'expr', 'space': 'optnum',
            'spinner': 'optnum', 'for': 'for', 'empty': 'empty'}
MOD_FLAGS = {'expand', 'center', 'end', 'scroll', 'safe', 'bold', 'italic', 'ellipsis'} | UI_COLORS
MOD_ARGS = {'pad', 'gap', 'bg', 'size', 'color', 'hint', 'lines', 'max', 'readonly', 'avatar'}

def check_ui(ui, parent_sc=None):
    CUR['file'] = ui.node.file
    sc = Scope(parent_sc, ui=ui)
    node = ui.node
    for prm in ui.params:
        if prm.t is not None:
            rtype(prm.t, node, prm.line, ui=True)
    for name, (st, init, k) in ui.states.items():
        CUR['file'] = k.file
        if st is not None:
            rtype(st, k, k.line, ui=True)
        ty(init, sc, rtype(st, ui=True) if st is not None and enum_vals(rtype(st, ui=True)) else None)
    for name, d in ui.derived.items():
        CUR['file'] = d[1].file
        ty(d[0], sc)
    for f in ui.fns.values():
        CUR['file'] = f.file
        fsc = Scope(sc)
        for prm in f.params:
            if prm.t is not None:
                rtype(prm.t, FakeNode(f.file, f.line), prm.line, ui=True)
            fsc.define(prm.name, param_t(prm, True))
        check_body(f.kids, fsc, {})
    for c in ui.comps.values():
        csc = Scope(sc, ui=c)
        check_ui(c, sc)
    for v in ui.views:
        check_view(v, sc)

def check_view(n, sc):
    CUR['file'] = n.file
    p = P(n.toks, n.line)
    t = p.peek()
    if t.k == 'name' and t.v == 'on':
        try:
            st = parse_stmt(n.toks, n.line)
            check_stmt(st, n, sc, {}, set())
        except PErr as e:
            perr(n, e)
        return
    child_sc = sc
    try:
        if t.k == 'name' and t.v in ELEMENTS:
            kind = ELEMENTS[t.v]
            p.next()
            if kind == 'expr':
                ty(parse_expr(p, 2), sc)
            elif kind == 'word':
                if p.is_op('('):
                    ty(parse_primary(p), sc)
                else:
                    parse_word(p)
            elif kind == 'list':
                src = ty(parse_expr(p, 2), sc)
                if not p.is_name('as'):
                    p.err("list takes 'source as name'")
                p.next()
                v = p.expect_name().v
                child_sc = Scope(sc)
                child_sc.define(v, unwrap_list(src) if src[0] in ('paged', 'list', 'page') else UNK)
            elif kind == 'for':
                v = p.expect_name().v
                v2 = None
                if p.is_op(','):
                    p.next()
                    v2 = p.expect_name().v
                if not p.is_name('in'):
                    p.err("expected 'in'")
                p.next()
                src = ty(parse_expr(p, 2), sc)
                child_sc = Scope(sc)
                child_sc.define(v, unwrap_list(src))
                if v2:
                    child_sc.define(v2, T_INT)
            elif kind == 'input':
                name = p.expect_name()
                ty(('name', name.line, name.v), sc)
            elif kind == 'seg':
                name = p.expect_name()
                st = ty(('name', name.line, name.v), sc)
                vals = enum_vals(st)
                while p.is_name() and p.peek(1) is not None and p.peek(1).k == 'str':
                    w = p.next()
                    p.next()
                    if vals is not None and w.v not in vals:
                        report(w.line, n.file, 'E205', f"'{w.v}' is not a value of {type_name(st)}", near(w.v, vals))
            elif kind == 'optnum':
                if p.peek() is not None and p.peek().k == 'num':
                    p.next()
            elif kind == 'empty':
                parse_word(p)
                cnt = 0
                while p.peek() is not None and (p.peek().k == 'str' or p.is_op('(')):
                    ty(parse_primary(p), sc)
                    cnt += 1
                if cnt == 0:
                    p.err('empty takes an icon and a "title"')
        elif t.k == 'name' and t.v[0].isupper():
            e = parse_unary(p)
            if e[0] != 'call':
                p.err(f"a component is used as {t.v}(args)")
            if not (t.v in PROG.uis or t.v in PROG.xcomps or comp_in_scope(sc, t.v)):
                report(t.line, n.file, 'E310', f"unknown component '{t.v}'",
                       near(t.v, set(PROG.uis) | set(PROG.xcomps)))
                for a in e[3]:
                    ty(a, sc)
            else:
                ty(e, sc)
        else:
            report(t.line, n.file, 'E310', f"unknown element '{t.v}'", near(str(t.v), ELEMENTS) or
                   'elements: ' + ' '.join(ELEMENTS))
            return
        check_mods(p, n, sc)
    except PErr as e:
        perr(n, e)
        return
    for k in n.kids:
        check_view(k, child_sc)

def comp_in_scope(sc, name):
    u = sc.ui
    while u:
        if name in u.comps:
            return True
        u = u.parent
    return False

def check_mods(p, n, sc):
    while not p.eof():
        t = p.peek()
        if t.k == 'op' and t.v == '->':
            p.next()
            st = parse_stmt(p.rest(), n.line)
            check_stmt(st, None, sc, {}, set())
            return
        if t.k in ('num', 'pct'):
            p.next()
            continue
        if t.k == 'name':
            w = t.v
            if w == 'if':
                p.next()
                ty(parse_expr(p, 0), sc)
                continue
            if w in MOD_FLAGS or w in PROG.colors:
                p.next()
                continue
            if w in MOD_ARGS:
                p.next()
                if p.is_op('(') and not p.peek().sp:
                    p.next()
                    args, kwargs = parse_args(p, ')')
                    for a in args:
                        ty(a, sc)
                elif w == 'lines':
                    parse_expr(p, 8)
                elif w in ('hint',):
                    ty(parse_primary(p), sc)
                elif w == 'bg':
                    p.expect_name()
                elif w == 'avatar':
                    ty(parse_expr(p, 2), sc)
                else:
                    ty(parse_primary(p), sc)
                continue
            report(t.line, n.file, 'E311', f"unknown modifier '{w}'", near(w, MOD_FLAGS | MOD_ARGS | PROG.colors))
            p.next()
            continue
        p.err(f"unexpected '{t.v if t.v is not None else 'text'}'")

# ---------------------------------------------------------------- tests
def check_tests():
    for n in PROG.tests:
        CUR['file'] = n.file
        check_body(n.kids, Scope(None), {})

# ---------------------------------------------------------------- main
def find_files(args):
    files = []
    for a in args:
        if os.path.isdir(a):
            base = os.path.join(a, 'src') if os.path.isdir(os.path.join(a, 'src')) else a
            for root, _, names in os.walk(base):
                for nm in sorted(names):
                    if nm.endswith('.x'):
                        full = os.path.join(root, nm)
                        files.append((full, os.path.relpath(full, a).replace('\\', '/')))
        elif a.endswith('.x'):
            files.append((a, a.replace('\\', '/')))
    return files

def main(argv):
    as_json = '--json' in argv
    args = [a for a in argv if not a.startswith('--')]
    if not args:
        print(__doc__.strip().splitlines()[2])
        return 2
    files = find_files(args)
    if not files:
        print('no .x files found')
        return 2
    nodes = []
    for full, rel in files:
        nodes += read_file(full, rel)
    collect(nodes)
    check_app()
    check_auth()
    check_config()
    for e in PROG.enums.values():
        check_enum(e)
    for t in PROG.types.values():
        for f in t.fields.values():
            CUR['file'] = f.file
            rtype(f.t, FakeNode(f.file, f.line), f.line)
    for m in PROG.models.values():
        if not m.extern:
            check_model(m)
    for f in PROG.fns.values():
        check_fn(f)
    check_api()
    check_jobs()
    for a in PROG.admins:
        check_admin(a)
    for ui in PROG.uis.values():
        check_ui(ui)
    check_tests()
    items = sorted(REP.items, key=lambda x: (x['file'], x['line'], x['code']))
    if as_json:
        print(json.dumps(items, ensure_ascii=False, indent=1))
    else:
        for it in items:
            hint = f" ({it['hint']})" if it['hint'] else ''
            print(f"{it['file']}:{it['line']}: {it['code']} {it['message']}{hint}")
        print(f"{len(items)} problem(s) in {len(files)} file(s)" if items else f"ok: {len(files)} file(s), no problems")
    return 1 if items else 0

if __name__ == '__main__':
    sys.stdout.reconfigure(encoding='utf-8')
    sys.exit(main(sys.argv[1:]))
